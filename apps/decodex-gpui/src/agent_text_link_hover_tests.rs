//! Link hover uses the same shaped text and destination rules as a click.
use gpui::{
	Context, CursorStyle, IntoElement, MouseButton, MouseExitEvent, ParentElement as _, Render,
	Styled as _, StyledText, TestAppContext, TextLayout, VisualTestContext, Window,
};

use crate::{
	shell::agent_surface::{
		markdown,
		selectable_text::{self, links},
	},
	ui_motion::HOVER_OPEN_DELAY,
};

struct Reply {
	source: &'static str,
	top: f32,
}
impl Render for Reply {
	fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
		gpui::div()
			.w(gpui::px(400.))
			.pt(gpui::px(self.top))
			.flex()
			.flex_col()
			.child(markdown::render_reply(self.source, "reply", None))
			.child(markdown::render_user_message(self.source, "input", None))
			.child(markdown::render(self.source, "report"))
	}
}

fn draw_text(cx: &mut VisualTestContext, text: &str, width: f32, top: f32) -> TextLayout {
	let text = StyledText::new(text.to_owned());
	let layout = text.layout().clone();

	cx.draw(
		gpui::point(gpui::px(20.), gpui::px(top)),
		gpui::size(gpui::px(width), gpui::px(200.)),
		|_, _| text,
	);

	layout
}

#[gpui::test]
fn link_pointer_matches_actionable_glyphs_and_excludes_whitespace(cx: &mut TestAppContext) {
	let visual = cx.add_empty_window();
	let text = "plain 界 link after";
	let start = text.find('界').expect("link start");
	let end = text.find(" after").expect("link end");
	let layout = draw_text(visual, text, 300., 20.);
	let over_link = layout.position_for_index(start).expect("link glyph")
		+ gpui::point(gpui::px(1.), gpui::px(3.));

	for destination in [
		"https://example.com/文档_(one)",
		"http://example.com",
		"codex://threads/native-id",
		"/tmp/example.rs:12:3",
		"/tmp/演示%20clip.mp4",
		"file:///tmp/video.mov",
	] {
		let links = vec![(start..end, destination.to_owned())];

		assert_eq!(
			selectable_text::link_cursor(selectable_text::link_at(&layout, &links, over_link)),
			CursorStyle::PointingHand
		);

		for at in [
			layout.position_for_index(0).expect("plain glyph")
				+ gpui::point(gpui::px(1.), gpui::px(3.)),
			layout.position_for_index(end).expect("after link")
				+ gpui::point(gpui::px(1.), gpui::px(3.)),
			gpui::point(layout.bounds().right() + gpui::px(5.), over_link.y),
			gpui::point(over_link.x, layout.bounds().bottom() + gpui::px(5.)),
		] {
			assert_eq!(
				selectable_text::link_cursor(selectable_text::link_at(&layout, &links, at)),
				CursorStyle::IBeam
			);
		}
	}
	for destination in [
		"relative.md",
		"file://host/x.mp4",
		"//host/f.pdf",
		"javascript:alert(1)",
		"mailto:reader@example.com",
	] {
		let links = vec![(start..end, destination.to_owned())];

		assert_eq!(
			selectable_text::link_cursor(selectable_text::link_at(&layout, &links, over_link)),
			CursorStyle::IBeam
		);
	}
}

