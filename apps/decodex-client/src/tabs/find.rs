//! The timeline owns row matching and scrolling. The editor stays mounted while results change.
use decodex_protocol::ConversationSearchOptions;
use nsh_base::{MenuButtonItem, menu_button};
use nsh_core::{
	element::input,
	prelude::{
		AccessibilityRole, Accessible, ComponentBuilder, Element, Hsla, Interactive, IntoElement,
		KeyEvent, ParentElement, SharedString, Signal, Styled, cleanup, computed, deg, dynamic,
		effect, element_ref, global, next_frame, px, rgb, rgba, spawn, text, untracked, view, when,
	},
};

use super::{Client, Target, caption, control, icon, ink, muted, visible};

#[derive(Clone, Default)]
struct Find {
	target: Option<Target>,
	text: String,
	count: usize,
	index: usize,
	focus: u64,
	options: ConversationSearchOptions,
}

impl Find {
	fn step(&mut self, previous: bool) {
		if self.count == 0 {
			return;
		}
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
			"No matches".into()
		} else {
			format!("{} of {}", self.index + 1, self.count)
		}
	}
}

fn selection(client: Client) -> Option<Target> {
	let selected = client.selected.get()?;
	Target::of(visible(client.snapshot.get()?.as_ref(), &selected)?)
}

pub(crate) fn open(client: Client) {
	if let Some(target) = selection(client) {
		global::<Find>().update(|state| {
			if state.target.as_ref() != Some(&target) {
				*state = Find::default();
			}
			state.target = Some(target);
			state.focus = state.focus.wrapping_add(1);
		});
	}
}

pub(super) fn active(client: Client) -> bool {
	global::<Find>().with(|state| state.target.is_some() && state.target == selection(client))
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

pub(crate) fn set_count(client: Client, count: usize) {
	let state = global::<Find>();
	if untracked(|| active(client)) && state.with_untracked(|find| find.count != count) {
		state.update(|find| {
			find.count = count;
			find.index = find.index.min(count.saturating_sub(1));
		});
	}
}

pub(crate) fn step(client: Client, previous: bool) {
	if active(client) {
		global::<Find>().update(|find| find.step(previous));
	}
}

fn options_menu(state: Signal<Find>) -> impl IntoElement {
	menu_button()
		.test_id("find-options")
		.accessibility_label("Find options")
		.size(px(24.))
		.flex_none()
		.items_center()
		.justify_center()
		.rounded(px(6.))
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
				find.index = 0;
			})
		})
		.child(icon("settings", 14., muted()))
}

fn editor(state: Signal<Find>) -> impl IntoElement {
	let field = element_ref();
	let focus = computed(move || state.with(|f| f.focus));
	effect(move || {
		focus.get();
		spawn(async move {
			next_frame().await;
			field.focus();
			field.select_all();
		});
	});
	input()
		.element_ref(&field)
		.test_id("conversation-find-input")
		.label("Find in conversation")
		.placeholder("Find in conversation")
		.placeholder_color(Hsla::from(rgb(muted())))
		.auto_correct(false)
		.text_size(px(12.5))
		.text_color(rgb(ink()))
		.line_height(px(18.))
		.flex_1()
		.min_w_0()
		.h(px(26.))
		.value(move || state.with(|f| f.text.clone()))
		.on_change(move |text: &str| {
			state.update(|find| {
				find.text = text.into();
				find.index = 0;
			})
		})
}

pub(super) fn panel(client: Client) -> impl IntoElement {
	let state = global::<Find>();
	let owner = computed(move || selection(client));
	effect(move || {
		let work = owner.get();
		if state.with_untracked(|s| s.target.is_some() && s.target != work) {
			state.set(Find::default());
		}
	});
	cleanup(move || state.set(Find::default()));
	let showing = computed(move || active(client));
	when(
		move || showing.get(),
		move || {
			let can_step = move || state.with(|f| f.count != 0);
			let nav = move |previous| {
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
						muted(),
					)))
			};
			let row = view()
				.flex_row()
				.items_center()
				.w_full()
				.gap(px(4.))
				.on_key_down(move |e: &KeyEvent| match e.key.as_str() {
					"Escape" => state.set(Find::default()),
					"Enter" => step(client, e.modifiers.shift),
					_ => {},
				})
				.child(
					view()
						.flex_row()
						.items_center()
						.flex_1()
						.min_w_0()
						.h(px(32.))
						.pl(px(9.))
						.pr(px(4.))
						.gap(px(4.))
						.rounded(px(8.))
						.border(px(1.))
						.border_color(rgba(0x7b839849))
						.bg(rgba(0x828fa411))
						.focus_within(|v| v.border_color(rgba(0x6699ddaa)))
						.child(icon("activity-search", 14., muted()))
						.child(editor(state))
						.child(
							text(move || state.with(Find::status))
								.test_id("conversation-find-status")
								.role(AccessibilityRole::Status)
								.text_size(px(12.))
								.text_color(rgb(muted()))
								.max_w(px(104.))
								.truncate(),
						)
						.child(view().w(px(1.)).h(px(14.)).bg(rgba(0x7b839849)))
						.child(nav(true))
						.child(nav(false)),
				)
				.child(options_menu(state))
				.child(
					control("Close find")
						.test_id("find-close")
						.size(px(24.))
						.flex_none()
						.on_press(move || state.set(Find::default()))
						.child(icon("close", 12., muted())),
				);
			view().w_full().flex_none().items_center().px(px(16.)).pt(px(6.)).pb(px(8.)).child(
				view()
					.test_id("conversation-find")
					.w_full()
					.max_w(px(880.))
					.gap(px(4.))
					.child(row)
					.child(dynamic(move || {
						let cursor =
							client.timeline.with(|pages| pages.first()?.next_cursor.clone())?;
						Some(
							control("Search earlier activity")
								.h(px(24.))
								.px(px(6.))
								.self_start()
								.child(caption("Search earlier activity", 11.5, muted()))
								.on_press(move || client.older(&cursor)),
						)
					})),
			)
		},
	)
}

#[cfg(test)]
mod tests {
	use super::Find;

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
	}
}
