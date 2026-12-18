//! Wide code must not resize the message, wrap lines, or move its copy control.
use gpui::{
	Context, IntoElement, MouseButton, ParentElement as _, Render, ScrollDelta, ScrollEvent,
	Styled as _, TestAppContext, Window,
};
use ui_theme::appearance::Theme;

use crate::{
	shell::agent_surface::markdown::{
		self, Kind, NodeContent,
		code::{highlight, highlight::Palette},
	},
	ui_frame,
	ui_theme::{
		self, ColorScheme, ColorTheme,
		material::{Material, Surface},
		typography::{self, Role},
	},
};

struct Preview {
	source: String,
}
impl Render for Preview {
	fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
		gpui::div().w_full().min_w_0().child(markdown::render(&self.source, "code-preview"))
	}
}

#[test]
fn code_fences_keep_language_separate_from_metadata_and_source() {
	for (source, expected) in [
		("```rust title=example\nlet x = 1;\n```", Some("rust")),
		("~~~python,example\nprint('book')\n~~~", Some("python")),
		("```\nplain\n```", None),
		("```OUTPUT\nready\n```", Some("OUTPUT")),
		("    indented\n", None),
		("```mermaid\ngraph LR; A -->", Some("mermaid")),
	] {
		let nodes = markdown::parse(source);
		let NodeContent::Block(Kind::Code { language, .. }, _) = &nodes[0].content else {
			panic!("code block: {source:?}");
		};

		assert_eq!(language.as_deref(), expected);
	}

	assert_eq!(super::language_label(Some("OUTPUT")), "Output");
}

#[test]
fn syntax_highlighting_waits_for_the_closing_fence_and_preserves_unicode_offsets() {
	let source = "let title = \"茶\";\r\nprintln!(\"{title}\");\r\n";

	for (ending, expected) in [("", false), ("```", true)] {
		let nodes = markdown::parse(&format!("```rust\r\n{source}{ending}"));
		let NodeContent::Block(Kind::Code { closed, .. }, _) = &nodes[0].content else {
			panic!("Rust code block")
		};

		assert_eq!(*closed, expected);
	}
	for light in [false, true] {
		let (foreground, background) =
			if light { (0x252c39, 0xeaecef) } else { (0xdee2ea, 0x1d232d) };
		let palette =
			Palette { light, foreground: gpui::rgb(foreground), background: gpui::rgb(background) };
		let styles = highlight::styles("rust", source, palette);

		assert!(!styles.is_empty());
		assert!(styles.iter().all(|(range, _)| source.get(range.clone()).is_some()));
		assert!(styles.windows(2).all(|pair| pair[0].0.end <= pair[1].0.start));
		assert!(highlight::styles("unknown-language", source, palette).is_empty());
	}
}

#[test]
fn code_block_background_follows_the_window_material() {
	for mode in [Theme::Light, Theme::Dark] {
		let colors = ColorScheme::new(mode, ColorTheme::Decodex);

		assert_eq!(super::background(colors, Material::Thin).unwrap().a, 1.);
		assert!(super::background(colors, Material::ClassicGlass).is_none());
		assert!(super::background(colors, Material::LiquidGlass).is_none());
	}
}

#[gpui::test]
fn markdown_multiline_code_aligns_with_its_label_and_uses_the_code_font_size(
	cx: &mut TestAppContext,
) {
	cx.update(|cx| Surface::Window.select(Material::ClassicGlass, cx));

	let (_, visual) = cx.add_window_view(|_, _| Preview {
		source: "Before.\n\n```rust\nlet value = 42;\nassert_eq!(value, 42);\n```".into(),
	});

	visual.update(crate::ui_frame::draw_current_frame);

	let frame = visual.debug_bounds("code-block-code-preview-1").unwrap();
	let header = visual.debug_bounds("code-header-code-preview-1").unwrap();
	let language = visual.debug_bounds("code-language-code-preview-1").unwrap();
	let text = visual.debug_bounds("code-preview-1").unwrap();
	let copy = visual.debug_bounds("copy-code-code-preview-1").unwrap();

	assert_eq!(header.left() - frame.left(), super::CODE_INSET);
	assert_eq!(frame.right() - header.right(), super::CODE_INSET);
	assert_eq!(text.left(), language.left());
	assert_eq!(text.size.height, gpui::px(ui_theme::BODY_LINE_HEIGHT) * 2.);
	assert_eq!(copy.right(), header.right());
	assert!(visual.debug_bounds("wrap-code-code-preview-1").is_none());

	visual.update(|window, cx| {
		assert!(frame.size.width <= window.viewport_size().width);

		let bounds = frame.scale(window.scale_factor());
		let quads = window.painted_quads();

		assert!(!quads.iter().any(|q| q.bounds == bounds));

		typography::set_size(Role::Code, Some(22.), cx);
		ui_frame::draw_frame(window, cx);
	});

	assert!(visual.debug_bounds("code-preview-1").unwrap().size.height > text.size.height);

	visual.update(|_, cx| typography::reset(cx));
}

