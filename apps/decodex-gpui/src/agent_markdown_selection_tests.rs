//! Select what the reader sees across rich-text block boundaries.
use gpui::{
	ClipboardItem, Context, Entity, IntoElement, MouseButton, ParentElement as _, Pixels, Render,
	ScrollDelta, ScrollEvent, ScrollSource, Styled as _, TestAppContext, TouchPhase,
	VisualTestContext, Window,
};

use crate::{composer_input::Copy, shell::agent_surface::markdown::CODE_BLOCK_GAP};

struct Preview {
	text: String,
	process: bool,
}
impl Render for Preview {
	fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
		gpui::div().w(gpui::px(400.)).child(if self.process {
			super::render_process(&self.text, "selection-preview")
		} else {
			super::render(&self.text, "selection-preview")
		})
	}
}

#[gpui::test]
fn whole_blocks_keep_markers_after_another_paragraph(cx: &mut TestAppContext) {
	cx.update(crate::composer_input::bind_keys);

	for (source, selector, expected) in [
		("Before.\n\n## Heading\n\nAfter.", "selection-preview-1", "## Heading"),
		("Before.\n\n- Book\n\nAfter.", "selection-preview-1-0-text-0", "- Book"),
		("Before.\n\n> Quote\n\nAfter.", "selection-preview-1-0", "> Quote"),
	] {
		let (_, visual) =
			cx.add_window_view(|_, _| Preview { text: source.into(), process: false });

		draw(visual);

		let bounds = visual.debug_bounds(selector).expect("marked block");
		let at = gpui::point(bounds.left() + gpui::px(2.), bounds.top() + gpui::px(8.));

		visual.simulate_mouse_down(at, MouseButton::Right, Default::default());
		visual.simulate_mouse_up(at, MouseButton::Right, Default::default());
		visual.simulate_keystrokes("cmd-c");
		visual.update(|_, cx| {
			assert_eq!(
				cx.read_from_clipboard().and_then(|item| item.text()).as_deref(),
				Some(expected)
			)
		});
	}
}

fn draw(cx: &mut VisualTestContext) {
	cx.update(|window, cx| {
		window.resize(gpui::size(gpui::px(700.), gpui::px(600.)));
		window.draw(cx).clear(cx);
	});
}

#[gpui::test]
fn list_markers_stay_close_and_wrapped_items_share_the_text_edge(cx: &mut TestAppContext) {
	for source in [
		"- A long first item that wraps onto another line so the hanging indent remains visible and easy to follow.\n- Short item.",
		"99. A long first item that wraps onto another line so the hanging indent remains visible and easy to follow.\n100. Short item.",
	] {
		let (_, visual) =
			cx.add_window_view(|_, _| Preview { text: source.into(), process: false });

		draw(visual);

		let first = visual.debug_bounds("markdown-list-content-selection-preview-0-0").unwrap();
		let second = visual.debug_bounds("markdown-list-content-selection-preview-0-1").unwrap();
		let marker = visual.debug_bounds("markdown-list-marker-selection-preview-0-0").unwrap();

		assert_eq!(first.left() - marker.right(), gpui::px(6.));
		assert_eq!(first.left(), second.left());
		assert!(first.size.height > second.size.height, "the first item must wrap");
	}
}

fn copy_drag(
	cx: &mut VisualTestContext,
	first: &'static str,
	last: &'static str,
	reverse: bool,
) -> String {
	let first = cx.debug_bounds(first).expect("first text");
	let last = cx.debug_bounds(last).expect("last text");
	let start = gpui::point(first.left() + gpui::px(1.), first.top() + gpui::px(8.));
	let end = gpui::point(last.right() + gpui::px(20.), last.bottom() + gpui::px(8.));
	let (start, end) = if reverse {
		(end - gpui::point(gpui::px(21.), gpui::px(9.)), start)
	} else {
		(start, end)
	};

	cx.simulate_mouse_down(start, MouseButton::Left, Default::default());
	cx.simulate_mouse_move(end, MouseButton::Left, Default::default());
	cx.simulate_mouse_up(end, MouseButton::Left, Default::default());
	cx.simulate_keystrokes("cmd-c");

	cx.update(|_, cx| {
		cx.read_from_clipboard().and_then(|item| item.text()).expect("copied selection")
	})
}

