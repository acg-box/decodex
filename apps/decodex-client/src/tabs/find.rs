//! The timeline owns row matching and scrolling. The editor stays mounted while results change.
mod search;

use std::rc::Rc;

use decodex_protocol::{ConversationMatch, ConversationSearchOptions};
use nsh_base::{MenuButtonItem, menu_button};
use nsh_core::{
	element::input,
	prelude::{
		AccessibilityRole, Accessible, ComponentBuilder, Composition, Element, Hsla, Interactive,
		IntoElement, KeyOptions, ParentElement, SharedString, Signal, Styled, cleanup, computed,
		deg, dynamic, effect, element_ref, global, on_key_with, px, rgb, rgba, signal, text,
		untracked, view, when,
	},
};

use super::{Client, Target, caption, control, icon, ink, muted, visible};

#[derive(Clone, Default)]
struct Find {
	target: Option<Target>,
	text: String,
	count: usize,
	index: usize,
	jump: u64,
	focus: u64,
	select_query: bool,
	options: ConversationSearchOptions,
	messages: search::Messages,
	initial: Option<Rc<ConversationMatch>>,
}

impl Find {
	fn restart(&mut self) {
		self.initial = None;
		self.index = 0;
		self.count = 0;
		self.messages = search::Messages::default();
	}

	fn step(&mut self, previous: bool) {
		if self.count == 0 {
			return;
		}
		self.initial = None;
		self.jump = self.jump.wrapping_add(1);
		self.index = if previous {
			self.index.checked_sub(1).unwrap_or(self.count - 1)
		} else {
			(self.index + 1) % self.count
		};
	}

	fn status(&self) -> String {
		if self.text.trim().is_empty() {
			String::new()
		} else if self.count == 0 {
			if self.messages.loading {
				"Searching…"
			} else if self.messages.cursor.is_some() {
				"No matches yet"
			} else if self.messages.failed {
				"No local matches"
			} else {
				"No matches"
			}
			.into()
		} else {
			let suffix = if self.messages.cursor.is_some() { "+" } else { "" };
			format!("{} of {}{suffix}", self.index + 1, self.count)
		}
	}
}

fn selection(client: Client) -> Option<Target> {
	if client.browser.reading() {
		let (id, thread) = client.browser.archived_thread()?;
		return Some(Target {
			work: decodex_protocol::EntityId::new(id).ok()?,
			thread: decodex_protocol::WireText::new(thread).ok()?,
		});
	}
	let selected = client.selected.get()?;
	Target::of(visible(client.snapshot.get()?.as_ref(), &selected)?)
}

fn conversation_active(client: Client) -> bool {
	!client.search.get()
		&& !client.browser.is_browsing()
		&& client.section.get() == crate::Section::Chat
}

pub(crate) fn available(client: Client) -> bool {
	!client.search.get()
		&& (client.browser.searchable()
			|| (conversation_active(client) && selection(client).is_some()))
}

pub(crate) fn open(client: Client) {
	if client.search.get() {
		return;
	}
	if client.browser.searchable() {
		client.browser.focus_search();
		return;
	}
	if conversation_active(client)
		&& let Some(target) = selection(client)
	{
		client.composer.begin_search();
		global::<Find>().update(|state| {
			if state.target.as_ref() != Some(&target) {
				*state = Find::default();
			}
			state.target = Some(target);
			state.focus = state.focus.wrapping_add(1);
			state.select_query = !state.text.is_empty();
		});
	}
}

/// A palette excerpt identifies one specific message. An earlier command output can
/// also contain the query, so hand the exact native key to the timeline.
pub(crate) fn open_match(client: Client, term: &str, hit: Rc<ConversationMatch>) {
	let Some(target) = selection(client) else { return };
	if !conversation_active(client) || target.thread.as_str() != hit.thread_id.as_str() {
		return;
	}
	client.composer.begin_search();
	global::<Find>().update(|state| {
		*state = Find {
			target: Some(target),
			text: term.to_owned(),
			focus: state.focus.wrapping_add(1),
			jump: state.jump.wrapping_add(1),
			initial: Some(hit),
			messages: state.messages.reopen(),
			..Find::default()
		};
	});
}

