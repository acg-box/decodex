//! A reply is one selectable document. Keep the text view mounted as its Markdown grows.
use std::rc::Rc;

use nsh_base::text_view::{
	self, Block, CustomNode, Inline, MarkdownOptions, MarkdownPlugin, MarkdownPlugins,
	ParseContext, TextViewClasses, TextViewCodeAction, TextViewLinkPressEvent, TextViewPart,
	TextViewParts, TextViewRange, mdast,
};
use nsh_core::{
	desktop::MenuRole,
	element::desktop::MenuItem,
	prelude::{
		self, AccessibilityRole, Accessible as _, AdaptiveColor, AnyElement, Bounds, Element as _,
		FontWeight, Interactive as _, IntoElement, IntoReactive, Memo, ParentElement as _,
		PointerEvents, Points, SharedString, Stored, Styled as _, TextSelectionEvent, View, view,
	},
};

use crate::{
	Client, composer,
	overlay::{self, Overlay},
	settings::{self},
	tabs::{self, find},
	timeline::{
		Turn,
		math::ReplyMath,
		mermaid,
		model::{Item, Key, Kind},
	},
	work::{files, files::Reader, saved::Target},
};
use decodex_protocol::{AgentAnswerPair, AgentSnapshotDto};

type Query = Memo<Option<super::find::Query>>;

type Message = Memo<Rc<Item>>;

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
		(node.name == "mermaid").then(|| mermaid::diagram(&node.text).into_element())
	}

	fn inline(&self, node: &mdast::Node, cx: &mut ParseContext<'_>) -> Option<Inline> {
		match node {
			mdast::Node::Image(image) => {
				let path = decodex_protocol::local_markdown_path(&image.url)?;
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
				if !external(&link.url)
					&& decodex_protocol::local_markdown_path(&link.url).is_none() =>
			{
				let label =
					cx.inlines(&link.children).iter().map(Inline::plain_text).collect::<String>();

				Some(Inline::text(label))
			},
			_ => None,
		}
	}
}

pub(crate) fn response(value: &str) -> AnyElement {
	reply(None, value.to_owned(), || options(false), Vec::new, || None).into_element()
}

pub(crate) fn saved_response(client: Client, value: String) -> AnyElement {
	reply(Some(client), value, || options(false), Vec::new, || None).into_element()
}

pub(crate) fn answer_pairs(
	answers: &[AgentAnswerPair],
	query: Option<&super::find::Query>,
) -> View {
	let field = |value: &str| match query.and_then(|q| q.range(value)) {
		Some(found) => prelude::text("")
			.child(prelude::text(value[..found.start].to_owned()))
			.child(
				prelude::text(value[found.clone()].to_owned())
					.bg(|| prelude::rgba(settings::accent_fill(65))),
			)
			.child(prelude::text(value[found.end..].to_owned())),
		None => prelude::text(value.to_owned()),
	};

	view().gap(prelude::px(9.)).min_w_0().selectable(true).children(answers.iter().map(|pair| {
		view()
			.gap(prelude::px(1.))
			.min_w_0()
			.child(
				field(&pair.question)
					.text_size(prelude::px(11.5))
					.line_height(prelude::px(16.))
					.text_color(|| prelude::rgb(settings::muted())),
			)
			.child(
				field(&pair.answer)
					.text_size(prelude::px(12.5))
					.line_height(prelude::px(19.))
					.font_weight(FontWeight::MEDIUM)
					.text_color(|| prelude::rgb(settings::ink())),
			)
	}))
}

pub(super) fn input(item: Message, query: Query) -> impl IntoElement {
	prelude::dynamic(move || {
		if let Some(pairs) = item.with(|i| (!i.answers.is_empty()).then(|| i.answers.clone())) {
			return answer_pairs(&pairs, query.get().as_ref()).into_element();
		}

		let line = if let Some(query) = query.get() {
			item.with(|i| match query.range(&i.text) {
				Some(range) => prelude::text("")
					.child(prelude::text(i.text[..range.start].to_owned()))
					.child(
						prelude::text(i.text[range.clone()].to_owned())
							.bg(|| prelude::rgba(settings::accent_fill(65))),
					)
					.child(prelude::text(i.text[range.end..].to_owned())),
				None => prelude::text(i.text.clone()),
			})
		} else {
			prelude::text(move || item.with(|i| i.text.clone()))
		};

		line.text_size(prelude::px(12.5))
			.line_height(prelude::px(20.))
			.text_color(|| prelude::rgb(settings::ink()))
			.into_element()
	})
}

