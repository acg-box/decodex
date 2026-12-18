//! Standard text navigation and deletion; no editor modes or extra UI.
use Boundary::{
	DocumentEnd, DocumentStart, LineEnd, LineStart, NextParagraphEnd, ParagraphEnd, ParagraphStart,
	PreviousParagraphStart, WordEnd, WordStart,
};
use Navigation::{CenterCaret, Delete, Move, Page, ScrollDocument, ScrollPage, Select, Vertical};
use gpui::{Action, Div, InteractiveElement as _, Stateful};

use crate::composer_input::{self, App, ComposerInput, Context, KeyBinding, text};

#[derive(Clone, Copy, Debug, PartialEq, Action)]
#[action(namespace = decodex_composer_input, no_json)]
enum Navigation {
	Move(Boundary),
	Select(Boundary),
	Delete(Boundary),
	Vertical(f32, bool),
	Page(f32, bool),
	ScrollPage(f32),
	ScrollDocument(f32),
	CenterCaret,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Boundary {
	WordStart,
	WordEnd,
	LineStart,
	LineEnd,
	ParagraphStart,
	ParagraphEnd,
	PreviousParagraphStart,
	NextParagraphEnd,
	DocumentStart,
	DocumentEnd,
}

impl ComposerInput {
	fn boundary(&self, boundary: Boundary) -> (usize, bool) {
		let cursor = self.cursor_offset();
		let offset = match boundary {
			Boundary::WordStart if self.secret => 0,
			Boundary::WordEnd if self.secret => self.content.len(),
			Boundary::WordStart => composer_input::word_boundary(&self.content, cursor, false),
			Boundary::WordEnd => composer_input::word_boundary(&self.content, cursor, true),
			Boundary::DocumentStart => 0,
			Boundary::DocumentEnd => self.content.len(),
			Boundary::ParagraphStart => self.content[..cursor].rfind('\n').map_or(0, |i| i + 1),
			Boundary::ParagraphEnd =>
				self.content[cursor..].find('\n').map_or(self.content.len(), |i| cursor + i),
			Boundary::PreviousParagraphStart => {
				let before = &self.content[..cursor];

				before.strip_suffix('\n').unwrap_or(before).rfind('\n').map_or(0, |i| i + 1)
			},
			Boundary::NextParagraphEnd => {
				let start = cursor + usize::from(self.content[cursor..].starts_with('\n'));

				self.content[start..].find('\n').map_or(self.content.len(), |i| start + i)
			},
			Boundary::LineStart | Boundary::LineEnd => {
				let row = self.last_layout.as_deref().and_then(|lines| {
					text::row_range_at(
						lines,
						text::caret_position(lines, cursor, self.caret_after_wrap),
					)
				});

				if matches!(boundary, Boundary::LineStart) {
					let start = row.map_or_else(
						|| self.content[..cursor].rfind('\n').map_or(0, |i| i + 1),
						|row| row.start,
					);

					return (start, true);
				}

				row.map_or_else(
					|| self.content[cursor..].find('\n').map_or(self.content.len(), |i| cursor + i),
					|row| row.end,
				)
			},
		};

		(offset, false)
	}

