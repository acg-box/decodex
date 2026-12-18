//! Read-only rich text with native hit testing and clipboard selection.
#[path = "agent_text_links.rs"] mod links;
#[path = "agent_text_selection.rs"] mod selection;

pub(super) use self::{
	links::web_links,
	selection::{AskSelection, Document},
};

use std::{cell::OnceCell, ops::Range, panic::Location, rc::Rc};

use gpui::{
	App, Bounds, CursorStyle, DispatchPhase, Element, ElementId, GlobalElementId, HighlightStyle,
	Hitbox, HitboxBehavior, InspectorElementId, IntoElement, LayoutId, MouseButton, MouseMoveEvent,
	Pixels, Point, RenderOnce, StyledText, TextAlign, TextLayout, WrapBoundary,
};
use unicode_segmentation::UnicodeSegmentation as _;

#[cfg(test)] use crate::shell::agent_surface::{Context, FontWeight};
use crate::{
	shell::agent_surface::{
		ClipboardItem, FocusHandle, InteractiveElement, ParentElement, SharedString,
		StatefulInteractiveElement, Styled, Window, local_files,
	},
	ui_motion,
	ui_theme::{self, BLUE, TEXT_MUTED, typography},
};
use selection::Scope;

const INLINE_CODE_PADDING_X: Pixels = gpui::px(2.5);
const INLINE_CODE_INSET_Y: Pixels = gpui::px(2.5);

#[derive(IntoElement)]
pub(super) struct SelectableText {
	pub key: String,
	pub text: String,
	pub highlights: Vec<(Range<usize>, HighlightStyle)>,
	pub links: Vec<(Range<usize>, String)>,
}
impl SelectableText {
	pub(super) fn plain(key: String, text: String) -> Self {
		let links = links::prose_links(&text);
		let highlights = links
			.iter()
			.map(|(range, _)| {
				(
					range.clone(),
					HighlightStyle {
						color: Some(ui_theme::rgb(BLUE).into()),
						..Default::default()
					},
				)
			})
			.collect();

		Self { key, text, highlights, links }
	}
}

impl RenderOnce for SelectableText {
	fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
		let key = self.key.clone();
		let mut document = Document::default();
		let child = document.push(self);

		document.finish(&key, gpui::div().child(child))
	}
}

#[derive(IntoElement)]
struct TextBlock {
	text: SelectableText,
	code_spans: Vec<Range<usize>>,
	range: Range<usize>,
	scope: Rc<OnceCell<Scope>>,
}
impl RenderOnce for TextBlock {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let measuring = ui_motion::measuring_disclosure();
		let highlights = if measuring {
			self.text.highlights
		} else {
			let scope = self.scope.get().expect("selection scope");
			let selected = scope.state.read(cx).range(&scope.text);
			let local = selected.start.max(self.range.start).min(self.range.end) - self.range.start
				..selected.end.max(self.range.start).min(self.range.end) - self.range.start;

			selection_highlights(self.text.text.len(), self.text.highlights, local)
		};
		let batch =
			highlights.iter().all(|(_, s)| s.underline.is_none() && s.strikethrough.is_none())
				&& window.text_style().underline.is_none()
				&& window.text_style().strikethrough.is_none();
		let text = SharedString::from(self.text.text);
		let styled = styled_text(text.clone(), highlights, &self.code_spans);

		if measuring {
			return gpui::div().id(SharedString::from(self.text.key)).child(styled);
		}

		let scope = self.scope.get().expect("selection scope");
		let layout = styled.layout().clone();
		let down_state = scope.state.clone();
		let up_state = scope.state.clone();
		let right_scope = self.scope.clone();
		let right_layout = layout.clone();
		let right_text = text.clone();
		let down_layout = layout.clone();
		let start = self.range.start;
		let end = self.range.end;
		let selector = self.text.key.clone();
		let hover_links = Rc::new(self.text.links);
		let click_links = hover_links.clone();
		let menu_links = hover_links.clone();