#[gpui::test]
fn code_and_output_keep_copy_in_a_fixed_right_column(cx: &mut TestAppContext) {
	const CODE: [&str; 5] = [
		"status\n",
		"Separate\n",
		"Note\n",
		"print('Ready')\nprint('Exit')\n",
		"A preview output line that can wrap\n",
	];

	let source = ["sh", "text", "", "python", "output"]
		.into_iter()
		.zip(CODE)
		.map(|(language, code)| format!("```{language}\n{code}```"))
		.collect::<Vec<_>>()
		.join("\n\n");
	let (_, visual) = cx.add_window_view(|_, _| Preview { source });

	for (width, output_overflows) in [(460., false), (220., true), (460., false)] {
		visual.simulate_resize(gpui::size(gpui::px(width), gpui::px(650.)));
		visual.update(crate::ui_frame::draw_current_frame);
		visual.update(crate::ui_frame::draw_frame);

		let first_copy = visual.debug_bounds("copy-code-code-preview-0").unwrap();
		let selectors = [
			[
				"code-preview-0",
				"code-block-code-preview-0",
				"copy-code-code-preview-0",
				"code-language-code-preview-0",
				"wrap-code-code-preview-0",
				"code-scrollbar-code-preview-0",
			],
			[
				"code-preview-1",
				"code-block-code-preview-1",
				"copy-code-code-preview-1",
				"code-language-code-preview-1",
				"wrap-code-code-preview-1",
				"code-scrollbar-code-preview-1",
			],
			[
				"code-preview-2",
				"code-block-code-preview-2",
				"copy-code-code-preview-2",
				"code-language-code-preview-2",
				"wrap-code-code-preview-2",
				"code-scrollbar-code-preview-2",
			],
			[
				"code-preview-3",
				"code-block-code-preview-3",
				"copy-code-code-preview-3",
				"code-language-code-preview-3",
				"wrap-code-code-preview-3",
				"code-scrollbar-code-preview-3",
			],
			[
				"code-preview-4",
				"code-block-code-preview-4",
				"copy-code-code-preview-4",
				"code-language-code-preview-4",
				"wrap-code-code-preview-4",
				"code-scrollbar-code-preview-4",
			],
		];

		for (i, (code, [text_id, frame_id, copy_id, label_id, wrap_id, scrollbar_id])) in
			CODE.into_iter().zip(selectors).enumerate()
		{
			let frame = visual.debug_bounds(frame_id).unwrap();
			let text = visual.debug_bounds(text_id).unwrap();
			let copy = visual.debug_bounds(copy_id).unwrap();
			let label = visual.debug_bounds(label_id).expect("code or output caption");
			let wrap = visual.debug_bounds(wrap_id);

			assert_eq!(copy.right(), first_copy.right());
			assert_eq!(frame.right() - copy.right(), super::CODE_INSET);
			assert_eq!(label.left() - frame.left(), super::CODE_INSET);
			assert!((copy.center().y - label.center().y).abs() <= gpui::px(1.));

			if i != 3 {
				assert!(text.left() >= label.right());
			}

			let overflows = i == 4 && output_overflows;

			assert_eq!(wrap.is_some(), overflows);
			assert_eq!(visual.debug_bounds(scrollbar_id).is_some(), overflows);

			if let Some(wrap) = wrap {
				assert_eq!(copy.left() - wrap.right(), gpui::px(ui_theme::CONTROL_GAP));
			}

			visual.simulate_click(copy.center(), Default::default());
			visual.update(|_, cx| {
				assert_eq!(
					cx.read_from_clipboard().and_then(|item| item.text()).as_deref(),
					Some(code)
				);
			});
		}
	}
}