#[gpui::test]
fn one_drag_selects_multiple_paragraphs_in_both_directions(cx: &mut TestAppContext) {
	cx.update(crate::composer_input::bind_keys);

	let (preview, visual) = cx.add_window_view(|_, _| Preview {
		text: "First **paragraph**.\n\nSecond 中文 paragraph.\n\nThird paragraph.".into(),
		process: false,
	});

	for process in [false, true] {
		preview.update(visual, |s, cx| {
			s.process = process;

			cx.notify();
		});

		draw(visual);

		for reverse in [false, true] {
			assert_eq!(
				copy_drag(visual, "selection-preview-0", "selection-preview-2", reverse),
				"First **paragraph**.\n\nSecond 中文 paragraph.\n\nThird paragraph."
			);
		}
	}
}

#[gpui::test]
fn selection_crosses_lists_and_code_without_copying_controls(cx: &mut TestAppContext) {
	cx.update(crate::composer_input::bind_keys);

	let (_, visual) = cx.add_window_view(|_, _| Preview {
		text: "Before.\n\n- First item\n- Second item\n\n```rs\nlet book = \"茶\";\n```\n\nAfter."
			.into(),
		process: false,
	});

	draw(visual);

	assert_eq!(
		copy_drag(visual, "selection-preview-0", "selection-preview-3", false),
		"Before.\n\n- First item\n- Second item\n\n```rs\nlet book = \"茶\";\n```\n\nAfter."
	);
}

#[gpui::test]
fn selection_preserves_table_cells_and_quote_paragraphs(cx: &mut TestAppContext) {
	cx.update(crate::composer_input::bind_keys);

	let (_, visual) = cx.add_window_view(|_, _| Preview {
		text: "> First quote.\n>\n> Second quote.\n\n| Book | Pages |\n|---|---|\n| Dune | 100 |\n\nDone.".into(),
		process: false,
	});

	draw(visual);

	assert_eq!(
		copy_drag(visual, "selection-preview-0-0", "selection-preview-2", false),
		"> First quote.\n>\n> Second quote.\n\n| Book | Pages |\n|---|---|\n| Dune | 100 |\n\nDone."
	);
}

#[gpui::test]
fn explicit_outputs_share_the_source_frame_and_other_fences_remain_separate(
	cx: &mut TestAppContext,
) {
	const SOURCE: &str = concat!(
		"```python\nprint('ready')\n```\n\n",
		"```output\nready\n```\n\n",
		"```python\nprint('review')\n```\n\n",
		"```text\nIndependent note\n```\n\n",
		"```sh\npreview status\n```\n\n",
		"**输出：**\n\n",
		"```text\nreview\n```",
	);

	for process in [false, true] {
		let (_, visual) = cx.add_window_view(|_, _| Preview { text: SOURCE.into(), process });

		draw(visual);

		let [first, output, second, independent, command, labeled_output] = [
			"code-block-selection-preview-0",
			"code-block-selection-preview-1",
			"code-block-selection-preview-2",
			"code-block-selection-preview-3",
			"code-block-selection-preview-4",
			"code-block-selection-preview-6",
		]
		.map(|selector| visual.debug_bounds(selector).unwrap());
		let label = visual.debug_bounds("selection-preview-5").unwrap();
		let first_example =
			visual.debug_bounds("markdown-code-example-selection-preview-0").unwrap();
		let labeled_example =
			visual.debug_bounds("markdown-code-example-selection-preview-4").unwrap();

		for (frame, source, result) in
			[(first_example, first, output), (labeled_example, command, labeled_output)]
		{
			assert_eq!(frame.intersect(&source), source);
			assert_eq!(frame.intersect(&result), result);
		}

		assert!(first_example.intersect(&second).is_empty());
		assert!(visual.debug_bounds("markdown-code-example-selection-preview-2").is_none());
		assert_eq!(output.top() - first.bottom(), gpui::px(1.));

		let independent_gap = CODE_BLOCK_GAP + gpui::px(2.);

		assert_eq!(second.top() - output.bottom(), independent_gap);
		assert_eq!(independent.top() - second.bottom(), independent_gap);
		assert_eq!(command.top() - independent.bottom(), independent_gap);
		assert!(command.bottom() < label.top());
		assert_eq!(labeled_output.top(), label.bottom());
	}
}