		gpui::div()
			.id(SharedString::from(self.text.key))
			.debug_selector(move || selector.clone())
			.role(crate::shell::agent_surface::Role::Label)
			.aria_label(text.clone())
			.cursor_text()
			.on_mouse_down(MouseButton::Right, move |event, window, cx| {
				let scope = right_scope.get().expect("selection scope");
				let hit = right_layout.index_for_position(event.position);
				let file = hit
					.ok()
					.and_then(|ix| menu_links.iter().find(|(range, _)| range.contains(&ix)))
					.and_then(|(_, url)| decodex_protocol::local_markdown_path(url));
				let ix = hit.unwrap_or_else(|ix| ix).min(right_text.len());

				select_context_word(scope, &right_text, start, ix, window, cx);

				scope.context_menu(file, window, cx);
				cx.stop_propagation();
			})
			.on_mouse_down(MouseButton::Left, move |event, window, cx| {
				let ix = down_layout
					.index_for_position(event.position)
					.unwrap_or_else(|ix| ix)
					.min(text.len());

				down_state.update(cx, |s, cx| {
					s.focus.focus(window, cx);

					if !event.modifiers.shift {
						s.anchor = start + ix;
					}

					s.head = start + ix;
					s.dragging = true;

					if event.click_count >= 3 {
						s.anchor = start;
						s.head = end;
					} else if event.click_count == 2
						&& let Some((offset, word)) = text
							.split_word_bound_indices()
							.find(|(offset, word)| *offset <= ix && ix < offset + word.len())
					{
						s.anchor = start + offset;
						s.head = start + offset + word.len();
					}

					cx.notify();
				});

				cx.stop_propagation();
			})
			.on_mouse_up(MouseButton::Left, move |event, window, cx| {
				let s = up_state.read(cx);

				if s.dragging
					&& s.anchor == s.head
					&& let Ok(ix) = layout.index_for_position(event.position)
					&& s.anchor == start + ix
					&& let Some((_, url)) =
						click_links.iter().find(|(range, _)| range.contains(&ix))
				{
					local_files::open_link(url, window, cx);

					cx.stop_propagation();
				}
			})
			.child(TextLayer {
				styled,
				batch,
				code_spans: self.code_spans,
				range: self.range,
				scope: self.scope,
				hover_links,
			})
	}
}

/// A paragraph has one foreground order. Keep selection backgrounds underneath
/// it instead of inserting every glyph into the scene's overlap tree each frame.
/// Decorated text keeps GPUI's original interleaving of glyphs and decorations.
struct TextLayer {
	styled: StyledText,
	batch: bool,
	code_spans: Vec<Range<usize>>,
	range: Range<usize>,
	scope: Rc<OnceCell<Scope>>,
	hover_links: Rc<Vec<(Range<usize>, String)>>,
}
impl Element for TextLayer {
	type PrepaintState = Option<Hitbox>;
	type RequestLayoutState = ();

	fn id(&self) -> Option<ElementId> {
		None
	}

	fn source_location(&self) -> Option<&'static Location<'static>> {
		None
	}

	fn request_layout(
		&mut self,
		id: Option<&GlobalElementId>,
		inspector: Option<&InspectorElementId>,
		window: &mut Window,
		cx: &mut App,
	) -> (LayoutId, ()) {
		self.styled.request_layout(id, inspector, window, cx)
	}

	fn prepaint(
		&mut self,
		id: Option<&GlobalElementId>,
		inspector: Option<&InspectorElementId>,
		bounds: Bounds<Pixels>,
		state: &mut (),
		window: &mut Window,
		cx: &mut App,
	) -> Self::PrepaintState {
		self.styled.prepaint(id, inspector, bounds, state, window, cx);
		self.scope
			.get()
			.expect("selection scope")
			.layouts
			.borrow_mut()
			.push((self.range.clone(), self.styled.layout().clone()));

		(!self.hover_links.is_empty()).then(|| window.insert_hitbox(bounds, HitboxBehavior::Normal))
	}