	fn center_caret(&mut self, cx: &mut Context<Self>) {
		if let (Some(lines), Some(bounds)) = (&self.last_layout, self.last_bounds) {
			let caret = text::caret_position(lines, self.cursor_offset(), self.caret_after_wrap);

			self.text_offset = (caret.y + text::line_height(lines) / 2. - bounds.size.height / 2.)
				.max(gpui::px(0.));
			self.scroll_manually = true;

			cx.notify();
		}
	}
}

pub(crate) fn shortcut_motion(action: &dyn Action) -> Option<String> {
	let motion = action.as_any().downcast_ref::<Navigation>()?;

	Some(match motion {
		Navigation::Move(b) => format!("MoveTo{b:?}"),
		Navigation::Select(b) => format!("SelectTo{b:?}"),
		Navigation::Delete(b) => format!("DeleteTo{b:?}"),
		Navigation::Vertical(d, select) => format!(
			"{}{}",
			if *select { "Select" } else { "Move" },
			if *d < 0. { "Up" } else { "Down" }
		),
		Navigation::Page(d, select) => format!(
			"{}Page{}",
			if *select { "Select" } else { "Move" },
			if *d < 0. { "Up" } else { "Down" }
		),
		Navigation::ScrollPage(d) =>
			if *d < 0. {
				"ScrollPageUp".to_owned()
			} else {
				"ScrollPageDown".to_owned()
			},
		Navigation::ScrollDocument(d) =>
			if *d < 0. {
				"ScrollToDocumentStart".to_owned()
			} else {
				"ScrollToDocumentEnd".to_owned()
			},
		Navigation::CenterCaret => "CenterCaret".to_owned(),
	})
}

pub(super) fn bind_keys(cx: &mut App) {
	let standard = [
		("alt-left", Move(WordStart)),
		("alt-right", Move(WordEnd)),
		("alt-shift-left", Select(WordStart)),
		("alt-shift-right", Select(WordEnd)),
		("cmd-left", Move(LineStart)),
		("cmd-right", Move(LineEnd)),
		("cmd-shift-left", Select(LineStart)),
		("cmd-shift-right", Select(LineEnd)),
		("alt-up", Move(PreviousParagraphStart)),
		("alt-down", Move(NextParagraphEnd)),
		("alt-shift-up", Select(PreviousParagraphStart)),
		("alt-shift-down", Select(NextParagraphEnd)),
		("cmd-up", Move(DocumentStart)),
		("cmd-down", Move(DocumentEnd)),
		("cmd-shift-up", Select(DocumentStart)),
		("cmd-shift-down", Select(DocumentEnd)),
		("home", if cfg!(target_os = "macos") { ScrollDocument(-1.) } else { Move(DocumentStart) }),
		("end", if cfg!(target_os = "macos") { ScrollDocument(1.) } else { Move(DocumentEnd) }),
		("shift-home", Select(DocumentStart)),
		("shift-end", Select(DocumentEnd)),
		("up", Vertical(-1.0, false)),
		("down", Vertical(1.0, false)),
		("shift-up", Vertical(-1.0, true)),
		("shift-down", Vertical(1.0, true)),
		("pageup", ScrollPage(-1.0)),
		("pagedown", ScrollPage(1.0)),
		("alt-pageup", Page(-1.0, false)),
		("alt-pagedown", Page(1.0, false)),
		("shift-pageup", Page(-1.0, true)),
		("shift-pagedown", Page(1.0, true)),
		("alt-backspace", Delete(WordStart)),
		("alt-delete", Delete(WordEnd)),
		("cmd-backspace", Delete(LineStart)),
		("cmd-delete", Delete(LineEnd)),
	];
	let macos = [
		("ctrl-a", Move(ParagraphStart)),
		("ctrl-e", Move(ParagraphEnd)),
		("ctrl-shift-a", Select(ParagraphStart)),
		("ctrl-shift-e", Select(ParagraphEnd)),
		("ctrl-left", Move(LineStart)),
		("ctrl-right", Move(LineEnd)),
		("ctrl-shift-left", Select(LineStart)),
		("ctrl-shift-right", Select(LineEnd)),
		("ctrl-alt-b", Move(WordStart)),
		("ctrl-alt-f", Move(WordEnd)),
		("ctrl-alt-shift-b", Select(WordStart)),
		("ctrl-alt-shift-f", Select(WordEnd)),
		("ctrl-p", Vertical(-1.0, false)),
		("ctrl-n", Vertical(1.0, false)),
		("ctrl-shift-p", Vertical(-1.0, true)),
		("ctrl-shift-n", Vertical(1.0, true)),
		("ctrl-up", ScrollPage(-1.0)),
		("ctrl-down", ScrollPage(1.0)),
		("ctrl-v", Page(1.0, false)),
		("ctrl-shift-v", Page(1.0, true)),
		("ctrl-l", CenterCaret),
		("ctrl-alt-backspace", Delete(WordStart)),
	];

	cx.bind_keys(
		standard
			.into_iter()
			.chain(macos.into_iter().filter(|_| cfg!(target_os = "macos")))
			.map(|(key, motion)| KeyBinding::new(key, motion, Some("ComposerInput"))),
	);
}

pub(super) fn bind_actions(input: Stateful<Div>, cx: &mut Context<ComposerInput>) -> Stateful<Div> {
	input.on_action(cx.listener(|input, action: &Navigation, _, cx| match *action {
		Navigation::Move(boundary) => input.apply_caret(input.boundary(boundary), false, cx),
		Navigation::Select(boundary) => input.apply_caret(input.boundary(boundary), true, cx),
		Navigation::Delete(boundary) => {
			input.delete_to(input.boundary(boundary).0, None, cx);
		},
		Navigation::Vertical(direction, extend) => input.vertical(direction, extend, cx),
		Navigation::Page(direction, extend) => {
			let rows = input
				.last_bounds
				.zip(input.last_layout.as_deref())
				.map_or(1., |(bounds, lines)| {
					(bounds.size.height / text::line_height(lines)).floor().max(1.)
				});

			input.vertical(direction * rows, extend, cx);
		},
		Navigation::ScrollPage(direction) | Navigation::ScrollDocument(direction) => {
			if let (Some(bounds), Some(lines)) = (input.last_bounds, &input.last_layout) {
				let end = (text::height(lines) - bounds.size.height).max(gpui::px(0.));
				let amount = if matches!(*action, Navigation::ScrollPage(_)) {
					bounds.size.height
				} else {
					end
				};

				input.text_offset =
					(input.text_offset + amount * direction).clamp(gpui::px(0.), end);
				input.scroll_manually = true;

				cx.notify();
			}
		},
		Navigation::CenterCaret => input.center_caret(cx),
	}))
}

#[cfg(test)]
mod tests {
	use gpui::Focusable as _;