pub(crate) fn initial(client: Client) -> Option<Rc<ConversationMatch>> {
	if active(client) { global::<Find>().with(|s| s.initial.clone()) } else { None }
}

pub(crate) fn active(client: Client) -> bool {
	global::<Find>().with(|state| state.target.is_some() && state.target == selection(client))
}

pub(crate) fn edit(text: &str) {
	global::<Find>().update(|find| {
		if find.text.trim() != text.trim() {
			find.restart();
		}
		find.text = text.into();
		find.select_query = false;
	});
}

pub(crate) fn query(client: Client) -> String {
	if !active(client) {
		return String::new();
	}
	global::<Find>().with(|state| state.text.trim().to_owned())
}

pub(crate) fn options(client: Client) -> ConversationSearchOptions {
	if active(client) {
		global::<Find>().with(|state| state.options)
	} else {
		ConversationSearchOptions::default()
	}
}

pub(crate) fn index(client: Client) -> usize {
	if active(client) { global::<Find>().with(|state| state.index) } else { 0 }
}

/// Recenter even when Next wraps to the only match.
pub(crate) fn jump(client: Client) -> u64 {
	if active(client) { global::<Find>().with(|state| state.jump) } else { 0 }
}

pub(crate) fn messages(client: Client) -> Vec<Rc<ConversationMatch>> {
	if active(client) { global::<Find>().with(|s| s.messages.data.clone()) } else { vec![] }
}

pub(crate) fn set_count(client: Client, count: usize, selected: Option<usize>) {
	let state = global::<Find>();
	if untracked(|| active(client))
		&& state
			.with_untracked(|find| find.count != count || selected.is_some_and(|i| i != find.index))
	{
		state.update(|find| {
			find.count = count;
			find.index = selected.unwrap_or(find.index).min(count.saturating_sub(1));
		});
	}
}

pub(crate) fn step(client: Client, previous: bool) {
	if conversation_active(client) && active(client) {
		global::<Find>().update(|find| find.step(previous));
	}
}

fn options_menu(state: Signal<Find>) -> impl IntoElement {
	menu_button()
		.test_id("find-options")
		.accessibility_label("Find options")
		.w(px(20.))
		.h(px(24.))
		.flex_none()
		.items_center()
		.justify_center()
		.rounded(px(5.))
		.bg(move || {
			if state.with(|s| s.options.case_sensitive || s.options.whole_word) {
				rgba(crate::settings::accent_fill(0x24))
			} else {
				rgba(0)
			}
		})
		.cursor_pointer()
		.hover(|v| v.bg(super::hover()))
		.focus_visible(|v| v.bg(super::hover()))
		.items(move || {
			state.with(|s| {
				vec![
					MenuButtonItem::new("case", "Match case").checked(s.options.case_sensitive),
					MenuButtonItem::new("word", "Whole words").checked(s.options.whole_word),
				]
			})
		})
		.on_select(move |id: &SharedString| {
			state.update(|find| {
				match id.as_ref() {
					"case" => find.options.case_sensitive = !find.options.case_sensitive,
					"word" => find.options.whole_word = !find.options.whole_word,
					_ => return,
				}
				find.restart();
			})
		})
		.child(dynamic(move || {
			let active = state.with(|s| s.options.case_sensitive || s.options.whole_word);
			icon("settings", 14., if active { crate::settings::accent() } else { muted() })
		}))
}

pub(crate) fn dismiss(client: Client) {
	close(client, global::<Find>());
}

fn close(client: Client, state: Signal<Find>) {
	state.set(Find::default());
	if !client.browser.reading() && conversation_active(client) {
		client.composer.focus();
	}
}