	fn paint(
		&mut self,
		_: Option<&GlobalElementId>,
		_: Option<&InspectorElementId>,
		bounds: Bounds<Pixels>,
		_: &mut (),
		hitbox: &mut Self::PrepaintState,
		window: &mut Window,
		cx: &mut App,
	) {
		// Keep layout for selection and scrolling, but skip glyph work outside the viewport.
		if bounds.intersect(&window.content_mask().bounds).is_empty() {
			return;
		}

		if let Some(hitbox) = hitbox {
			let layout = self.styled.layout().clone();
			let links = self.hover_links.clone();
			let cursor = link_cursor(&layout, &links, window.mouse_position());

			window.set_cursor_style(cursor, hitbox);

			let hitbox = hitbox.clone();

			window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, _| {
				if phase == DispatchPhase::Bubble
					&& hitbox.is_hovered(window)
					&& link_cursor(&layout, &links, event.position) != cursor
				{
					window.refresh();
				}
			});
		}

		if !self.code_spans.is_empty() {
			let color = ui_theme::rgb(TEXT_MUTED).opacity(0.13);

			for bounds in code_backgrounds(
				self.styled.layout(),
				&self.code_spans,
				window.text_style().text_align,
			) {
				window.paint_quad(gpui::fill(bounds, color).corner_radii(gpui::px(3.)));
			}
		}
		if self.batch {
			self.styled.layout().paint_background(window, cx).expect("text background");
			window.paint_layer(|window| {
				self.styled.layout().paint_foreground(window, cx).expect("text foreground");
			});
		} else {
			self.styled.paint(None, None, bounds, &mut (), &mut (), window, cx);
		}
	}
}

fn select_context_word(
	scope: &Scope,
	text: &str,
	start: usize,
	ix: usize,
	window: &mut Window,
	cx: &mut App,
) {
	if !scope.state.read(cx).range(&scope.text).contains(&(start + ix)) {
		scope.state.update(cx, |s, cx| {
			s.focus.focus(window, cx);

			if let Some((offset, word)) = text
				.split_word_bound_indices()
				.find(|(offset, word)| *offset <= ix && ix < offset + word.len())
			{
				s.anchor = start + offset;
				s.head = s.anchor + word.len();
			}

			cx.notify();
		});
	}
}

fn styled_text(
	text: SharedString,
	highlights: Vec<(Range<usize>, HighlightStyle)>,
	code_spans: &[Range<usize>],
) -> StyledText {
	let mut styled = StyledText::new(text).with_highlights(highlights);

	if !code_spans.is_empty() {
		let font = typography::font(typography::Role::Code);

		styled = styled.with_font_family_overrides(
			code_spans.iter().cloned().map(|range| (range, font.family.clone())),
		);
	}

	styled
}

fn code_backgrounds(
	layout: &TextLayout,
	code_spans: &[Range<usize>],
	align: TextAlign,
) -> Vec<Bounds<Pixels>> {
	let bounds = layout.bounds();
	let height = layout.line_height();
	let mut y = bounds.top();
	let mut offset = 0;
	let mut rectangles = Vec::new();

	for line in layout.line_layouts() {
		let unwrapped = &line.unwrapped_layout;
		let mut row_left = gpui::px(0.);
		let mut breaks = line.wrap_boundaries().iter().peekable();
		let boundary_x = |boundary: Option<&&WrapBoundary>| {
			boundary.map_or(unwrapped.width, |at| {
				unwrapped.runs[at.run_ix].glyphs[at.glyph_ix].position.x
			})
		};
		let mut row_right = boundary_x(breaks.peek());
		let mut fragment = None::<(usize, Pixels)>;
		let mut add = |start, end, row_left, row_right, y| {
			if end <= start {
				return;
			}

			let remaining = bounds.size.width - (row_right - row_left);
			let alignment = match align {
				TextAlign::Left => gpui::px(0.),
				TextAlign::Center => remaining / 2.,
				TextAlign::Right => remaining,
			};

			rectangles.push(Bounds::new(
				gpui::point(
					bounds.left() + alignment + start - row_left - INLINE_CODE_PADDING_X,
					y + INLINE_CODE_INSET_Y,
				),
				gpui::size(
					end - start + 2. * INLINE_CODE_PADDING_X,
					height - 2. * INLINE_CODE_INSET_Y,
				),
			));
		};

		// Follow glyphs in paint order. Close the fragment before moving to a
		// wrapped row, including when the same code span continues on that row.
		for (run_ix, run) in unwrapped.runs.iter().enumerate() {
			for (glyph_ix, glyph) in run.glyphs.iter().enumerate() {
				let x = glyph.position.x;
				let wrapped =
					breaks.next_if(|at| at.run_ix == run_ix && at.glyph_ix == glyph_ix).is_some();
				let byte = offset + glyph.index;
				let span = code_spans.partition_point(|range| range.end <= byte);
				let code = code_spans.get(span).filter(|range| range.contains(&byte)).map(|_| span);

				if let Some((active, start)) = fragment
					&& (wrapped || code != Some(active))
				{
					add(start, x, row_left, row_right, y);

					fragment = None;
				}

				if wrapped {
					row_left = x;
					row_right = boundary_x(breaks.peek());
					y += height;
				}

				if let Some(span) = code {
					fragment.get_or_insert((span, x));
				}
			}
		}

		if let Some((_, start)) = fragment {
			add(start, unwrapped.width, row_left, row_right, y);
		}

		y += height;
		offset += line.len() + 1;
	}

	rectangles
}