pub(super) fn completed_answer(current: &Item) -> Option<(Turn, String)> {
	let Key::Native(turn, id) = &current.key else {
		return None;
	};
	let metrics = current.metrics.as_deref()?;

	if current.streaming
		|| current.kind != Kind::Answer
		|| metrics.status.as_deref().is_some_and(|status| status != "completed")
	{
		return None;
	}

	Some((turn.clone(), id.clone()))
}

pub(super) fn live_response(
	markdown: impl Fn() -> String + 'static,
	streaming: impl Fn() -> bool + 'static,
	client: Client,
	item: Message,
	query: Query,
) -> AnyElement {
	let streaming = prelude::computed(streaming);
	let completed = prelude::computed(move || item.with(|i| completed_answer(i)));
	let choice = prelude::computed(move || {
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
	let matched = prelude::computed(move || {
		let query = query.get()?;

		(!streaming.get()).then(|| item.with(|i| search_range(&i.text, &query)))?
	});
	let body = reply(
		Some(client),
		move || Some(SharedString::from(markdown())),
		move || options(streaming.get()),
		move || {
			matched
				.get()
				.or_else(|| choice.with(|value| value.as_ref().map(|(r, _)| *r)))
				.into_iter()
				.collect()
		},
		move || matched.get().map(|_| 0),
	);
	let Some(source) = client.selected.get_untracked() else { return body.into_element() };
	let document = prelude::element_ref();
	let passage = prelude::stored(String::new());
	let selected = prelude::signal(None::<(Bounds<Points>, crate::tabs::SideChatSource)>);
	let quote = move |origin: &crate::tabs::SideChatSource| {
		let text = passage.get();

		selected.set(None);

		if !text.trim().is_empty()
			&& can_quote(client)
			&& crate::tabs::SideChatSource::current(client).as_ref() == Some(origin)
		{
			if find::active(client) {
				find::dismiss(client);
			}

			document.clear_selection();
			client.quote_reply(&text);
		}
	};
	// The outer selectable view owns the menu for the entire reply.
	let selectable = body
		.element_ref(&document)
		.selectable(true)
		.on_text_selection_change(move |selection: &TextSelectionEvent| {
			if selection.dragging {
				selected.set(None);

				return;
			}

			passage.with(|value| value.clone_from(&selection.text));
			selected.set(if selection.text.trim().is_empty() || !can_quote(client) {
				None
			} else {
				selection.bounds.zip(crate::tabs::SideChatSource::current(client))
			});
		})
		.context_menu(move || reply_menu(client, &source, completed, passage, quote));

	view()
		.relative()
		.min_w_0()
		.child(selectable)
		.child(prelude::dynamic(move || {
			let (bounds, origin) = selected.get()?;

			if !can_quote(client)
				|| crate::tabs::SideChatSource::current(client).as_ref() != Some(&origin)
			{
				return None;
			}

			overlay::dismiss_on_dialog(selected);

			Some(quote_action(bounds, move || quote(&origin)))
		}))
		.child(prelude::dynamic(move || choice.get().map(|(_, hint)| hint.buttons(client))))
		.into_element()
}

fn reply_menu(
	client: Client,
	source: &str,
	completed: Memo<Option<(Turn, String)>>,
	passage: Stored<String>,
	quote: impl Fn(&crate::tabs::SideChatSource) + 'static,
) -> Option<Vec<MenuItem>> {
	let mut menu = Vec::new();

	if can_quote(client)
		&& let Some(origin) = crate::tabs::SideChatSource::current(client)
	{
		menu.push(MenuItem::new("Quote in this chat").on_select(move || quote(&origin)));
	}

	if let Some(origin) = tabs::creation_source(client) {
		menu.push(MenuItem::new("Ask in side chat").on_select(move || {
			let text = passage.get();

			if crate::tabs::SideChatSource::current(client).as_ref() == Some(&origin)
				&& !text.trim().is_empty()
			{
				client.ask_in_side_chat(&text);
			}
		}));
	}

	if client.selected.get().as_deref() == Some(source)
		&& let Some((turn, id)) = completed.get()
		&& let Some(target) = Target::new(client, &turn.thread, &turn.turn, &id)
	{
		menu.push(MenuItem::new(target.label()).on_select(move || target.toggle(client)));
	}
	// A custom NSH menu replaces the system menu. Keep the native selection roles.
	if menu.is_empty() {
		return None;
	}

	menu.splice(
		..0,
		[
			MenuItem::role(MenuRole::Copy),
			MenuItem::role(MenuRole::SelectAll),
			MenuItem::separator(),
		],
	);

	Some(menu)
}

fn can_quote(client: Client) -> bool {
	composer::can_add_context(client) && !client.browser.is_browsing()
}

// Keep the anchor in document coordinates so it moves with the passage while scrolling.
fn quote_action(bounds: Bounds<Points>, quote: impl Fn() + 'static) -> View {
	let button = view()
		.role(AccessibilityRole::Button)
		.label("Quote in this chat")
		.test_id("quote-in-chat")
		.focusable(true)
		.cursor_pointer()
		.h(prelude::px(24.))
		.px(prelude::px(9.))
		.rounded(prelude::px(8.))
		.justify_center()
		.hover(|style| style.bg(prelude::rgba(settings::accent_fill(32))))
		.focus_visible(|style| style.bg(prelude::rgba(settings::accent_fill(32))))
		.on_press(quote)
		.child(
			prelude::text("Quote")
				.text_size(prelude::px(12.))
				.font_weight(FontWeight::MEDIUM)
				.text_color(move || prelude::rgb(settings::ink())),
		);
	// A button inside the reply participates in NSH's own selection hit testing.
	// The leading spacer can shrink so even a selection at the right edge fits.
	let x = (bounds.center().x.0 - 30.).max(0.);

	view()
		.absolute()
		.left_0()
		.right_0()
		.top(bounds.top() - prelude::px(36.))
		.flex_row()
		.pointer_events(PointerEvents::BoxNone)
		.child(
			view().w(prelude::px(x)).min_w_0().flex_shrink(1.).pointer_events(PointerEvents::None),
		)
		.child(Overlay::Menu.view().flex_none().p(prelude::px(3.)).child(button))
}

fn parser(streaming: bool) -> nsh_base::text_view::Parser {
	nsh_base::text_view::Parser::new()
		.options(options(streaming))
		.plugin(ReplyMath)
		.plugin(ReplyLinks)
}

// Find navigates one message at a time. Mark its first visible match with NSH's own ranges.
fn search_range(markdown: &str, query: &super::find::Query) -> Option<TextViewRange> {
	let plain = parser(false).markdown(markdown).plain_text();
	let hit = query.range(&plain)?;
	let start = u32::try_from(plain[..hit.start].encode_utf16().count()).ok()?;
	let length = u32::try_from(plain[hit].encode_utf16().count()).ok()?;

	Some(TextViewRange::new(start, start.checked_add(length)?))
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

	let doc = parser(false).markdown(markdown);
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

fn chat_target(snapshot: &AgentSnapshotDto, url: &str) -> Option<String> {
	let thread = url.strip_prefix("codex://threads/")?;
	let mut matches = snapshot.work_items.iter().filter(|w| {
		w.codex_thread_id.as_deref() == Some(thread) && !snapshot.archived_work_ids.contains(&w.id)
	});
	let item = matches.next()?;

	matches.next().is_none().then(|| item.id.clone())
}

fn reply(
	client: Option<Client>,
	markdown: impl IntoReactive<Option<SharedString>>,
	mode: impl IntoReactive<MarkdownOptions>,
	marks: impl Fn() -> Vec<TextViewRange> + 'static,
	current: impl Fn() -> Option<u32> + 'static,
) -> View {
	prelude::provide_context(typography());
	prelude::provide_context(MarkdownPlugins::new().with(ReplyMath).with(ReplyLinks));

	let notice = prelude::signal("");
	let reader = Reader::new();
	let document = text_view::text_view()
		.markdown(markdown.into_reactive())
		.options(mode.into_reactive())
		.search_matches(marks)
		.current_search_match(current)
		.selectable(true)
		.classes(move || TextViewClasses {
			// NSH also binds a reactive system foreground on the text view. Resolve
			// the app's ink at the class layer so it wins on appearance changes.
			root: Some(format!("text-[#{:06x}]", settings::ink()).into()),
			link: Some(format!("text-[#{:06x}]", settings::accent()).into()),
			// The column has a 14 pt gap. Allow 24 pt above a heading and 8 pt below.
			heading: Some("mt-[10px] first:mt-0 -mb-[6px] last:mb-0".into()),
			// Let prose wrap in the available width. Keep room for three full-width
			// characters and padding per column before the native table scrolls.
			table_grid: Some("min-w-0 grid-cols-none auto-cols-[minmax(64px,auto)]".into()),
			..Default::default()
		})
		// The action slot keeps streaming and completed tables on the same grid.
		// The NSH streaming subgrids ignore table_grid.
		.render_table_actions(|_| view().hidden())
		.code_block_actions(vec![TextViewCodeAction::new("copy").with_label("Copy")])
		.on_link_press(move |event: &TextViewLinkPressEvent| {
			let url = event.url.clone();

			notice.set("");

			if let Some(client) = client
				&& let Some(id) =
					client.snapshot.with_untracked(|s| chat_target(s.as_deref()?, &url))
			{
				client.open(id);

				return;
			}

			prelude::spawn(async move {
				if external(&url) {
					if !prelude::open_url(url.to_string()).await {
						notice.set("The link could not open. Right-click to copy its address.");
					}
				} else if let Some(path) = decodex_protocol::local_markdown_path(&url) {
					if !reader.show(&path) && !files::open_file(path).await {
						notice.set("This file could not open. Check the path and permissions.");
					}
				} else {
					notice.set("This link cannot open here. Right-click to copy its address.");
				}
			});
		});

	view().w_full().min_w_0().child(document).child(reader.inline()).child(prelude::when(
		move || !notice.get().is_empty(),
		move || {
			prelude::text(move || notice.get())
				.role(AccessibilityRole::Alert)
				.mt(prelude::px(4.))
				.text_size(prelude::px(12.))
				.text_color(prelude::rgb(settings::muted()))
		},
	))
}

fn options(streaming: bool) -> MarkdownOptions {
	// Render raw HTML literally. Image labels are safe to display without a network request.
	MarkdownOptions {
		math: true,
		html: false,
		images: false,
		preserve_line_breaks: true,
		streaming,
		..Default::default()
	}
}

fn external(url: &str) -> bool {
	url.starts_with("https://") || url.starts_with("http://") || url.starts_with("codex://threads/")
}

fn typography() -> TextViewParts {
	const LIST_LINE: f32 = 20.;

	TextViewParts::new()
		.part(TextViewPart::Root, |s| {
			s.min_w_0()
				.gap(prelude::px(14.))
				.text_size(prelude::px(12.5))
				.line_height(prelude::px(20.))
				.text_color(prelude::rgb(settings::ink()))
		})
		.part(TextViewPart::Heading, |s| {
			s.font_weight(FontWeight::SEMIBOLD)
				.letter_spacing(prelude::px(0.))
				.text_size(prelude::px(12.5))
				.line_height(prelude::px(20.))
		})
		.part(TextViewPart::Heading1, |s| {
			s.text_size(prelude::px(20.)).line_height(prelude::px(27.))
		})
		.part(TextViewPart::Heading2, |s| {
			s.text_size(prelude::px(16.)).line_height(prelude::px(23.))
		})
		.part(TextViewPart::Heading3, |s| s.text_size(prelude::px(14.)))
		.part(TextViewPart::Strong, |s| s.font_weight(FontWeight::MEDIUM))
		// NSH binds the default search tint. Bind our decision tint at the same
		// layer so a theme change updates existing highlights too.
		.part(TextViewPart::SearchMatch, |s| {
			s.bg(|| {
				prelude::rgb(settings::palette().green).alpha(if crate::dark() {
					0.25
				} else {
					0.29
				})
			})
		})
		.part(TextViewPart::Link, |s| s.no_underline().cursor_pointer())
		.part(TextViewPart::List, |s| s.gap(prelude::px(3.)))
		// NSH positions the marker outside the text flow, even for an empty item.
		.part(TextViewPart::ListItem, |s| {
			s.ps(prelude::px(14.)).min_h(|| prelude::px(LIST_LINE * prelude::font_scale()))
		})
		.part(TextViewPart::OrderedList, |s| s.ps(prelude::px(6.)))
		.part(TextViewPart::ListMarker, |s| {
			s.text_color(prelude::rgb(settings::muted())).line_height(prelude::px(LIST_LINE))
		})
		.part(TextViewPart::Blockquote, |s| {
			s.ps(prelude::px(13.))
				.py(prelude::px(2.))
				.border_s(prelude::px(3.))
				.border_color(prelude::rgba(settings::accent_fill(110)))
				.text_color(prelude::rgb(settings::muted()))
		})
		.part(TextViewPart::Code, |s| {
			s.font_family(settings::code_font_family())
				.text_size(prelude::px(12.5))
				.bg(prelude::rgba((settings::muted() << 8) | ((255_f32 * 0.1) as u32)))
		})
		.part(TextViewPart::CodeBlock, |s| {
			s.rounded(prelude::px(9.))
				.border_color(prelude::rgba((settings::muted() << 8) | ((255_f32 * 0.19) as u32)))
				.bg(AdaptiveColor::rgb(0xf0f2f6, 0x181e29))
		})
		.part(TextViewPart::CodeBlockCode, |s| {
			let size = settings::code_block_size();

			s.font_family(settings::code_font_family())
				.text_size(prelude::px(size))
				.line_height(prelude::px(size * 20. / 12.5))
				.px(prelude::px(12.))
				.py(prelude::px(10.))
		})
		.part(TextViewPart::TableCell, |s| {
			s.px(prelude::px(9.))
				.py(prelude::px(6.))
				.text_size(prelude::px(12.5))
				.line_height(prelude::px(19.))
				.border_color(prelude::rgba((settings::muted() << 8) | ((255_f32 * 0.16) as u32)))
		})
		.part(TextViewPart::TableHeaderCell, |s| {
			s.text_color(prelude::rgb(settings::ink()))
				.font_weight(FontWeight::SEMIBOLD)
				.bg(prelude::rgba((settings::muted() << 8) | ((255_f32 * 0.09) as u32)))
		})
		.part(TextViewPart::Rule, |s| {
			s.my(prelude::px(2.))
				.border_color(prelude::rgba((settings::muted() << 8) | ((255_f32 * 0.22) as u32)))
		})
}

#[cfg(test)]
mod tests {
	use nsh_base::text_view::{Block, Inline, MarkdownStream};
	use nsh_core::{
		ApproxTextEngine, Core, MountItem, PayloadValue, ROOT_ID, TextEngine,
		desktop::{MenuItem, MenuRole},
		element::Root,
		prelude::{
			self, Bounds, Component, EventKind, EventPayload, IntoElement, NoEvent,
			ParentElement as _, Scope, Styled as _, component, view,
		},
	};
	use nsh_platform_macos::CoreTextEngine;

	use crate::timeline::{Item, pages::tests, rich_text};

	struct ExampleFixture;
	impl Component for ExampleFixture {
		type Event = NoEvent;
		type Props = ();

		fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
			let client = crate::Client::new();

			client.snapshot.set(Some(crate::client::tests::snapshot(&["beach"]).into()));
			client.selected.set(Some("beach".into()));
			client.draft.set("Notes".into());

			let body = "A short answer";
			let content = tests::message("a", "b", "agentMessage", body);
			let item = std::rc::Rc::new(Item::native("thread-beach", &content).expect("answer"));

			view()
				.size_full()
				.pt(prelude::px(48.))
				.child(super::live_response(
					move || body.into(),
					|| false,
					client,
					prelude::computed(move || item.clone()),
					prelude::computed(|| None),
				))
				.child(prelude::text(move || client.draft.get()))
		}
	}

	#[test]
	fn native_replies_keep_single_line_breaks_while_streaming_and_on_replay() {
		for streaming in [true, false] {
			assert!(super::options(streaming).preserve_line_breaks);
		}
	}

	fn check_quoted_draft(use_menu: bool) {
		let mut core =
			Core::new(ApproxTextEngine, prelude::size(prelude::px(220.), prelude::px(180.)));

		core.mount_root(&Root::new::<ExampleFixture>(|| ()));

		let mount = core.commit().expect("reply");
		let (document, menu) = mount
			.items
			.iter()
			.find_map(|entry| match entry {
				MountItem::ViewProps { id, props } if props.selectable_view =>
					Some((*id, props.context_menu.as_deref()?)),
				_ => None,
			})
			.expect("selectable reply");
		let [
			MenuItem::Action(copy),
			MenuItem::Action(all),
			MenuItem::Separator,
			MenuItem::Action(quote_item),
			..,
		] = menu
		else {
			panic!("missing reply actions: {menu:?}");
		};

		assert_eq!(copy.role, Some(MenuRole::Copy));
		assert_eq!(all.role, Some(MenuRole::SelectAll));
		assert_eq!(quote_item.label, "Quote in this chat");

		let select = |dragging| {
			EventPayload::Map(vec![
				("text", PayloadValue::Str("answer".into())),
				(
					"bounds",
					PayloadValue::Bounds(Bounds::new(
						prelude::point(prelude::px(179.), prelude::px(0.)),
						prelude::size(prelude::px(40.), prelude::px(20.)),
					)),
				),
				("dragging", PayloadValue::Bool(dragging)),
			])
		};
		let quote = |entry: &MountItem| match entry {
			MountItem::ViewProps { id, props }
				if props.test_id.as_deref() == Some("quote-in-chat") =>
				Some(*id),
			_ => None,
		};

		assert!(core.component_event(document, EventKind::SelectionChange, &select(true)));
		assert!(core.commit().is_none_or(|updates| updates.items.iter().find_map(quote).is_none()));
		assert!(core.component_event(document, EventKind::SelectionChange, &select(false)));

		let action = core.commit().expect("selection").items.iter().find_map(quote).expect("Quote");
		let hit = core.measure(action).expect("visible quote button");

		assert!(hit.page.x + hit.frame.size.width <= prelude::px(220.));
		assert!(hit.page.y + hit.frame.size.height <= prelude::px(48.));

		if use_menu {
			let choice =
				EventPayload::Map(vec![("id", PayloadValue::Number(quote_item.id as f64))]);

			assert!(core.component_event(ROOT_ID, EventKind::Menu, &choice));
		} else {
			assert!(core.component_event(action, EventKind::Press, &EventPayload::None));
		}

		let result = core.commit().expect("quoted draft");

		assert!(result.items.iter().any(
			|m| matches!(m, MountItem::Text {text,..} if text.text == "Notes\n\n> answer\n\n")
		));
		assert!(core.measure(action).is_none());
	}

	#[test]
	fn only_exact_active_chat_links_open_in_the_current_window() {
		let mut s = crate::client::tests::snapshot(&["tour", "tour-2"]);
		let link = "codex://threads/thread-tour";

		assert_eq!(super::chat_target(&s, link).as_deref(), Some("tour"));
		assert_eq!(super::chat_target(&s, "codex://threads/thread-tou"), None);
		assert_eq!(super::chat_target(&s, "https://threads/thread-tour"), None);

		s.archived_work_ids.insert("tour".into());

		assert_eq!(super::chat_target(&s, link), None);
	}

	#[test]
	fn a_question_is_marked_on_the_visible_utf16_text_only_when_unambiguous() {
		let before = "📍 **Q742**\n\n标牌";
		let question = "用中文还是双语？";
		let answer = format!("{before}用**中文**还是双语？");
		let mark = super::question_range(&answer, question).unwrap();
		let plain = rich_text::parser(false).markdown(&answer).plain_text();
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
		let units: Vec<_> =
			rich_text::parser(false).markdown(&list).plain_text().encode_utf16().collect();

		assert_eq!(
			String::from_utf16(&units[mark.start as usize..mark.end as usize]).unwrap(),
			question
		);
	}

	#[test]
	fn finding_a_phrase_marks_visible_text_after_unicode_and_markdown() {
		let mut query =
			super::super::find::Query { term: "tidal range".into(), options: Default::default() };
		let source = "🌊 **潮差**\n\nThe **Tidal** range is 2.4 m.";
		let span = super::search_range(source, &query).unwrap();
		let plain = rich_text::parser(false).markdown(source).plain_text();
		let units: Vec<_> = plain.encode_utf16().collect();

		assert_eq!(
			String::from_utf16(&units[span.start as usize..span.end as usize]).unwrap(),
			"Tidal range"
		);

		query.options.case_sensitive = true;

		assert!(super::search_range(source, &query).is_none());

		query.term = "range".into();
		query.options.whole_word = true;

		assert!(super::search_range("ranges", &query).is_none());
	}

	#[test]
	fn a_streaming_diagram_remains_code_until_the_fence_closes() {
		let mut reply = MarkdownStream::new(rich_text::parser(true));
		let source = "Dates\n\n```mermaid\nflowchart LR\nA --> B\n";

		assert!(matches!(&reply.update(source).blocks[1], Block::CodeBlock(_)));

		let complete = format!("{source}```\n\nMore");
		let result = reply.update(complete.clone());

		assert!(
			matches!(&result.blocks[1],Block::Custom(block) if block.name=="mermaid" && block.text=="flowchart LR\nA --> B")
		);
		assert_eq!(result, rich_text::parser(false).markdown(&complete));
		assert!(matches!(
			&rich_text::parser(false).markdown("~~~~mermaid\nA\n~~~").blocks[0],
			Block::CodeBlock(_)
		));
	}

	#[test]
	fn native_math_survives_streaming_and_keeps_code_literal() {
		let source = "Travel $x^2$.\n\n$$\ny^2\n$$\n\n`$x^2$`";
		let doc = rich_text::parser(false).markdown(source);

		assert!(
			matches!(&doc.blocks[0], Block::Paragraph{content,..} if content.iter().any(|part|matches!(part,Inline::Math{tex} if tex=="x^2")))
		);
		assert!(matches!(&doc.blocks[1], Block::Math{tex} if tex=="y^2"));
		assert!(
			matches!(&doc.blocks[2], Block::Paragraph{content,..} if content[0].plain_text()=="$x^2$")
		);
		assert_eq!(doc, rich_text::parser(true).markdown(source));
	}

	#[test]
	fn a_streaming_link_and_code_keep_their_text_when_the_answer_is_saved() {
		let mut reply = MarkdownStream::new(rich_text::parser(true));
		let partial = reply.update("See [the itinerary](https://exa");

		assert_eq!(partial.plain_text(), "See the itinerary");

		let complete =
			"See [the itinerary](https://example.com/trip)\n\n```text\n09:30 **Train**\n```\n";
		let document = reply.update(complete);

		assert_eq!(document, rich_text::parser(false).markdown(complete));
		assert!(
			matches!(&document.blocks[1], Block::CodeBlock(code) if code.code == "09:30 **Train**")
		);
	}

	#[test]
	fn images_never_load_and_the_outer_link_owns_a_thumbnail() {
		let doc = rich_text::parser(false).markdown(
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
		let doc = rich_text::parser(false)
			.markdown("<b>Route</b> [notes](javascript:alert)\n\n`https://example.com`");

		assert_eq!(doc.plain_text(), "<b>Route</b> notes\n\nhttps://example.com");
		assert!(matches!(&doc.blocks[0], Block::Paragraph { content, .. }
			if content.iter().all(|item| matches!(item, Inline::Text { .. }))));
		assert!(matches!(&doc.blocks[1], Block::Paragraph { content, .. }
			if matches!(content.as_slice(), [Inline::Code { .. }])));
	}

	#[tokio::test]
	async fn blank_sign_up_rows_clear_each_other_and_the_reply_footer() {
		#[derive(Clone, PartialEq, nsh_core::prelude::Props)]
		struct ExampleProps {
			streaming: bool,
		}

		#[component]
		fn Example(props: ExampleProps) -> impl IntoElement {
			// The streaming parser holds back a marker until its line is complete.
			let list = "Sign up below\n\n1.\n2.\n3.\n";

			view()
				.size_full()
				.child(super::reply(
					None,
					if props.streaming { list } else { list.trim_end() },
					move || super::options(props.streaming),
					Vec::new,
					|| None,
				))
				.child(prelude::text("Footer"))
		}

		for (streaming, scale) in [(true, 1.), (false, 1.), (true, 1.5), (false, 1.5)] {
			let window = prelude::size(prelude::px(320.), prelude::px(360.));
			let mut core = Core::new(CoreTextEngine::default(), window);

			// NSH supplies the same scale to CoreText and the reactive view environment.
			core.set_font_scale(scale);
			core.set_environment(nsh_core::element::Environment {
				window,
				font_scale: scale,
				..Default::default()
			});
			core.mount_root(&Root::new::<Example>(move || ExampleProps { streaming }));

			let mount = core.commit().expect("reply");
			let mut bottom = prelude::px(0.);

			for label in ["1.", "2.", "3.", "Footer"] {
				let id = mount
					.items
					.iter()
					.find_map(|item| match item {
						MountItem::Text { id, text, .. } if text.text == label => Some(*id),
						_ => None,
					})
					.unwrap_or_else(|| panic!("Missing {label} (streaming={streaming})"));
				let row = core.measure(id).unwrap();

				assert!(
					row.page.y >= bottom,
					"{label} overlaps the previous line (streaming={streaming}, scale={scale}, y={:?}, bottom={bottom:?})",
					row.page.y
				);

				bottom = row.page.y + row.frame.size.height;
			}
		}
	}

	#[tokio::test]
	async fn checklist_table_wraps_long_chinese_sentences_in_the_reply() {
		const TABLE: &str = "| 事项 | 何时检查 | 出发前要做的事 |\n\
			| --- | --- | --- |\n\
			| 交通 | 出发的前一天晚上 | 确认第二天出发的火车车次、出发时间和站台，提前下载车票并将电子凭证保存在手机上以便在网络不稳定时也能顺利进站。 |\n\
			| 住宿 | 办理入住前 | 与酒店确认最晚办理入住的时间。 |";

		#[derive(Clone, PartialEq, nsh_core::prelude::Props)]
		struct ExampleProps {
			streaming: bool,
		}

		#[component]
		fn Example(props: ExampleProps) -> impl IntoElement {
			view().size_full().child(super::reply(
				None,
				TABLE,
				move || super::options(props.streaming),
				Vec::new,
				|| None,
			))
		}

		for (width, streaming) in
			[(620., false), (340., false), (620., true), (340., true), (160., false)]
		{
			let mut core = Core::new(
				CoreTextEngine::default(),
				prelude::size(prelude::px(width), prelude::px(800.)),
			);

			core.mount_root(&Root::new::<Example>(move || ExampleProps { streaming }));

			let mount = core.commit().expect("reply");
			let content = mount
				.items
				.iter()
				.find_map(|item| match item {
					MountItem::ScrollContent { size, .. } => Some(size.width),
					_ => None,
				})
				.expect("native table scroll view");

			if width == 160. {
				assert!(content > prelude::px(width), "very narrow tables must still scroll");
			} else {
				assert!(
					content <= prelude::px(width),
					"table overflows at {width} pt (streaming={streaming})"
				);
			}

			let (id, text, layout) = mount
				.items
				.iter()
				.find_map(|item| match item {
					MountItem::Text { id, text, layout, .. }
						if text.text.ends_with("顺利进站。") =>
						Some((*id, &text.text, layout)),
					_ => None,
				})
				.expect("complete sentence");
			let cell = core.measure(id).unwrap();
			let lines = CoreTextEngine::default().lines(layout);

			assert!(lines.len() > 1);
			assert!(lines.iter().all(|line| cell.page.x + line.x + line.width <= content));
			assert_eq!(lines.last().unwrap().end as usize, text.encode_utf16().count());
		}
	}

	#[tokio::test]
	async fn a_finished_selection_offers_a_single_quote_in_the_existing_draft() {
		check_quoted_draft(false);
		check_quoted_draft(true);
	}
}