fn editor(client: Client, state: Signal<Find>) -> impl IntoElement {
	let field = element_ref();
	let focused = signal(false);
	let composing = signal(false);
	// NSTextView handles Return and Escape before they bubble to the row. Bind only
	// while Find owns the editor. Leave candidate confirmation to the input method.
	effect(move || {
		if focused.get() && !composing.get() && state.with(|f| f.target.is_some()) {
			let options = || KeyOptions {
				when: nsh_core::keymap::When::Always,
				for_focus: true,
				..Default::default()
			};
			for (key, previous) in [("enter", false), ("shift+enter", true)] {
				on_key_with(key, options(), move |_| state.update(|s| s.step(previous)));
			}
			on_key_with("escape", options(), move |_| close(client, state));
		}
	});
	let focus = computed(move || state.with(|f| f.focus));
	effect(move || {
		focus.get();
		if state.with_untracked(|s| s.target.is_none()) {
			field.blur();
			return;
		}
		// NSH dispatches these with the first mount batch. Waiting for a draw lets
		// type-ahead continue into the composer behind the find bar.
		nsh_core::element::after_render(move || {
			field.focus();
			// Select a previous match on repeat Find. Never select characters
			// that arrived while this editor was taking focus.
			if state.with_untracked(|find| find.select_query) {
				field.select_all();
			}
		});
	});
	input()
		.element_ref(&field)
		.test_id("conversation-find-input")
		.label("Find in conversation")
		.placeholder("Find in conversation")
		.placeholder_color(Hsla::from(rgb(muted())))
		.auto_correct(false)
		.on_focus(move || focused.set(true))
		.on_blur(move || focused.set(false))
		.on_composition_change(move |event: &Composition| composing.set(event.composing))
		.text_size(px(12.5))
		.text_color(|| rgb(ink()))
		.line_height(px(18.))
		.flex_1()
		.min_w_0()
		.h(px(26.))
		.value(move || state.with(|f| f.text.clone()))
		.on_change(edit)
}

fn navigation_button(client: Client, state: Signal<Find>, previous: bool) -> impl IntoElement {
	let can_step = move || state.with(|f| f.count != 0);

	control(if previous { "Previous match" } else { "Next match" })
		.test_id(if previous { "find-previous" } else { "find-next" })
		.size(px(24.))
		.flex_none()
		.disabled(move || !can_step())
		.opacity(move || if can_step() { 1. } else { 0.4_f32 })
		.on_press(move || step(client, previous))
		.child(view().rotate(deg(if previous { 180. } else { 0. })).child(icon(
			"chevron-down",
			12.,
			muted,
		)))
}

fn match_count(state: Signal<Find>) -> impl IntoElement {
	let can_step = move || state.with(|f| f.count != 0);
	text(move || state.with(Find::status))
		.test_id("conversation-find-status")
		.role(AccessibilityRole::Status)
		.text_size(px(12.))
		.text_color(move || rgb(if can_step() { ink() } else { muted() }))
		.rounded(px(5.))
		.px(px(4.))
		.bg(move || if can_step() { rgba(crate::settings::accent_fill(0x24)) } else { rgba(0) })
		.max_w(px(104.))
		.truncate()
}

