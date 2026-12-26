//! A reply is one selectable document. Keep the text view mounted as its Markdown grows.
use nsh_base::text_view::{
	Block, CustomNode, Inline, MarkdownOptions, MarkdownPlugin, MarkdownPlugins, ParseContext,
	TextViewClasses, TextViewCodeAction, TextViewLinkPressEvent, TextViewPart as Part,
	TextViewParts, TextViewRange, mdast, text_view,
};
use nsh_core::{
	element::desktop::MenuItem,
	prelude::{
		AccessibilityRole, Accessible, AdaptiveColor, AnyElement, Element, FontWeight, Interactive,
		IntoElement, IntoReactive, ParentElement, SharedString, Styled, TextSelectionEvent, View,
		computed, dynamic, open_url, provide_context, px, rgb, rgba, signal, spawn, stored, text,
		use_context, view, when,
	},
};

use crate::Client;
use decodex_protocol::local_markdown_path;

use crate::settings::{accent, accent_fill, ink, muted};

pub(crate) fn response(value: &str) -> AnyElement {
	reply(value.to_owned(), || options(false), Vec::new).into_element()
}

pub(super) fn live_response(
	markdown: impl Fn() -> String + 'static,
	streaming: impl Fn() -> bool + 'static,
	client: Client,
	item: nsh_core::prelude::Memo<std::rc::Rc<super::model::Item>>,
) -> AnyElement {
	let streaming = computed(streaming);
	let completed = computed(move || {
		item.with(|current| {
			let super::model::Key::Native(turn, id) = &current.key else {
				return None;
			};
			let metrics = current.metrics.as_deref()?;
			if current.streaming
				|| current.kind != super::model::Kind::Answer
				|| metrics.status.as_deref().is_some_and(|status| status != "completed")
			{
				return None;
			}
			Some((turn.clone(), id.clone()))
		})
	});
	let choice = computed(move || {
		let (turn, _) = completed.get()?;
		client.composer.question_hint.with(|current| {
			let hint = current.as_ref()?;
			if !hint.matches(&turn.thread, &turn.turn) || streaming.get() {
				return None;
			}
			item.with(|answer| {
				if answer.truncated {
					return None;
				}
				Some((question_range(&answer.text, &hint.question)?, hint.clone()))
			})
		})
	});
	let body = reply(
		move || Some(SharedString::from(markdown())),
		move || options(streaming.get()),
		move || choice.with(|value| value.iter().map(|(range, _)| *range).collect()),
	);
	let Some(source) = client.selected.get_untracked() else { return body.into_element() };
	let passage = stored(String::new());

	// The outer selectable view owns the native menu. Let NSH retain its standard Copy action.
	let selectable = body
		.selectable(true)
		.on_text_selection_change(move |selection: &TextSelectionEvent| {
			if !selection.dragging {
				passage.with(|value| value.clone_from(&selection.text));
			}
		})
		.selection_menu(move || {
			let mut menu = Vec::new();
			if let Some(origin) = crate::tabs::creation_source(client) {
				menu.push(MenuItem::new("Ask in side chat").on_select(move || {
					let text = passage.get();
					if crate::tabs::SideChatSource::current(client).as_ref() == Some(&origin)
						&& !text.trim().is_empty()
					{
						client.ask_in_side_chat(&text);
					}
				}));
			}
			if client.connected.get()
				&& let Some((turn, id)) = completed.get()
				&& crate::work::keep::owns_thread(client, &turn.thread)
			{
				let origin = source.clone();
				menu.push(MenuItem::new("Save response as Work…").on_select(move || {
					if client.selected.get_untracked().as_ref() == Some(&origin) {
						crate::work::keep::selected(
							client,
							&turn.thread,
							&turn.turn,
							&id,
							&passage.get(),
						);
					}
				}));
			}
			menu
		});
	view()
		.min_w_0()
		.child(selectable)
		.child(dynamic(move || choice.get().map(|(_, hint)| hint.buttons(client))))
		.into_element()
}

// The sample can quote text but cannot provide offsets or edit the answer.
// Match one visible passage with the same parser and UTF-16 coordinates as NSH.
fn question_range(markdown: &str, question: &str) -> Option<TextViewRange> {
	fn contains_question(blocks: &[Block], question: &str) -> bool {
		blocks.iter().any(|block| match block {
			Block::Paragraph { .. } | Block::Heading { .. } =>
				block.plain_text().contains(question),
			Block::List { items, .. } =>
				items.iter().any(|item| contains_question(&item.children, question)),
			_ => false,
		})
	}

	let doc = nsh_base::text_view::Parser::new()
		.options(options(false))
		.plugin(super::math::ReplyMath)
		.plugin(ReplyLinks)
		.markdown(markdown);
	let plain = doc.plain_text();
	let question = question.trim();
	let start = plain.find(question)?;
	if question.is_empty()
		|| plain.rfind(question)? != start
		|| !contains_question(&doc.blocks, question)
	{
		return None;
	}
	let start = u32::try_from(plain[..start].encode_utf16().count()).ok()?;
	let length = u32::try_from(question.encode_utf16().count()).ok()?;
	Some(TextViewRange::new(start, start.checked_add(length)?))
}