	use crate::{
		composer_input::{self, shortcuts::ComposerInput},
		ui_frame,
	};

	#[gpui::test]
	fn editing_keys_preserve_other_lines_and_support_undo(cx: &mut gpui::TestAppContext) {
		cx.update(super::super::bind_keys);

		let (input, visual) = cx.add_window_view(|_, cx| ComposerInput::new(0, cx));

		visual.simulate_resize(gpui::size(gpui::px(500.), gpui::px(200.)));
		visual.update(|window, cx| {
			window.focus(&input.focus_handle(cx), cx);
			input.update(cx, |s, cx| s.set_content("first line\nhello, world", cx));
			window.draw(cx).clear(cx);
		});
		visual.simulate_keystrokes("alt-backspace");
		input.read_with(visual, |s, _| assert_eq!(s.content(), "first line\nhello, "));
		visual.simulate_keystrokes("cmd-backspace");
		input.read_with(visual, |s, _| assert_eq!(s.content(), "first line\n"));
		visual.simulate_keystrokes("cmd-z");
		input.read_with(visual, |s, _| assert_eq!(s.content(), "first line\nhello, "));
		visual.simulate_keystrokes("cmd-right cmd-shift-left");
		input.read_with(visual, |s, _| assert_eq!(&s.content[s.selected_range.clone()], "hello, "));
		visual.simulate_keystrokes("alt-backspace");
		input.read_with(visual, |s, _| assert_eq!(s.content(), "first line\n"));
		visual.simulate_keystrokes("cmd-up alt-delete");
		input.read_with(visual, |s, _| assert_eq!(s.content(), " line\n"));
		visual.simulate_keystrokes("cmd-delete");
		input.read_with(visual, |s, _| assert_eq!(s.content(), "\n"));
	}

	#[gpui::test]
	fn caret_stays_on_its_visual_row_and_retains_column(cx: &mut gpui::TestAppContext) {
		cx.update(super::super::bind_keys);

		let (input, visual) = cx.add_window_view(|_, cx| ComposerInput::new(0, cx));

		visual.simulate_resize(gpui::size(gpui::px(205.), gpui::px(300.)));

		let draft = "这是需要自动换行的中文草稿，Wrap selection。";

		input.update(visual, |input, cx| input.set_content(draft, cx));
		visual.update(|window, cx| {
			window.focus(&input.focus_handle(cx), cx);

			ui_frame::draw_current_frame(window, cx);
		});
		visual.simulate_keystrokes("cmd-left cmd-shift-right");

		input.read_with(visual, |input, _| {
			let line = &input.last_layout.as_ref().unwrap()[0];
			let [boundary] = line.wrap_boundaries() else { panic!("two visual rows") };
			let split = line.runs()[boundary.run_ix].glyphs[boundary.glyph_ix].index;

			assert_eq!(input.selected_range, split..draft.len());
		});

		input.update(visual, |input, cx| input.set_content("mmmmmm\nm\nmmmmmm", cx));
		visual.update(crate::ui_frame::draw_current_frame);
		visual.simulate_keystrokes("left left up up");
		input.read_with(visual, |input, _| assert_eq!(input.selected_range, 4..4));
	}

