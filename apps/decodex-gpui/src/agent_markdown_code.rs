//! Selectable code with a fixed toolbar and optional line wrapping.
#[path = "agent_markdown_code_highlight.rs"] mod highlight;

use gpui::{
	AnyElement, App, Entity, FontWeight, IntoElement, KeyDownEvent, Pixels, RenderOnce,
	ScrollHandle, SharedString, Window, prelude::FluentBuilder as _, px,
};

use crate::{
	shell::agent_surface::{
		InteractiveElement as _,
		markdown::{
			self, Inline, Node, ParentElement as _, StatefulInteractiveElement as _, Styled as _,
			markdown_scroll::{OVERFLOW_THRESHOLD, horizontal_scrollbar},
			selectable_text::Document,
			ui_theme::{BODY_LINE_HEIGHT, CANVAS, TEXT, TEXT_MUTED},
		},
	},
	ui_theme::{
		self, CAPTION_SIZE, CODE_BLOCK_SIZE, CONTROL_LABEL_SIZE, ColorScheme,
		appearance::Theme,
		material::{Material, Surface},
		typography,
	},
};

const CODE_GAP: Pixels = px(ui_theme::ACTION_GROUP_GAP);
const CODE_INSET: Pixels = px(12.);
const INLINE_LABEL_MAX_WIDTH: Pixels = px(96.);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Context {
	Independent,
	ExampleSource,
	ExampleOutput,
	LabeledOutput,
}

pub(super) fn render(
	children: &[Node],
	language: Option<&str>,
	closed: bool,
	key: &str,
	selection: &mut Document,
	context: Context,
) -> AnyElement {
	let mut text = Inline::default();
	markdown::append_prose(children, gpui::HighlightStyle::default(), None, false, &mut text);
	let source = text.text.clone();
	// The closing line break belongs to the copied code, but does not need a visual row.
	let end = source
		.strip_suffix("\r\n")
		.or_else(|| source.strip_suffix('\n'))
		.map_or(source.len(), str::len);
	text.text.truncate(end);
	text.highlights.retain_mut(|(range, _)| {
		range.end = range.end.min(end);
		range.start < range.end
	});
	text.sources.retain_mut(|(range, _)| {
		range.end = range.end.min(end);
		range.start < range.end
	});
	let output = matches!(context, Context::ExampleOutput | Context::LabeledOutput)
		|| language.is_some_and(|language| language.eq_ignore_ascii_case("output"));
	let palette = highlight::Palette {
		light: Theme::current() == Theme::Light,
		foreground: ui_theme::rgb(TEXT),
		background: background(ColorScheme::current(), Surface::Window.material())
			.unwrap_or_else(|| ui_theme::rgb(CANVAS)),
	};
	if closed
		&& !output
		&& let Some(language) = language
	{
		text.highlights = highlight::styles(language, &text.text, palette);
	}
	let compact = !text.text.contains('\n');
	let label = match context {
		Context::LabeledOutput => None,
		_ if output => Some("Output".into()),
		_ => Some(language_label(language)),
	};
	let body = markdown::selectable(text, key, selection);
	CodeBlock { key: key.into(), label, source, body, compact, output }.into_any_element()
}

pub(super) fn background(colors: ColorScheme, material: Material) -> Option<gpui::Rgba> {
	(!material.is_glass()).then(|| {
		colors
			.window_background(material)
			.blend(colors.workspace(material).conversation)
			.blend(colors.rgb(TEXT).opacity(0.045))
	})
}

fn language_label(language: Option<&str>) -> String {
	let Some(language) = language else { return "Plain text".into() };
	match language.to_ascii_lowercase().as_str() {
		"rs" | "rust" => "Rust".into(),
		"py" | "python" => "Python".into(),
		"js" | "javascript" => "JavaScript".into(),
		"ts" | "typescript" => "TypeScript".into(),
		"sh" | "shell" => "Shell".into(),
		"bash" => "Bash".into(),
		"json" => "JSON".into(),
		"yaml" | "yml" => "YAML".into(),
		"sql" => "SQL".into(),
		"output" => "Output".into(),
		"text" | "txt" | "plaintext" => "Plain text".into(),
		_ => language.into(),
	}
}

#[derive(IntoElement)]
struct CodeBlock {
	key: String,
	label: Option<String>,
	source: String,
	body: AnyElement,
	compact: bool,
	output: bool,
}

#[derive(Default)]
struct CodeLayout {
	scroll: ScrollHandle,
	overflows: bool,
	wrapped: bool,
}

