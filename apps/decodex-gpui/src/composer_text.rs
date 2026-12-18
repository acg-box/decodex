//! Wrapped text geometry shared by painting, selection, and native input methods.
use core::panic::Location;
use std::{mem, ops::Range};

use gpui::{AvailableSpace, DispatchPhase, MouseMoveEvent, Size, TextAlign, TextStyle};
use ui_theme::{BODY_LINE_HEIGHT, BODY_SIZE, COMPOSER_SUGGESTION_GAP, typography};

use crate::composer_input::{
	self, App, Bounds, ComposerInput, Element, ElementId, ElementInputHandler, Entity,
	GlobalElementId, InspectorElementId, LayoutId, Pixels, Point, SharedString, Style, TextRun,
	UnderlineStyle, Window, WrappedLine, cursor,
	hint::SuggestionActions,
	ui_theme::{self, TEXT_MUTED},
};

pub(super) struct ComposerTextElement {
	pub(super) input: Entity<ComposerInput>,
}
impl Element for ComposerTextElement {
	type PrepaintState = TextPaint;
	type RequestLayoutState = Option<SuggestionActions>;

	fn id(&self) -> Option<ElementId> {
		None
	}

	fn source_location(&self) -> Option<&'static Location<'static>> {
		None
	}

	fn request_layout(
		&mut self,
		_: Option<&GlobalElementId>,
		_: Option<&InspectorElementId>,
		window: &mut Window,
		cx: &mut App,
	) -> (LayoutId, Self::RequestLayoutState) {
		let mut style = Style::default();

		style.size.width = composer_input::relative(1.0).into();

		let input = self.input.clone();
		let text_style = window.text_style();
		let actions = SuggestionActions::measure(&input, window, cx);
		let action_size = actions.as_ref().map(|actions| actions.size);

		(
			window.request_measured_layout(style, move |known, available, window, cx| {
				let width = known.width.unwrap_or_else(|| match available.width {
					AvailableSpace::Definite(width) => width,
					_ => gpui::px(500.0),
				});
				let input = input.read(cx);
				let layout = layout_text(input, width, action_size, window, &text_style);
				let limit = if input.appearance.multiline() { 6.0 } else { 1.0 };
				let line_height = line_height(&layout.lines);

				gpui::size(width, layout.height.clamp(line_height, line_height * limit))
			}),
			actions,
		)
	}

	fn prepaint(
		&mut self,
		_: Option<&GlobalElementId>,
		_: Option<&InspectorElementId>,
		bounds: Bounds<Pixels>,
		actions: &mut Self::RequestLayoutState,
		window: &mut Window,
		cx: &mut App,
	) -> TextPaint {
		let input = self.input.read(cx);
		let action_size = actions.as_ref().map(|actions| actions.size);
		let layout =
			layout_text(input, bounds.size.width, action_size, window, &window.text_style());
		let caret = caret_position(&layout.lines, input.cursor_offset(), input.caret_after_wrap).y;
		let max = (layout.height - bounds.size.height).max(gpui::px(0.0));
		let offset = if input.scroll_manually {
			input.text_offset.clamp(gpui::px(0.0), max)
		} else {
			input
				.text_offset
				.max(caret + line_height(&layout.lines) - bounds.size.height)
				.min(caret)
				.clamp(gpui::px(0.0), max)
		};

		if let (Some(actions), Some(position)) = (actions, layout.action_origin) {
			let origin = bounds.origin + position - gpui::point(gpui::px(0.), offset);

			actions.element.prepaint_at(origin, window, cx);
		}

		TextPaint { lines: layout.lines, offset }
	}

	fn paint(
		&mut self,
		_: Option<&GlobalElementId>,
		_: Option<&InspectorElementId>,
		bounds: Bounds<Pixels>,
		actions: &mut Self::RequestLayoutState,
		state: &mut TextPaint,
		window: &mut Window,
		cx: &mut App,
	) {
		let input = self.input.read(cx);
		let focus = input.focus_handle.clone();
		let selection = input.selected_range.clone();
		let caret_after_wrap = input.caret_after_wrap;
		let draw_cursor = cursor::eligible(
			focus.is_focused(window),
			cursor::window_accepts_caret(window),
			selection.is_empty(),
		);
		let next = composer_input::next_boundary(&input.content, input.cursor_offset());
		let origin = bounds.origin - gpui::point(gpui::px(0.), state.offset);

		window.handle_input(&focus, ElementInputHandler::new(bounds, self.input.clone()), cx);

		let editor = self.input.clone();

		window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
			if phase == DispatchPhase::Capture && editor.read(cx).mouse_selection.is_some() {
				editor.update(cx, |input, cx| input.on_mouse_move(event, cx));
			}
		});

		let line_height = line_height(&state.lines);
		let mut line_origin = origin;
		let mut start = 0;

		for line in &state.lines {
			let from = selection.start.saturating_sub(start);
			let to = selection.end.saturating_sub(start).min(line.len());

			if from < to {
				paint_selection(line, from..to, line_origin, line_height, window);
			}

			let _ = line.paint(line_origin, line_height, TextAlign::Left, None, window, cx);

			line_origin.y += line.size(line_height).height;
			start += line.len() + 1;
		}

		if let Some(actions) = actions {
			actions.element.paint(window, cx);
		}

		if draw_cursor {
			let caret = caret_position(&state.lines, selection.end, caret_after_wrap);
			let next = position_at(&state.lines, next);
			let width = if next.y == caret.y && next.x > caret.x {
				next.x - caret.x
			} else {
				font_size(&state.lines) * 0.6
			};

			self.input.update(cx, |input, cx| {
				input.cursor.paint(
					selection.end,
					Bounds::new(origin + caret, gpui::size(width, line_height)),
					bounds,
					state.offset,
					window,
					cx,
				);
			});
		}

		self.input.update(cx, |input, _| {
			input.last_layout = Some(mem::take(&mut state.lines));
			input.last_bounds = Some(bounds);
			input.text_offset = state.offset;
		});
	}
}