fn link_cursor(
	layout: &TextLayout,
	links: &[(Range<usize>, String)],
	position: Point<Pixels>,
) -> CursorStyle {
	if layout.index_for_position(position).is_ok_and(|ix| {
		links.iter().any(|(range, url)| {
			range.contains(&ix)
				&& (local_files::is_url(url)
					|| decodex_protocol::local_markdown_path(url).is_some())
		})
	}) {
		CursorStyle::PointingHand
	} else {
		CursorStyle::IBeam
	}
}

fn selection_highlights(
	length: usize,
	highlights: Vec<(Range<usize>, HighlightStyle)>,
	selection: Range<usize>,
) -> Vec<(Range<usize>, HighlightStyle)> {
	let mut boundaries = vec![0, length];

	for (range, _) in &highlights {
		boundaries.extend([range.start, range.end]);
	}

	if !selection.is_empty() {
		boundaries.extend([selection.start, selection.end]);
	}

	boundaries.sort_unstable();
	boundaries.dedup();

	boundaries
		.windows(2)
		.map(|ends| {
			let range = ends[0]..ends[1];
			let mut style = highlights
				.iter()
				.find(|(r, _)| r.contains(&range.start))
				.map(|(_, s)| *s)
				.unwrap_or_default();

			if selection.contains(&range.start) {
				style.background_color = Some(ui_theme::rgba(0x788dff66).into());
			}

			(range, style)
		})
		.collect()
}

#[cfg(test)]
#[path = "agent_text_link_hover_tests.rs"]
mod link_hover_tests;
#[cfg(test)]
mod tests {
	use std::slice;

	use gpui::prelude::{ParentElement as _, Styled as _};

	use crate::shell::agent_surface::selectable_text::{
		self, ClipboardItem, Context, FontWeight, IntoElement, SelectableText, Window, typography,
	};

