//! Keyboard navigation for the button sections of mixed popovers. Leave text input,
//! sliders, tab order and popup dismissal to NSH.
use std::rc::Rc;

use nsh_core::prelude::{
	self, Element as _, ElementRef, Interactive as _, KeyOptions, RevealOptions, ScrollAlignment,
	Signal, Stored, View,
};

#[derive(Clone, Copy)]
pub(crate) struct OptionKeys {
	refs: Stored<Vec<Entry>>,
	focused: Signal<Option<usize>>,
	start: ElementRef,
}
impl OptionKeys {
	pub(crate) fn new(start: ElementRef) -> Self {
		let list =
			Self { refs: prelude::stored(Vec::new()), focused: prelude::signal(None), start };
		// A popover can be hosted in its own AppKit panel. Scope navigation to
		// focused options via NSH's key map, as a vertical toolbar does.
		// Keep bindings alive through a move. Return may already be queued behind Down.
		let active = prelude::computed(move || list.focused.get().is_some());

		prelude::effect(move || {
			if !active.get() {
				return;
			}

			for key in ["enter", "space"] {
				prelude::on_key_with(
					key,
					KeyOptions { for_focus: true, ..Default::default() },
					move |_| {
						let Some(at) = list.focused.get_untracked() else { return };
						let activate = list.refs.with(|items| items[at].activate.clone());

						activate();
					},
				);
			}
			for key in ["up", "down", "home", "end"] {
				prelude::on_key_with(
					key,
					KeyOptions { repeat: true, for_focus: true, ..Default::default() },
					move |_| list.step(key),
				);
			}
		});

		list
	}

	fn step(self, key: &str) {
		let Some(at) = self.focused.get_untracked() else { return };

		if let Some(index) = self.refs.with(|items| destination(key, at, items.len())) {
			self.focus_at(index);
		}
	}

	pub(crate) fn focus_at(self, index: usize) {
		if let Some(target) = self.refs.with(|items| items.get(index).map(|item| item.target)) {
			self.focused.set(Some(index));
			target.focus();
			target.reveal(
				RevealOptions::default().vertical(ScrollAlignment::Nearest).animated(false),
			);
		}
	}

	pub(crate) fn focused(self) -> Option<usize> {
		self.focused.get()
	}

	pub(crate) fn attach(self, button: View, initial: bool, action: impl Fn() + 'static) -> View {
		let activate = Rc::new(action);
		let target = if initial { self.start } else { prelude::element_ref() };
		let index = self.refs.with(|items| {
			items.push(Entry { target, activate: activate.clone() });

			items.len() - 1
		});

		button
			.focus_visible(crate::overlay::focus_choice)
			.element_ref(&target)
			.on_press(move || activate())
			.on_focus(move || self.focused.set(Some(index)))
			.on_blur(move || {
				if self.focused.get_untracked() == Some(index) {
					self.focused.set(None)
				}
			})
	}
}

struct Entry {
	target: ElementRef,
	activate: Rc<dyn Fn()>,
}

fn destination(key: &str, at: usize, count: usize) -> Option<usize> {
	if at >= count {
		return None;
	}

	match key {
		"down" => Some((at + 1) % count),
		"up" => Some(if at == 0 { count - 1 } else { at - 1 }),
		"home" => Some(0),
		"end" => Some(count - 1),
		_ => None,
	}
}

#[cfg(test)]
mod tests {
	use crate::option_keys;

	#[test]
	fn arrow_keys_wrap_within_enabled_choices() {
		assert_eq!(option_keys::destination("up", 0, 4), Some(3));
		assert_eq!(option_keys::destination("down", 3, 4), Some(0));
		assert_eq!(option_keys::destination("down", 1, 4), Some(2));
		assert_eq!(option_keys::destination("up", 0, 0), None);
		assert_eq!(option_keys::destination("left", 1, 4), None);
		assert_eq!(option_keys::destination("enter", 1, 4), None);
	}
}