#[gpui::test]
fn table_alignment_keeps_visible_cells_selectable_and_limits_wrapping_width(
	cx: &mut TestAppContext,
) {
	cx.update(crate::composer_input::bind_keys);

	let (preview, visual) = cx.add_window_view(|_, _| Preview {
		text: "| Book | Pages |\n|:---|---:|\n| Dune | 100 |\n| Example | This longer cell wraps across more than one line at the available column width. |".into(),
		process: false,
	});

	draw(visual);

	let number = visual.debug_bounds("selection-preview-0-1-1").expect("right-aligned text");
	let column = visual.debug_bounds("cell-selection-preview-0-1-1").expect("number column");

	assert!(number.left() > column.center().x);
	assert!(number.right() < column.right());

	let wrapped = visual.debug_bounds("selection-preview-0-2-1").expect("wrapped text");
	let column = visual.debug_bounds("cell-selection-preview-0-2-1").expect("wrapped column");

	assert!(wrapped.size.height > number.size.height);
	assert!(wrapped.right() < column.right());

	visual.simulate_mouse_down(number.center(), MouseButton::Right, Default::default());
	visual.simulate_mouse_up(number.center(), MouseButton::Right, Default::default());
	visual.simulate_keystrokes("cmd-c");
	visual.update(|_, cx| {
		// Copy keeps the authored padding when the entire cell is selected.
		assert_eq!(cx.read_from_clipboard().and_then(|item| item.text()).as_deref(), Some(" 100 "));
	});

	let table_right = column.right();

	preview.update(visual, |preview, cx| {
		preview.text = "| Book | Pages |\n|:---|---:|\n| Dune | 100 |".into();

		cx.notify();
	});

	draw(visual);

	let header = visual.debug_bounds("cell-selection-preview-0-0-1").unwrap();
	let number = visual.debug_bounds("cell-selection-preview-0-1-1").unwrap();
	let short_table = visual.debug_bounds("table-selection-preview-0").unwrap();

	assert_eq!(header.left(), number.left());
	assert_eq!(header.right(), number.right());
	assert_eq!(number.right(), short_table.right() - super::TABLE_PANE_INSET - gpui::px(1.));
	assert!(short_table.right() < table_right, "a short table should fit its cells");

	verify_table_alignment_after_reset(preview, visual, table_right);
}

fn verify_table_alignment_after_reset(
	preview: Entity<Preview>,
	visual: &mut VisualTestContext,
	table_right: Pixels,
) {
	preview.update(visual, |preview, cx| {
		    preview.text = concat!(
			    "| Step | Where | What to confirm |\n",
			    "|---|---|---|\n",
			    "| Read | `release_notes.md` | The draft opens and the release heading is present. |\n",
			    "| Compare | Local Markdown preview | Headings, links, and code examples match the draft in the rendered view. |",
		    )
		    .into();

		    cx.notify();
	    });

	draw(visual);

	let read = visual.debug_bounds("selection-preview-0-1-0").unwrap();
	let compare = visual.debug_bounds("selection-preview-0-2-0").unwrap();
	let filename = visual.debug_bounds("selection-preview-0-1-1").unwrap();
	let description = visual.debug_bounds("selection-preview-0-2-2").unwrap();
	let first_column = visual.debug_bounds("cell-selection-preview-0-1-0").unwrap();
	let last_column = visual.debug_bounds("cell-selection-preview-0-2-2").unwrap();

	assert!(read.left() - first_column.left() <= super::TABLE_EDGE_INSET);
	assert_eq!(compare.size.height, read.size.height);
	assert_eq!(filename.size.height, read.size.height);
	assert!(description.size.height > read.size.height);
	assert_eq!(last_column.right(), table_right);

	preview.update(visual, |preview, cx| {
		preview.text = concat!(
			"| First | Second | Third | Fourth |\n",
			"|---|---|---|---|\n",
			"| `release_notes.md` | `release_notes.md` | `release_notes.md` | `release_notes.md` |",
		)
		.into();

		cx.notify();
	});

	draw(visual);

	let first_column = visual.debug_bounds("cell-selection-preview-0-1-0").unwrap();
	let last_column = visual.debug_bounds("cell-selection-preview-0-1-3").unwrap();

	assert!(last_column.right() > table_right);

	visual.update(crate::ui_frame::draw_frame);

	let scrollbar = visual.debug_bounds("table-scrollbar-selection-preview-0").unwrap();

	visual.simulate_event(ScrollEvent {
		position: first_column.center(),
		delta: ScrollDelta::Pixels(gpui::point(gpui::px(-80.), gpui::px(0.))),
		modifiers: Default::default(),
		touch_phase: TouchPhase::Moved,
		source: ScrollSource::Pointer,
	});

	draw(visual);

	let first_scrolled = visual.debug_bounds("cell-selection-preview-0-1-0").unwrap();
	let last_scrolled = visual.debug_bounds("cell-selection-preview-0-1-3").unwrap();

	assert!(first_scrolled.left() < first_column.left());
	assert_eq!(
		first_scrolled.left() - first_column.left(),
		last_scrolled.left() - last_column.left()
	);

	visual.simulate_click(
		gpui::point(scrollbar.left() + gpui::px(1.), scrollbar.center().y),
		Default::default(),
	);

	draw(visual);

	let first_reset = visual.debug_bounds("cell-selection-preview-0-1-0").unwrap();

	assert!((first_reset.left() - first_column.left()).abs() <= gpui::px(2.));
}