#[gpui::test]
fn link_pointer_recomputes_wrapped_targets_after_reflow_and_movement(cx: &mut TestAppContext) {
	let visual = cx.add_empty_window();
	let text = "before wide 界 wrapped label after";
	let start = text.find("wide").expect("link start");
	let end = text.find(" after").expect("link end");
	let links = vec![(start..end, "https://example.com".to_owned())];
	let layout = draw_text(visual, text, 100., 20.);
	let first = layout.position_for_index(start).expect("first line");
	let last = layout.position_for_index(end - 1).expect("last line");

	assert!(last.y > first.y, "the link must wrap");

	for (index, character) in text.char_indices().filter(|(index, _)| (start..end).contains(index))
	{
		if !character.is_whitespace() {
			// At a wrap boundary GPUI returns the previous line's end for the caret.
			// Sample inside the glyph by moving back from its trailing caret instead.
			let at =
				layout.position_for_index(index + character.len_utf8()).expect("wrapped glyph")
					+ gpui::point(gpui::px(-1.), gpui::px(3.));

			assert_eq!(
				selectable_text::link_cursor(selectable_text::link_at(&layout, &links, at)),
				CursorStyle::PointingHand,
				"{character:?} at byte {index}, position {at:?}, hit {:?}",
				layout.index_for_position(at)
			);
		}
	}

	let old_target = last + gpui::point(gpui::px(1.), gpui::px(3.));
	let layout = draw_text(visual, text, 400., 20.);

	assert_eq!(
		selectable_text::link_cursor(selectable_text::link_at(&layout, &links, old_target)),
		CursorStyle::IBeam
	);

	let at = layout.position_for_index(start).expect("reflowed link")
		+ gpui::point(gpui::px(1.), gpui::px(3.));

	assert_eq!(
		selectable_text::link_cursor(selectable_text::link_at(&layout, &links, at)),
		CursorStyle::PointingHand
	);

	let layout = draw_text(visual, text, 400., 120.);

	assert_eq!(
		selectable_text::link_cursor(selectable_text::link_at(&layout, &links, at)),
		CursorStyle::IBeam
	);

	let at = layout.position_for_index(start).expect("moved link")
		+ gpui::point(gpui::px(1.), gpui::px(3.));

	assert_eq!(
		selectable_text::link_cursor(selectable_text::link_at(&layout, &links, at)),
		CursorStyle::PointingHand
	);
}

fn settle(visual: &mut VisualTestContext, delay: std::time::Duration) {
	visual.update(crate::ui_frame::draw_current_frame);
	visual.run_until_parked();
	visual.executor().advance_clock(delay);
	visual.run_until_parked();
	visual.update(crate::ui_frame::draw_current_frame);
}

#[gpui::test]
fn reply_hint_tracks_replacements_and_scrolling_without_opening_a_url(cx: &mut TestAppContext) {
	let (reply, visual) =
		cx.add_window_view(|_, _| Reply { source: "[Report](https://a.test/original)", top: 8. });

	visual.update(crate::ui_frame::draw_current_frame);

	let line = visual.debug_bounds("reply-0").expect("reply");
	let at = line.origin + gpui::point(gpui::px(2.), gpui::px(8.));

	visual.simulate_mouse_move(at, None, Default::default());

	settle(visual, HOVER_OPEN_DELAY / 2);

	assert!(visual.debug_bounds("hover-hint-surface").is_none());

	settle(visual, HOVER_OPEN_DELAY / 2);

	let first = visual.debug_bounds("hover-hint-surface").expect("host after dwell");

	assert_eq!(visual.debug_bounds("reply-0"), Some(line));

	reply.update(visual, |row, cx| {
		row.source = "[Report](https://files.example.com/final?token=test#part)";

		cx.notify();
	});

	settle(visual, std::time::Duration::ZERO);

	assert!(visual.debug_bounds("hover-hint-surface").is_none());

	settle(visual, HOVER_OPEN_DELAY);

	let next = visual.debug_bounds("hover-hint-surface").expect("replacement host");

	assert!(next.size.width > first.size.width);

	reply.update(visual, |row, cx| {
		row.top += 80.;

		cx.notify();
	});

	settle(visual, std::time::Duration::ZERO);

	assert!(visual.debug_bounds("hover-hint-surface").is_none());
	assert!(visual.opened_url().is_none());
}