#[gpui::test]
fn wide_code_scrolls_without_wrapping_and_keeps_copy_reachable(cx: &mut TestAppContext) {
	let code =
		format!("  const books = [{}];  \r\n\tconsole.log(books);\r\n", "\"茶\", ".repeat(32));
	let (_, visual) = cx.add_window_view(|_, _| Preview {
		source: format!("Before.\n\n```javascript\r\n{code}```\n\nAfter."),
	});
	let mut previous_size = None;

	for width in [800., 220., 600.] {
		visual.simulate_resize(gpui::size(gpui::px(width), gpui::px(500.)));
		visual.update(crate::ui_frame::draw_current_frame);

		let viewport = visual.debug_bounds("code-viewport-code-preview-1").expect("code viewport");

		assert!(viewport.right() <= gpui::px(width));

		let text = visual.debug_bounds("code-preview-1").expect("code text");

		if let Some(size) = previous_size {
			assert_eq!(text.size, size, "code must not wrap when the message resizes");
		}

		previous_size = Some(text.size);

		let button = visual.debug_bounds("copy-code-code-preview-1").expect("code copy");

		assert!(button.right() <= viewport.right());

		visual.simulate_event(ScrollEvent {
			position: viewport.center(),
			delta: ScrollDelta::Pixels(gpui::point(gpui::px(-60.), gpui::px(0.))),
			..Default::default()
		});
		visual.update(crate::ui_frame::draw_current_frame);

		let moved = visual.debug_bounds("code-preview-1").expect("scrolled code");

		assert!(moved.origin.x < text.origin.x, "long code must scroll horizontally");
		assert_eq!(visual.debug_bounds("copy-code-code-preview-1"), Some(button));

		visual.simulate_click(button.center(), Default::default());
		visual.update(|_, cx| {
			assert_eq!(cx.read_from_clipboard().and_then(|item| item.text()), Some(code.clone()));
		});
	}

	visual.simulate_resize(gpui::size(gpui::px(220.), gpui::px(500.)));
	visual.update(crate::ui_frame::draw_current_frame);
	visual.update(crate::ui_frame::draw_frame);

	let nowrap = visual.debug_bounds("code-viewport-code-preview-1").unwrap();
	let scrollbar = visual.debug_bounds("code-scrollbar-code-preview-1").unwrap();
	let start = gpui::point(scrollbar.left() + gpui::px(1.), scrollbar.center().y);

	visual.simulate_click(start, Default::default());
	visual.update(crate::ui_frame::draw_current_frame);

	let unscrolled = visual.debug_bounds("code-preview-1").unwrap();
	let middle = scrollbar.center();

	visual.simulate_click(middle, Default::default());
	visual.update(crate::ui_frame::draw_current_frame);

	let sought = visual.debug_bounds("code-preview-1").unwrap();

	assert!(sought.left() < unscrolled.left());

	visual.simulate_mouse_down(middle, MouseButton::Left, Default::default());
	visual.update(crate::ui_frame::draw_current_frame);

	let grabbed = visual.debug_bounds("code-preview-1").unwrap();

	assert!((grabbed.left() - sought.left()).abs() <= gpui::px(1.));

	let dragged = gpui::point(middle.x + gpui::px(40.), middle.y - gpui::px(10.));

	visual.simulate_mouse_move(dragged, MouseButton::Left, Default::default());
	visual.simulate_mouse_up(dragged, MouseButton::Left, Default::default());
	visual.update(crate::ui_frame::draw_current_frame);

	assert!(visual.debug_bounds("code-preview-1").unwrap().left() < grabbed.left());

	let wrap = visual.debug_bounds("wrap-code-code-preview-1").unwrap();
	let copy_before_wrap = visual.debug_bounds("copy-code-code-preview-1").unwrap();

	visual.simulate_click(wrap.center(), Default::default());
	visual.update(crate::ui_frame::draw_current_frame);

	let wrapped = visual.debug_bounds("code-viewport-code-preview-1").unwrap();

	assert!(wrapped.size.height > nowrap.size.height);
	assert!(visual.debug_bounds("code-preview-1").unwrap().right() <= wrapped.right());
	assert!(visual.debug_bounds("code-scrollbar-code-preview-1").is_none());
	assert!(visual.debug_bounds("wrap-code-code-preview-1").is_some());

	let button = visual.debug_bounds("copy-code-code-preview-1").unwrap();

	assert_eq!(copy_before_wrap.right(), button.right());

	visual.simulate_click(button.center(), Default::default());
	visual.update(|_, cx| {
		assert_eq!(cx.read_from_clipboard().and_then(|item| item.text()), Some(code));
	});
}