	#[cfg(target_os = "macos")]
	#[gpui::test]
	fn control_a_and_e_use_the_current_paragraph_across_soft_wraps(cx: &mut gpui::TestAppContext) {
		cx.update(composer_input::bind_keys);

		let (input, visual) = cx.add_window_view(|_, cx| ComposerInput::new(0, cx));

		visual.simulate_resize(gpui::size(gpui::px(205.), gpui::px(300.)));

		let prefix = "before\n";
		let paragraph = "这是需要自动换行的中文草稿，Wrap selection。";
		let draft = format!("{prefix}{paragraph}\nafter");
		let start = prefix.len();
		let end = start + paragraph.len();

		visual.update(|window, cx| {
			window.focus(&input.focus_handle(cx), cx);
			input.update(cx, |input, cx| {
				input.set_content(&draft, cx);
				input.move_to(end, cx);
			});

			crate::ui_frame::draw_current_frame(window, cx);
		});
		visual.simulate_keystrokes("cmd-left");
		input.read_with(visual, |input, _| assert!(input.cursor_offset() > start));
		visual.simulate_keystrokes("ctrl-a ctrl-a");
		input.read_with(visual, |input, _| assert_eq!(input.selected_range, start..start));
		visual.simulate_keystrokes("ctrl-e ctrl-e");
		input.read_with(visual, |input, _| assert_eq!(input.selected_range, end..end));
		visual.simulate_keystrokes("ctrl-shift-a");
		input.read_with(visual, |input, _| {
			assert_eq!(input.selected_passage().as_deref(), Some(paragraph))
		});
		visual.simulate_keystrokes("ctrl-shift-e");
		input.read_with(visual, |input, _| assert_eq!(input.selected_range, end..end));
	}

	#[cfg(target_os = "macos")]
	#[gpui::test]
	fn control_line_edits_keep_the_draft_and_undo_consistent(cx: &mut gpui::TestAppContext) {
		cx.update(composer_input::bind_keys);

		let (input, visual) = cx.add_window_view(|_, cx| ComposerInput::new(0, cx));
		let first = "中👩‍💻";
		let draft = format!("{first} tail\nnext");

		visual.update(|window, cx| {
			window.focus(&input.focus_handle(cx), cx);
			input.update(cx, |input, cx| {
				input.set_content(&draft, cx);
				input.move_to(first.len(), cx);
			});

			crate::ui_frame::draw_current_frame(window, cx);
		});
		visual.simulate_keystrokes("ctrl-k ctrl-k");
		input.read_with(visual, |input, _| assert_eq!(input.content(), format!("{first}next")));
		visual.simulate_keystrokes("ctrl-y");
		input.read_with(visual, |input, _| assert_eq!(input.content(), draft));
		visual.simulate_keystrokes("cmd-z cmd-z");
		input.read_with(visual, |input, _| assert_eq!(input.content(), draft));
		visual.simulate_keystrokes("cmd-shift-z");
		input.read_with(visual, |input, _| assert_eq!(input.content(), format!("{first}next")));
		visual.simulate_keystrokes("ctrl-o");
		input.read_with(visual, |input, _| {
			assert_eq!(input.content(), format!("{first}\nnext"));
			assert_eq!(input.cursor_offset(), first.len());
		});
		visual.simulate_keystrokes("ctrl-t");
		input.read_with(visual, |input, _| assert_eq!(input.content(), "👩‍💻中\nnext"));
		visual.simulate_keystrokes("alt-enter ctrl-enter shift-enter");
		input.read_with(visual, |input, _| assert_eq!(input.content(), "👩‍💻中\n\n\n\nnext"));
	}

	#[cfg(target_os = "macos")]
	#[gpui::test]
	fn paging_scrolls_the_draft_without_moving_the_caret(cx: &mut gpui::TestAppContext) {
		cx.update(composer_input::bind_keys);

		let (input, visual) = cx.add_window_view(|_, cx| ComposerInput::new(0, cx));

		visual.simulate_resize(gpui::size(gpui::px(400.), gpui::px(110.)));

		let draft = "A line\n".repeat(50);

		visual.update(|window, cx| {
			window.focus(&input.focus_handle(cx), cx);
			input.update(cx, |input, cx| {
				input.set_content(&draft, cx);
				input.move_to(2, cx);
			});

			crate::ui_frame::draw_current_frame(window, cx);
		});
		visual.simulate_keystrokes("pagedown");
		input.read_with(visual, |input, _| {
			assert_eq!(input.cursor_offset(), 2);
			assert!(input.text_offset > gpui::px(0.));
		});
		visual.simulate_keystrokes("home");
		input.read_with(visual, |input, _| {
			assert_eq!(input.cursor_offset(), 2);
			assert_eq!(input.text_offset, gpui::px(0.));
		});
		visual.simulate_keystrokes("alt-pagedown");
		input.read_with(visual, |input, _| assert!(input.cursor_offset() > 2));
	}

	#[test]
	fn character_navigation_keeps_composed_graphemes_intact() {
		let text = "你e\u{301}👩‍💻";

		assert_eq!(composer_input::previous_boundary(text, text.len()), "你e\u{301}".len());
		assert_eq!(composer_input::next_boundary(text, "你".len()), "你e\u{301}".len());
		assert_eq!(composer_input::previous_boundary(text, "你e\u{301}".len()), "你".len());
	}
}