fn reply(
	markdown: impl IntoReactive<Option<SharedString>>,
	mode: impl IntoReactive<MarkdownOptions>,
	marks: impl Fn() -> Vec<TextViewRange> + 'static,
) -> View {
	provide_context(typography());
	provide_context(MarkdownPlugins::new().with(super::math::ReplyMath).with(ReplyLinks));

	let notice = signal("");
	let reader = use_context::<crate::work::files::Reader>();
	let document = text_view()
		.markdown(markdown.into_reactive())
		.options(mode.into_reactive())
		.search_matches(marks)
		.selectable(true)
		.classes(move || TextViewClasses {
			// NSH also binds a reactive system foreground on the text view. Resolve
			// the app's ink at the class layer so it wins on appearance changes.
			root: Some(format!("text-[#{:06x}]", ink()).into()),
			link: Some(format!("text-[#{:06x}]", accent()).into()),
			// The column has a 14 pt gap. Allow 24 pt above a heading and 8 pt below.
			heading: Some("mt-[10px] first:mt-0 -mb-[6px] last:mb-0".into()),
			..Default::default()
		})
		.code_block_actions(vec![TextViewCodeAction::new("copy").with_label("Copy code")])
		.on_link_press(move |event: &TextViewLinkPressEvent| {
			let url = event.url.clone();

			notice.set("");
			spawn(async move {
				if external(&url) {
					if !open_url(url.to_string()).await {
						notice.set("The link could not open. Right-click to copy its address.");
					}
				} else if let Some(path) = local_markdown_path(&url) {
					if !crate::work::files::open_file(reader, path).await {
						notice.set("This file could not open. Check the path and permissions.");
					}
				} else {
					notice.set("This link cannot open here. Right-click to copy its address.");
				}
			});
		});

	view().w_full().min_w_0().child(document).child(when(
		move || !notice.get().is_empty(),
		move || {
			text(move || notice.get())
				.role(AccessibilityRole::Alert)
				.mt(px(4.))
				.text_size(px(12.))
				.text_color(rgb(muted()))
		},
	))
}

fn options(streaming: bool) -> MarkdownOptions {
	// Render raw HTML literally. Image labels are safe to display without a network request.
	MarkdownOptions { math: true, html: false, images: false, streaming, ..Default::default() }
}

fn external(url: &str) -> bool {
	url.starts_with("https://") || url.starts_with("http://") || url.starts_with("codex://threads/")
}

/// Preserve a clickable local illustration while remote and reference images stay plain text.
/// NSH gives an enclosing link priority over the thumbnail's own destination.
struct ReplyLinks;

impl MarkdownPlugin for ReplyLinks {
	fn name(&self) -> &'static str {
		"Decodex replies"
	}

	fn block(&self, node: &mdast::Node, cx: &mut ParseContext<'_>) -> Option<Block> {
		let mdast::Node::Code(code) = node else { return None };
		if !code.lang.as_deref()?.split(',').next()?.eq_ignore_ascii_case("mermaid") {
			return None;
		}
		// Keep an unfinished fence as selectable code while more lines are arriving.
		let source = cx.node_source(node)?;
		let mut lines = source.lines();
		let first = lines.next()?.trim_start();
		let marker = first.chars().next()?;
		let count = first.chars().take_while(|&ch| ch == marker).count();
		let last = lines.next_back()?.trim_matches([' ', '\t']);
		if count < 3
			|| !matches!(marker, '`' | '~')
			|| last.len() < count
			|| !last.chars().all(|ch| ch == marker)
		{
			return None;
		}
		Some(Block::Custom(CustomNode::new("mermaid").with_text(code.value.clone())))
	}

	fn render(&self, node: &CustomNode) -> Option<AnyElement> {
		(node.name == "mermaid").then(|| super::mermaid::diagram(&node.text).into_element())
	}

	fn inline(&self, node: &mdast::Node, cx: &mut ParseContext<'_>) -> Option<Inline> {
		match node {
			mdast::Node::Image(image) => {
				let path = local_markdown_path(&image.url)?;
				let label = if image.alt.is_empty() {
					path.file_name()?.to_string_lossy().into_owned()
				} else {
					image.alt.clone()
				};

				Some(Inline::Link {
					url: image.url.clone(),
					title: image.title.clone(),
					content: vec![Inline::text(label)],
				})
			},
			mdast::Node::Link(link)
				if !external(&link.url) && local_markdown_path(&link.url).is_none() =>
			{
				let label =
					cx.inlines(&link.children).iter().map(Inline::plain_text).collect::<String>();

				Some(Inline::text(label))
			},
			_ => None,
		}
	}
}