#[gpui::test]
fn shared_selection_survives_appends_and_stops_at_mouse_up(cx: &mut TestAppContext) {
	cx.update(crate::composer_input::bind_keys);

	let (preview, visual) =
		cx.add_window_view(|_, _| Preview { text: "First.\n\nSecond.".into(), process: false });

	draw(visual);

	assert_eq!(
		copy_drag(visual, "selection-preview-0", "selection-preview-1", false),
		"First.\n\nSecond."
	);

	preview.update(visual, |s, cx| {
		s.text.push_str("\n\nThird.");
		cx.notify();
	});

	draw(visual);

	let third = visual.debug_bounds("selection-preview-2").unwrap();

	visual.simulate_mouse_move(third.center(), MouseButton::Left, Default::default());
	visual.simulate_keystrokes("cmd-c");
	visual.update(|_, cx| {
		assert_eq!(
			cx.read_from_clipboard().and_then(|item| item.text()).as_deref(),
			Some("First.\n\nSecond.")
		)
	});
	visual.simulate_keystrokes("cmd-a cmd-c");
	visual.update(|_, cx| {
		assert_eq!(
			cx.read_from_clipboard().and_then(|item| item.text()).as_deref(),
			Some("First.\n\nSecond.\n\nThird.")
		)
	});

	preview.update(visual, |s, cx| {
		s.text = "新段落。\n\n茶。".into();

		cx.notify();
	});

	draw(visual);

	visual.simulate_keystrokes("cmd-c");
	visual.update(|_, cx| {
		assert_eq!(
			cx.read_from_clipboard().and_then(|item| item.text()).as_deref(),
			Some("新段落。\n\n茶。")
		)
	});
}

#[gpui::test]
fn links_still_open_on_click_but_never_during_cross_paragraph_selection(cx: &mut TestAppContext) {
	cx.update(crate::composer_input::bind_keys);

	let (_, visual) = cx.add_window_view(|_, _| Preview {
		text: "[Read more](https://example.com/books).\n\nContinue reading.".into(),
		process: false,
	});

	draw(visual);

	assert_eq!(
		copy_drag(visual, "selection-preview-0", "selection-preview-1", false),
		"[Read more](https://example.com/books).\n\nContinue reading."
	);
	assert!(visual.opened_url().is_none());

	let first = visual.debug_bounds("selection-preview-0").unwrap();

	visual.simulate_click(
		gpui::point(first.left() + gpui::px(2.), first.top() + gpui::px(8.)),
		Default::default(),
	);

	assert_eq!(visual.opened_url().as_deref(), Some("https://example.com/books"));
}