#[test]
fn preview_exposes_only_the_parsed_web_host() {
	for (label, target, expected) in [
		(
			"Download",
			"https://user:pass@Files.Example.com:8443/a?key=hidden#part",
			Some("files.example.com"),
		),
		("https://trusted.example", "http://trusted.example@other.test/a", Some("other.test")),
		("Docs", "http://[::1]:3000/path", Some("[::1]")),
		("Read", "https://例子.测试/文档", Some("xn--fsqu00a.xn--0zwm56d")),
		("https://a.test/path", "https://a.test/path", None),
		("A.test", "https://a.test/", None),
		("Invalid", "https://[broken", None),
		("Thread", "codex://threads/native-id", None),
		("Local", "file:///tmp/a", None),
		("Local", "/tmp/a", None),
		("Other", "javascript:alert(1)", None),
	] {
		assert_eq!(links::preview_host(label, target).as_deref(), expected);
	}
}

#[gpui::test]
fn hint_uses_one_formatted_reply_label_and_yields_to_selection_and_click(cx: &mut TestAppContext) {
	let (_, visual) = cx.add_window_view(|_, _| Reply {
		source: "[**Get** report](https://files.example.com/full?q=1#anchor)",
		top: 8.,
	});

	visual.update(crate::ui_frame::draw_current_frame);

	let offset = gpui::point(gpui::px(2.), gpui::px(8.));

	for block in ["input-0", "report-0"] {
		let at = visual.debug_bounds(block).expect("non-reply block").origin + offset;

		visual.simulate_mouse_move(at, None, Default::default());

		settle(visual, HOVER_OPEN_DELAY);

		assert!(visual.debug_bounds("hover-hint-surface").is_none());
	}

	let start = visual.debug_bounds("reply-0").expect("reply").origin + offset;
	let end = start + gpui::point(gpui::px(42.), gpui::px(0.));

	visual.simulate_mouse_move(start, None, Default::default());

	settle(visual, HOVER_OPEN_DELAY / 2);

	visual.simulate_mouse_move(end, None, Default::default());

	settle(visual, HOVER_OPEN_DELAY / 2);

	assert!(visual.debug_bounds("hover-hint-surface").is_some());

	visual.simulate_mouse_down(end, MouseButton::Left, Default::default());
	visual.simulate_mouse_move(start, MouseButton::Left, Default::default());

	settle(visual, HOVER_OPEN_DELAY);

	assert!(visual.debug_bounds("hover-hint-surface").is_none());

	visual.simulate_mouse_up(start, MouseButton::Left, Default::default());

	settle(visual, HOVER_OPEN_DELAY);

	assert!(visual.debug_bounds("hover-hint-surface").is_none());
	assert!(visual.opened_url().is_none());

	visual.simulate_click(start, Default::default());

	assert_eq!(visual.opened_url().as_deref(), Some("https://files.example.com/full?q=1#anchor"));
}

#[gpui::test]
fn adjacent_links_restart_dwell_and_window_exit_clears_the_hint(cx: &mut TestAppContext) {
	let (_, visual) = cx.add_window_view(|_, _| Reply {
		source: "[One](https://a.test)[Two](https://files.example.com)",
		top: 8.,
	});

	visual.update(crate::ui_frame::draw_current_frame);

	let line = visual.debug_bounds("reply-0").expect("reply");
	let first = line.origin + gpui::point(gpui::px(2.), gpui::px(8.));
	let second = first + gpui::point(gpui::px(34.), gpui::px(0.));

	visual.simulate_mouse_move(first, None, Default::default());

	settle(visual, HOVER_OPEN_DELAY);

	let before = visual.debug_bounds("hover-hint-surface").expect("first host");

	visual.simulate_mouse_move(second, None, Default::default());

	settle(visual, HOVER_OPEN_DELAY / 2);

	assert!(visual.debug_bounds("hover-hint-surface").is_none());

	settle(visual, HOVER_OPEN_DELAY / 2);

	let after = visual.debug_bounds("hover-hint-surface").expect("second host");

	assert!(after.size.width > before.size.width);

	visual.simulate_event(MouseExitEvent {
		position: gpui::point(gpui::px(-1.), gpui::px(-1.)),
		..Default::default()
	});

	settle(visual, HOVER_OPEN_DELAY);

	assert!(visual.debug_bounds("hover-hint-surface").is_none());
	assert!(visual.opened_url().is_none());
}