pub(super) struct TextPaint {
	lines: Vec<WrappedLine>,
	offset: Pixels,
}

struct TextLayout {
	lines: Vec<WrappedLine>,
	height: Pixels,
	action_origin: Option<Point<Pixels>>,
}

pub(super) fn line_height(lines: &[WrappedLine]) -> Pixels {
	// Input events can use the last painted layout before a new font size draws.
	(font_size(lines) / BODY_SIZE) * BODY_LINE_HEIGHT
}

pub(super) fn position_at(lines: &[WrappedLine], index: usize) -> Point<Pixels> {
	caret_position(lines, index, false)
}

pub(super) fn caret_position(
	lines: &[WrappedLine],
	index: usize,
	after_wrap: bool,
) -> Point<Pixels> {
	let line_height = line_height(lines);
	let mut start = 0;
	let mut y = gpui::px(0.0);

	for line in lines {
		if index <= start + line.len() {
			let local = index - start;
			let position = line.position_for_index(local, line_height).unwrap_or_default();
			let next_row = (position.y / line_height) as usize + 1;

			if after_wrap
				&& next_row <= line.wrap_boundaries().len()
				&& row_start(line, next_row).0 == local
			{
				return gpui::point(gpui::px(0.0), y + position.y + line_height);
			}

			return position + gpui::point(gpui::px(0.0), y);
		}

		start += line.len() + 1;
		y += line.size(line_height).height;
	}

	gpui::point(gpui::px(0.0), y)
}

#[cfg(test)]
pub(super) fn index_at(lines: &[WrappedLine], position: Point<Pixels>) -> usize {
	caret_at(lines, position).0
}

pub(super) fn caret_at(lines: &[WrappedLine], position: Point<Pixels>) -> (usize, bool) {
	let line_height = line_height(lines);

	match line_at_y(lines, position.y) {
		Ok((start, line, y)) => {
			let local = line
				.closest_index_for_position(gpui::point(position.x, y), line_height)
				.unwrap_or_else(|index| index);
			let row = (y / line_height) as usize;

			(start + local, row > 0 && row_start(line, row).0 == local)
		},
		Err(end) => (end, false),
	}
}

pub(super) fn character_at(lines: &[WrappedLine], position: Point<Pixels>) -> Option<usize> {
	let (start, line, y) = line_at_y(lines, position.y).ok()?;

	line.index_for_position(gpui::point(position.x, y), line_height(lines))
		.ok()
		.map(|index| start + index)
}

pub(super) fn row_range_at(lines: &[WrappedLine], position: Point<Pixels>) -> Option<Range<usize>> {
	let (start, line, y) = line_at_y(lines, position.y).ok()?;
	let row = (y / line_height(lines)) as usize;

	Some(start + row_start(line, row).0..start + row_start(line, row + 1).0)
}

pub(super) fn height(lines: &[WrappedLine]) -> Pixels {
	let line_height = line_height(lines);

	lines.iter().map(|line| line.size(line_height).height).sum()
}

fn paint_selection(
	line: &WrappedLine,
	selection: Range<usize>,
	origin: Point<Pixels>,
	line_height: Pixels,
	window: &mut Window,
) {
	let color = ui_theme::rgba(0x60a5fa40);
	let paint_span = |window: &mut Window, origin: Point<Pixels>, start: Pixels, end: Pixels| {
		window.paint_quad(composer_input::fill(
			Bounds::new(
				origin + gpui::point(start, gpui::px(0.)),
				gpui::size((end - start).max(gpui::px(1.)), line_height),
			),
			color,
		));
	};
	let mut wraps = line.wrap_boundaries().iter().peekable();
	let mut row_origin = origin;
	let mut span_start = None;

	for (run_ix, run) in line.runs().iter().enumerate() {
		for (glyph_ix, glyph) in run.glyphs.iter().enumerate() {
			let x = glyph.position.x;
			let wrapped = wraps
				.next_if(|boundary| boundary.run_ix == run_ix && boundary.glyph_ix == glyph_ix)
				.is_some();
			let selected = selection.contains(&glyph.index);

			if (wrapped || !selected)
				&& let Some(start) = span_start.take()
			{
				paint_span(window, row_origin, start, x);
			}
			if wrapped {
				row_origin = gpui::point(origin.x - x, row_origin.y + line_height);
			}
			if selected {
				span_start.get_or_insert(x);
			}
		}
	}

	if let Some(start) = span_start {
		paint_span(window, row_origin, start, line.unwrapped_layout.width);
	}
}