#[gpui::test]
fn bare_urls_open_from_their_visible_text_without_changing_copy(cx: &mut TestAppContext) {
	cx.update(crate::composer_input::bind_keys);

	let (_, visual) = cx.add_window_view(|_, _| Preview {
		text: "https://example.com/文档_(one).".into(),
		process: false,
	});

	draw(visual);

	let line = visual.debug_bounds("selection-preview-0").unwrap();

	visual.simulate_click(
		gpui::point(line.left() + gpui::px(2.), line.top() + gpui::px(8.)),
		Default::default(),
	);

	assert_eq!(visual.opened_url().as_deref(), Some("https://example.com/文档_(one)"));
}

#[gpui::test]
fn clicking_blank_space_clears_the_whole_selection(cx: &mut TestAppContext) {
	cx.update(crate::composer_input::bind_keys);

	let (_, visual) =
		cx.add_window_view(|_, _| Preview { text: "First.\n\nSecond.".into(), process: false });

	draw(visual);

	assert_eq!(
		copy_drag(visual, "selection-preview-0", "selection-preview-1", false),
		"First.\n\nSecond."
	);

	visual.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("sentinel".into())));
	visual.simulate_click(gpui::point(gpui::px(600.), gpui::px(500.)), Default::default());
	visual.simulate_keystrokes("cmd-c");
	visual.update(|_, cx| {
		assert_eq!(
			cx.read_from_clipboard().and_then(|item| item.text()).as_deref(),
			Some("sentinel")
		)
	});
}

#[gpui::test]
fn a_diagram_shares_selection_with_the_surrounding_paragraphs(cx: &mut TestAppContext) {
	cx.update(crate::composer_input::bind_keys);

	let (_, visual) = cx.add_window_view(|_, _| Preview {
		text: "Before.\n\n```mermaid\nflowchart LR; A --> B\n```\n\nAfter.".into(),
		process: false,
	});

	draw(visual);

	visual.run_until_parked();

	draw(visual);

	assert!(visual.debug_bounds("mermaid-image-selection-preview-1").is_some());

	let selected = copy_drag(visual, "selection-preview-0", "selection-preview-2", false);

	assert!(selected.starts_with("Before.\n\n"));
	assert!(selected.contains('A') && selected.contains('B'));
	assert!(selected.ends_with("\n\nAfter."));
	assert_eq!(selected, "Before.\n\n```mermaid\nflowchart LR; A --> B\n```\n\nAfter.");
}

#[gpui::test]
fn selected_words_copy_their_original_markdown_and_right_click_keeps_selection(
	cx: &mut TestAppContext,
) {
	cx.update(crate::composer_input::bind_keys);

	for (source, expected) in [
		("**Bold**\n\nAfter.", "**Bold**"),
		("[Read](https://example.com/books)\n\nAfter.", "[Read](https://example.com/books)"),
		("`code`\n\nAfter.", "`code`"),
		("&amp;\n\nAfter.", "&amp;"),
		("**Bold**\r\n\r\nAfter.\r\n", "**Bold**"),
	] {
		let (_, visual) =
			cx.add_window_view(|_, _| Preview { text: source.into(), process: false });

		draw(visual);

		let bounds = visual.debug_bounds("selection-preview-0").unwrap();
		let at = gpui::point(bounds.left() + gpui::px(2.), bounds.top() + gpui::px(8.));

		visual.simulate_mouse_down(at, MouseButton::Right, Default::default());
		visual.simulate_mouse_up(at, MouseButton::Right, Default::default());
		// The native Edit menu dispatches this action directly to the focused view.
		visual.dispatch_action(Copy);
		visual.update(|_, cx| {
			assert_eq!(
				cx.read_from_clipboard().and_then(|item| item.text()).as_deref(),
				Some(expected)
			)
		});

		let all = copy_drag(visual, "selection-preview-0", "selection-preview-1", false);

		assert_eq!(all, source);

		visual.simulate_mouse_down(at, MouseButton::Right, Default::default());
		visual.simulate_mouse_up(at, MouseButton::Right, Default::default());
		visual.simulate_keystrokes("cmd-c");
		visual.update(|_, cx| {
			assert_eq!(
				cx.read_from_clipboard().and_then(|item| item.text()).as_deref(),
				Some(source)
			)
		});
	}
}