fn typography() -> TextViewParts {
	TextViewParts::new()
		.part(Part::Root, |s| {
			s.min_w_0().gap(px(14.)).text_size(px(12.5)).line_height(px(20.)).text_color(rgb(ink()))
		})
		.part(Part::Heading, |s| {
			s.font_weight(FontWeight::SEMIBOLD)
				.letter_spacing(px(0.))
				.text_size(px(12.5))
				.line_height(px(20.))
		})
		.part(Part::Heading1, |s| s.text_size(px(20.)).line_height(px(27.)))
		.part(Part::Heading2, |s| s.text_size(px(16.)).line_height(px(23.)))
		.part(Part::Heading3, |s| s.text_size(px(14.)))
		.part(Part::Strong, |s| s.font_weight(FontWeight::MEDIUM))
		// NSH binds the default search tint. Bind our decision tint at the same
		// layer so a theme change updates existing highlights too.
		.part(Part::SearchMatch, |s| {
			s.bg(|| {
				rgb(crate::settings::palette().green).alpha(if crate::dark() { 0.25 } else { 0.29 })
			})
		})
		.part(Part::Link, |s| s.no_underline().cursor_pointer())
		.part(Part::List, |s| s.gap(px(3.)))
		.part(Part::ListItem, |s| s.ps(px(14.)))
		.part(Part::OrderedList, |s| s.ps(px(6.)))
		.part(Part::ListMarker, |s| s.text_color(rgb(muted())).line_height(px(20.)))
		.part(Part::Blockquote, |s| {
			s.ps(px(13.))
				.py(px(2.))
				.border_s(px(3.))
				.border_color(rgba(accent_fill(110)))
				.text_color(rgb(muted()))
		})
		.part(Part::Code, |s| {
			s.font_family(crate::settings::code_font_family())
				.text_size(px(12.5))
				.bg(rgba((muted() << 8) | ((255_f32 * 0.1) as u32)))
		})
		.part(Part::CodeBlock, |s| {
			s.rounded(px(9.))
				.border_color(rgba((muted() << 8) | ((255_f32 * 0.19) as u32)))
				.bg(AdaptiveColor::rgb(0xf0f2f6, 0x181e29))
		})
		.part(Part::CodeBlockCode, |s| {
			let size = crate::settings::code_block_size();
			s.font_family(crate::settings::code_font_family())
				.text_size(px(size))
				.line_height(px(size * 20. / 12.5))
				.px(px(12.))
				.py(px(10.))
		})
		.part(Part::TableCell, |s| {
			s.px(px(9.))
				.py(px(6.))
				.text_size(px(12.5))
				.line_height(px(19.))
				.border_color(rgba((muted() << 8) | ((255_f32 * 0.16) as u32)))
		})
		.part(Part::TableHeaderCell, |s| {
			s.text_color(rgb(ink()))
				.font_weight(FontWeight::SEMIBOLD)
				.bg(rgba((muted() << 8) | ((255_f32 * 0.09) as u32)))
		})
		.part(Part::Rule, |s| {
			s.my(px(2.)).border_color(rgba((muted() << 8) | ((255_f32 * 0.22) as u32)))
		})
}

#[cfg(test)]
mod tests {
	use nsh_base::text_view::{Block, Inline, MarkdownStream, Parser};

	use super::{ReplyLinks, options};