	struct Preview {
		text: String,
	}
	impl gpui::Render for Preview {
		fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
			gpui::div().w(gpui::px(250.)).child(SelectableText {
				key: "changing-selection".into(),
				text: self.text.clone(),
				highlights: Vec::new(),
				links: Vec::new(),
			})
		}
	}

	#[test]
	fn selection_splits_styled_runs_without_overlap() {
		let bold =
			gpui::HighlightStyle { font_weight: Some(FontWeight::BOLD), ..Default::default() };
		let runs = selectable_text::selection_highlights(
			12,
			vec![(0..6, bold), (6..12, Default::default())],
			3..9,
		);

		assert_eq!(
			runs.iter().map(|(r, _)| r.clone()).collect::<Vec<_>>(),
			vec![0..3, 3..6, 6..9, 9..12]
		);
		assert_eq!(runs[1].1.font_weight, Some(FontWeight::BOLD));
		assert!(runs[1].1.background_color.is_some());
		assert!(runs[3].1.background_color.is_none());
	}

	#[gpui::test]
	fn inline_code_backgrounds_follow_visual_wraps(cx: &mut gpui::TestAppContext) {
		struct PreviewCode {
			layout: Option<gpui::TextLayout>,
		}

		const SOURCE: &str = "Try writing a short code phrase that wraps across lines. Done.";

		impl gpui::Render for PreviewCode {
			fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
				let code = 4..SOURCE.len() - " Done.".len();
				let text = gpui::StyledText::new(SOURCE)
					.with_highlights([(code.clone(), gpui::HighlightStyle::default())])
					.with_font_family_overrides([(
						code,
						typography::font(super::typography::Role::Code).family,
					)]);

				self.layout = Some(text.layout().clone());

				gpui::div()
					.w(gpui::px(115.))
					.text_size(gpui::px(13.))
					.line_height(gpui::px(20.))
					.child(text)
			}
		}

		let (view, visual) = cx.add_window_view(|_, _| PreviewCode { layout: None });

		visual.update(crate::ui_frame::draw_current_frame);

		view.read_with(visual, |preview, _| {
			let layout = preview.layout.as_ref().unwrap();
			let span = 4..SOURCE.len() - " Done.".len();
			let bands =
				super::code_backgrounds(layout, slice::from_ref(&span), gpui::TextAlign::Left);

			assert!(bands.len() > 1);
			assert!(bands[0].left() > bands[1].left());
			assert!(
				bands.windows(2).all(|rows| rows[1].top() - rows[0].top() == layout.line_height())
			);
			assert!(bands.iter().all(|band| {
				band.right() <= layout.bounds().right() + super::INLINE_CODE_PADDING_X
					&& band.size.height == layout.line_height() - 2. * super::INLINE_CODE_INSET_Y
			}));
		});
	}

	#[gpui::test]
	fn dragging_past_the_text_keeps_extending_the_selection(cx: &mut gpui::TestAppContext) {
		cx.update(crate::composer_input::bind_keys);

		let (_, visual) = cx.add_window_view(|_, _| Preview { text: "A calm reading day.".into() });

		visual.update(crate::ui_frame::draw_current_frame);

		let bounds = visual.debug_bounds("changing-selection").expect("text");
		let start = gpui::point(bounds.left() + gpui::px(1.), bounds.top() + gpui::px(8.));
		let end = gpui::point(bounds.right() + gpui::px(24.), bounds.bottom() + gpui::px(24.));

		visual.simulate_mouse_down(start, gpui::MouseButton::Left, Default::default());
		visual.simulate_mouse_move(end, gpui::MouseButton::Left, Default::default());
		visual.simulate_mouse_up(end, gpui::MouseButton::Left, Default::default());
		visual.simulate_keystrokes("cmd-c");
		visual.update(|_, cx| {
			assert_eq!(
				cx.read_from_clipboard().and_then(|item| item.text()).as_deref(),
				Some("A calm reading day.")
			);
		});
	}

	#[gpui::test]
	fn copy_uses_the_visible_selection_after_unicode_text_changes(cx: &mut gpui::TestAppContext) {
		cx.update(crate::composer_input::bind_keys);

		let (preview, visual) = cx.add_window_view(|_, _| Preview { text: "abcd".into() });

		visual.update(crate::ui_frame::draw_current_frame);

		let bounds = visual.debug_bounds("changing-selection").expect("text");

		visual.simulate_click(bounds.center(), gpui::Modifiers::default());
		visual.simulate_keystrokes("cmd-a");

		preview.update(visual, |s, cx| {
			s.text = "中文".into();

			cx.notify();
		});

		visual.update(|window, cx| {
			window.draw(cx).clear(cx);
			cx.write_to_clipboard(ClipboardItem::new_string("sentinel".into()));
		});
		visual.simulate_keystrokes("cmd-c");
		visual.update(|_, cx| {
			assert_eq!(cx.read_from_clipboard().and_then(|item| item.text()), Some("中".into()));
		});
	}
}