pub(crate) fn panel(
	client: Client,
	load_earlier: impl Fn(String) + Copy + 'static,
) -> impl IntoElement {
	let state = global::<Find>();
	let owner = computed(move || selection(client));
	search::observe(client, state);
	effect(move || {
		let work = owner.get();
		if state.with_untracked(|s| s.target.is_some() && s.target != work) {
			state.set(Find::default());
		}
	});
	cleanup(move || state.set(Find::default()));
	let showing = computed(move || active(client));
	// Reserve the second row even if no older activity is available. A page response
	// must not move the editor or the currently highlighted result.
	let height =
		crate::motion::extent(move || if showing.get() { 78. } else { 0. }, super::REVEAL_MS);
	view().flex_none().w_full().h(move || px(height.get())).overflow_hidden().child(when(
		move || showing.get() || height.get() > 0.,
		move || {
			let row = view()
				.test_id("conversation-find-header")
				.flex_row()
				.items_center()
				.w_full()
				.gap(px(6.))
				.child(
					view()
						.flex_row()
						.items_center()
						.flex_1()
						.min_w_0()
						.h(px(32.))
						.pl(px(9.))
						.pr(px(4.))
						.gap(px(6.))
						.rounded(px(8.))
						.border(px(1.))
						.border_color(rgba((muted() << 8) | 0x42))
						.bg(rgba((ink() << 8) | 0x08))
						.focus_within(|v| v.border_color(rgba(crate::settings::accent_fill(0x9e))))
						.child(icon("activity-search", 14., muted))
						.child(editor(client, state))
						.child(
							view()
								.w(px(104.))
								.h(px(20.))
								.flex_none()
								.flex_row()
								.items_center()
								.justify_end()
								.child(match_count(state)),
						)
						.child(
							view().flex_none().w(px(1.)).h(px(14.)).bg(rgba((muted() << 8) | 0x42)),
						)
						.child(
							view()
								.flex_none()
								.flex_row()
								.child(navigation_button(client, state, true))
								.child(navigation_button(client, state, false)),
						),
				)
				.child(options_menu(state))
				.child(
					control("Close find")
						.test_id("find-close")
						.size(px(24.))
						.flex_none()
						.on_press(move || close(client, state))
						.child(icon("close", 12., muted)),
				);
			view()
				.w_full()
				.h(px(78.))
				.flex_none()
				.items_center()
				.px(px(16.))
				.pt(px(6.))
				.pb(px(8.))
				.child(
					view()
						.test_id("conversation-find")
						.w_full()
						.max_w(px(880.))
						.gap(px(4.))
						.child(row)
						.child(
							view()
								.h(px(28.))
								.flex_row()
								.items_center()
								.gap(px(8.))
								.child(dynamic(move || {
									let cursor = client
										.timeline
										.with(|pages| pages.first()?.next_cursor.clone())?;
									Some(
										control("Search earlier activity")
											.test_id("find-earlier")
											.h(px(24.))
											.px(px(6.))
											.self_start()
											.child(caption(
												"Search earlier activity",
												11.5,
												muted(),
											))
											.on_press(move || load_earlier(cursor.clone())),
									)
								}))
								.child(search::controls(state)),
						),
				)
		},
	))
}

#[cfg(test)]
mod tests {
	use super::Find;

	#[test]
	fn a_palette_hit_resets_old_find_options_and_releases_the_anchor_on_navigation() {
		use std::rc::Rc;

		use decodex_protocol::{ConversationMatch, ConversationSearchOptions, EntityId, WireText};
		use nsh_core::prelude::global;

		crate::client::tests::run(|client| {
			client.snapshot.set(Some(Rc::from(crate::client::tests::snapshot(&["notes"]))));
			client.open("notes".into());
			super::open(client);
			global::<Find>().update(|s| {
				s.options = ConversationSearchOptions { case_sensitive: true, whole_word: true };
				s.index = 2;
			});
			let hit = Rc::new(ConversationMatch {
				thread_id: EntityId::new("thread-notes").expect("thread"),
				turn_id: WireText::new("turn").expect("turn"),
				item_id: WireText::new("message").expect("message"),
				snippet: "潮汐观察记录".into(),
			});
			super::open_match(client, "观察记录", hit.clone());
			assert_eq!(super::query(client), "观察记录");
			assert!(super::options(client).is_default());
			assert_eq!(super::initial(client), Some(hit));
			super::set_count(client, 3, Some(1));
			super::step(client, false);
			assert_eq!(super::index(client), 2);
			assert!(super::initial(client).is_none());
		});
	}

	#[test]
	fn match_navigation_wraps_without_underflow() {
		let mut find = Find { text: "venue".into(), ..Find::default() };
		find.step(true);
		assert_eq!(find.status(), "No matches");
		find.count = 3;
		find.step(true);
		assert_eq!(find.status(), "3 of 3");
		find.step(false);
		assert_eq!(find.status(), "1 of 3");
		find.count = 1;
		let jump = find.jump;
		find.step(false);
		assert_eq!(find.status(), "1 of 1");
		assert_ne!(find.jump, jump);
	}
}