fn font_size(lines: &[WrappedLine]) -> Pixels {
	lines
		.first()
		.map_or_else(|| typography::text_size(BODY_SIZE), |line| line.unwrapped_layout.font_size)
}

fn line_at_y(
	lines: &[WrappedLine],
	position_y: Pixels,
) -> Result<(usize, &WrappedLine, Pixels), usize> {
	let mut start = 0;
	let mut y = gpui::px(0.0);
	let line_height = line_height(lines);

	for line in lines {
		let next = y + line.size(line_height).height;

		if position_y < next {
			return Ok((start, line, (position_y - y).max(gpui::px(0.0))));
		}

		start += line.len() + 1;
		y = next;
	}

	Err(start.saturating_sub(1))
}

fn layout_text(
	input: &ComposerInput,
	width: Pixels,
	action_size: Option<Size<Pixels>>,
	window: &Window,
	style: &TextStyle,
) -> TextLayout {
	let text = if action_size.is_some() {
		input.placeholder.trim_end().into()
	} else if input.content.is_empty() {
		input.placeholder.clone()
	} else if input.secret {
		"*".repeat(input.content.len()).into()
	} else {
		input.visible_content().to_owned().into()
	};
	let mut lines = shape_text(input, text, width, window, style);
	let mut text_height = height(&lines);
	let action_origin = action_size.map(|actions| {
		let gap = gpui::px(COMPOSER_SUGGESTION_GAP);
		let available = width - actions.width - gap;
		let mut end = end_of_last_row(&lines);

		if end > available
			&& let Some(last) = lines.last()
		{
			// Reflow the last visible row so the text carries the controls onto
			// the next row. Earlier rows get the full text width.
			let row_start = last_row_start(last).0;
			let tail = shape_text(input, last.text[row_start..].into(), available, window, style);

			if let Some(row) = tail.first()
				&& let Some(boundary) = row.wrap_boundaries().last()
			{
				let split = row_start + row.runs()[boundary.run_ix].glyphs[boundary.glyph_ix].index;
				let (before, after) = last.text.split_at(split);
				let text = format!("{}\n{}", before.trim_end(), after.trim_start());

				lines.pop();
				lines.extend(shape_text(input, text.into(), width, window, style));

				text_height = height(&lines);
				end = end_of_last_row(&lines);
			}
		}

		let line_height = line_height(&lines);
		let x = if end <= available {
			end + gap
		} else {
			text_height += line_height;

			(width - actions.width).max(gpui::px(0.))
		};

		gpui::point(x, text_height - (line_height + actions.height) / 2.)
	});

	TextLayout { lines, height: text_height, action_origin }
}

fn last_row_start(line: &WrappedLine) -> (usize, Pixels) {
	row_start(line, line.wrap_boundaries().len())
}

fn row_start(line: &WrappedLine, row: usize) -> (usize, Pixels) {
	if row == 0 {
		return (0, gpui::px(0.));
	}

	line.wrap_boundaries().get(row - 1).map_or(
		(line.len(), line.unwrapped_layout.width),
		|boundary| {
			let glyph = &line.runs()[boundary.run_ix].glyphs[boundary.glyph_ix];

			(glyph.index, glyph.position.x)
		},
	)
}

fn end_of_last_row(lines: &[WrappedLine]) -> Pixels {
	lines.last().map_or(gpui::px(0.), |line| line.unwrapped_layout.width - last_row_start(line).1)
}

fn shape_text(
	input: &ComposerInput,
	text: SharedString,
	width: Pixels,
	window: &Window,
	style: &TextStyle,
) -> Vec<WrappedLine> {
	let empty = input.content.is_empty();
	let run = TextRun {
		len: text.len(),
		font: style.font(),
		color: if empty { crate::ui_theme::rgb(TEXT_MUTED).into() } else { style.color },
		background_color: None,
		underline: None,
		strikethrough: None,
	};
	let runs = if let Some(mark) = &input.marked_range {
		vec![
			TextRun { len: mark.start, ..run.clone() },
			TextRun {
				len: mark.len(),
				underline: Some(UnderlineStyle {
					color: Some(run.color),
					thickness: gpui::px(1.0),
					wavy: false,
				}),
				..run.clone()
			},
			TextRun { len: text.len().saturating_sub(mark.end), ..run },
		]
	} else {
		vec![run]
	};

	window
		.text_system()
		.shape_text(
			text,
			style.font_size.to_pixels(window.rem_size()),
			&runs,
			if input.appearance.multiline() || !empty {
				Some(width.max(gpui::px(1.0)))
			} else {
				None
			},
			None,
		)
		.unwrap_or_default()
		.into_vec()
}