impl RenderOnce for CodeBlock {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let Self { key, label, source, body, compact, output } = self;
		let viewport_id = SharedString::from(format!("code-viewport-{key}"));
		let block_id = SharedString::from(format!("code-block-{key}"));
		let layout = window.use_keyed_state(viewport_id.clone(), cx, |_, _| CodeLayout::default());
		let CodeLayout { scroll, overflows, wrapped } = layout.read(cx);
		let (scroll, overflows, wrapped) = (scroll.clone(), *overflows, *wrapped);
		let owner = window.current_view();
		let show_wrap = wrapped || overflows;
		let wrap_width = typography::control_height(52.);
		let wrap_space = wrap_width + px(ui_theme::CONTROL_GAP);
		let actions = ui_theme::inline_action_group()
			.gap(gpui::px(ui_theme::CONTROL_GAP))
			.text_size(typography::text_size(CONTROL_LABEL_SIZE))
			.children(show_wrap.then(|| wrap_button(&key, wrapped, wrap_width, layout.clone())))
			.child(markdown::copy_button(
				&format!("copy-code-{key}"),
				if output { "Copy output" } else { "Copy code" },
				source,
			));
		let aria_label = format!("{} code block", label.as_deref().unwrap_or("Output"));
		let label = label.map(|label| code_block_label(&key, label, compact, output));
		let show_scrollbar = overflows && !wrapped;
		let text = gpui::div()
			.relative()
			.min_w_0()
			.when(compact, |area| area.flex_1())
			.child(
				gpui::div()
					.id(viewport_id.clone())
					.debug_selector(move || viewport_id.to_string())
					.w_full()
					.min_w_0()
					.when(!compact, |area| area.pt(px(4.)))
					.when(show_scrollbar, |area| area.pb(px(8.)))
					.flex()
					.flex_col()
					.items_start()
					.when(!wrapped, |area| {
						area.overflow_x_scroll()
							.restrict_scroll_to_axis()
							.track_scroll(&scroll)
							.whitespace_nowrap()
					})
					.when(wrapped, |area| area.whitespace_normal())
					.font_family(typography::code_family())
					.text_size(typography::code_size(CODE_BLOCK_SIZE))
					.line_height(typography::code_size(BODY_LINE_HEIGHT))
					.text_color(ui_theme::rgb(TEXT))
					.child(body),
			)
			.children(show_scrollbar.then(|| {
				horizontal_scrollbar(
					format!("code-scrollbar-{key}"),
					scroll.clone(),
					px(0.),
					"Scroll code horizontally",
					owner,
				)
			}));
		let content = if compact {
			gpui::div()
				.flex()
				.items_center()
				.gap(if output { px(10.) } else { CODE_GAP })
				.children(label.map(|label| label.max_w(INLINE_LABEL_MAX_WIDTH)))
				.child(text)
				.child(actions)
		} else {
			gpui::div()
				.flex()
				.flex_col()
				.child(
					gpui::div()
						.debug_selector({
							let header = format!("code-header-{key}");
							move || header.clone()
						})
						.min_h(typography::control_height(ui_theme::CHROME_CONTROL_SIZE))
						.flex()
						.items_center()
						.gap(CODE_GAP)
						.child(gpui::div().flex_1().min_w_0().children(label))
						.child(actions),
				)
				.child(text)
		};
		gpui::div()
			.debug_selector({
				let block_id = block_id.clone();
				move || block_id.to_string()
			})
			.w_full()
			.min_w_0()
			.px(CODE_INSET)
			.when(compact, |row| row.py(px(4.)))
			.when(!compact, |block| block.pt(px(6.)).pb(px(10.)))
			.overflow_hidden()
			.child(content)
			.on_children_prepainted(move |_, w, cx| {
				if wrapped {
					return;
				}

				// An inline Wrap button takes space from the viewport. Measure whether
				// it is needed using the space that would remain with Copy alone.
				let reserved = if compact && show_wrap { wrap_space } else { px(0.) };
				let overflow = scroll.max_offset().x > reserved + OVERFLOW_THRESHOLD;
				if overflow != overflows {
					layout.update(cx, |s, _| s.overflows = overflow);
					w.request_animation_frame();
				}
			})
			.id(block_id)
			.role(gpui::Role::Code)
			.aria_label(aria_label)
	}
}

fn code_block_label(key: &str, label: String, compact: bool, output: bool) -> gpui::Div {
	let label = if compact && label == "Plain text" { "Text".into() } else { label };
	gpui::div()
		.debug_selector({
			let key = key.to_owned();
			move || format!("code-language-{key}")
		})
		.min_w_0()
		.truncate()
		.font_family(typography::text_family())
		.text_size(typography::text_size(CAPTION_SIZE))
		.text_color(ui_theme::rgb(TEXT_MUTED))
		.font_weight(if output { FontWeight::MEDIUM } else { FontWeight::SEMIBOLD })
		.child(label)
}

fn wrap_button(
	key: &str,
	wrapped: bool,
	width: Pixels,
	layout: Entity<CodeLayout>,
) -> impl IntoElement {
	let label = if wrapped { "Unwrap code lines" } else { "Wrap code lines" };
	let clicked = layout.clone();
	ui_theme::inline_icon_button(format!("wrap-code-{key}"), label)
		.w(width)
		.rounded(px(5.))
		.aria_selected(wrapped)
		.when(wrapped, |button| {
			button.bg(ui_theme::rgb(TEXT_MUTED).opacity(0.10)).text_color(ui_theme::rgb(TEXT))
		})
		.on_click(move |_, _, cx| toggle_wrap(&clicked, cx))
		.on_key_down(move |event: &KeyDownEvent, _, cx| {
			if ["enter", "space"].contains(&event.keystroke.key.as_str()) {
				toggle_wrap(&layout, cx);
				cx.stop_propagation();
			}
		})
		.child(if wrapped { "Unwrap" } else { "Wrap" })
}

fn toggle_wrap(layout: &Entity<CodeLayout>, cx: &mut App) {
	layout.update(cx, |layout, cx| {
		layout.wrapped = !layout.wrapped;
		cx.notify();
	});
}

#[cfg(test)]
#[path = "agent_markdown_code_tests.rs"]
mod tests;