	#[test]
	fn a_question_is_marked_on_the_visible_utf16_text_only_when_unambiguous() {
		let before = "📍 **Q742**\n\n标牌";
		let question = "用中文还是双语？";
		let answer = format!("{before}用**中文**还是双语？");
		let mark = super::question_range(&answer, question).unwrap();
		let plain = parser(false).markdown(&answer).plain_text();
		let units: Vec<_> = plain.encode_utf16().collect();
		assert_eq!(
			String::from_utf16(&units[mark.start as usize..mark.end as usize]).unwrap(),
			question
		);
		assert!(super::question_range(&answer, "三种语言？").is_none());
		assert!(super::question_range(&format!("{answer}\n\n{answer}"), question).is_none());
		assert!(super::question_range(&format!("```\n{question}\n```"), question).is_none());
		assert!(super::question_range(&format!("> {question}"), question).is_none());
		assert!(super::question_range(&format!("- > {question}"), question).is_none());
		let list = format!("1. 🧭 Route\n2. Sign\n   - {question}");
		let mark = super::question_range(&list, question).unwrap();
		let units: Vec<_> = parser(false).markdown(&list).plain_text().encode_utf16().collect();
		assert_eq!(
			String::from_utf16(&units[mark.start as usize..mark.end as usize]).unwrap(),
			question
		);
	}

	fn parser(streaming: bool) -> Parser {
		Parser::new()
			.options(options(streaming))
			.plugin(super::super::math::ReplyMath)
			.plugin(ReplyLinks)
	}

	#[test]
	fn a_streaming_diagram_remains_code_until_the_fence_closes() {
		let mut reply = MarkdownStream::new(parser(true));
		let source = "Dates\n\n```mermaid\nflowchart LR\nA --> B\n";
		assert!(matches!(&reply.update(source).blocks[1], Block::CodeBlock(_)));
		let complete = format!("{source}```\n\nMore");
		let result = reply.update(complete.clone());
		assert!(
			matches!(&result.blocks[1],Block::Custom(block) if block.name=="mermaid" && block.text=="flowchart LR\nA --> B")
		);
		assert_eq!(result, parser(false).markdown(&complete));
		assert!(matches!(
			&parser(false).markdown("~~~~mermaid\nA\n~~~").blocks[0],
			Block::CodeBlock(_)
		));
	}

	#[test]
	fn native_math_survives_streaming_and_keeps_code_literal() {
		let source = "Travel $x^2$.\n\n$$\ny^2\n$$\n\n`$x^2$`";
		let doc = parser(false).markdown(source);
		assert!(
			matches!(&doc.blocks[0], Block::Paragraph{content,..} if content.iter().any(|part|matches!(part,Inline::Math{tex} if tex=="x^2")))
		);
		assert!(matches!(&doc.blocks[1], Block::Math{tex} if tex=="y^2"));
		assert!(
			matches!(&doc.blocks[2], Block::Paragraph{content,..} if content[0].plain_text()=="$x^2$")
		);
		assert_eq!(doc, parser(true).markdown(source));
	}

	#[test]
	fn a_streaming_link_and_code_keep_their_text_when_the_answer_is_saved() {
		let mut reply = MarkdownStream::new(parser(true));
		let partial = reply.update("See [the itinerary](https://exa");

		assert_eq!(partial.plain_text(), "See the itinerary");

		let complete =
			"See [the itinerary](https://example.com/trip)\n\n```text\n09:30 **Train**\n```\n";
		let document = reply.update(complete);

		assert_eq!(document, parser(false).markdown(complete));
		assert!(
			matches!(&document.blocks[1], Block::CodeBlock(code) if code.code == "09:30 **Train**")
		);
	}

	#[test]
	fn images_never_load_and_the_outer_link_owns_a_thumbnail() {
		let doc = parser(false).markdown(
			"![Map](https://example.com/map.png)\n\n![](/tmp/Route%20A.png)\n\n[![Plan](/tmp/Plan.png)](https://example.com/plan)",
		);
		let single = |index: usize| {
			let Block::Paragraph { content, .. } = &doc.blocks[index] else { panic!("paragraph") };
			let [item] = content.as_slice() else { panic!("one label") };

			item
		};

		assert!(matches!(single(0), Inline::Text { text } if text == "Map"));
		assert!(matches!(single(1), Inline::Link { url, .. } if url == "/tmp/Route%20A.png"));
		assert_eq!(single(1).plain_text(), "Route A.png");
		assert!(matches!(single(2), Inline::Link { url, content, .. }
			if url == "https://example.com/plan" && content == &[Inline::text("Plan")]));
	}

	#[test]
	fn html_and_unsupported_links_are_literal_reading_content() {
		let doc = parser(false)
			.markdown("<b>Route</b> [notes](javascript:alert)\n\n`https://example.com`");

		assert_eq!(doc.plain_text(), "<b>Route</b> notes\n\nhttps://example.com");
		assert!(matches!(&doc.blocks[0], Block::Paragraph { content, .. }
			if content.iter().all(|item| matches!(item, Inline::Text { .. }))));
		assert!(matches!(&doc.blocks[1], Block::Paragraph { content, .. }
			if matches!(content.as_slice(), [Inline::Code { .. }])));
	}
}
