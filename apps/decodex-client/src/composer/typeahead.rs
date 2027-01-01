//! Native editing events can already be queued when a search shortcut fires.
//! Until the editor blurs, those edits belong to the new search field.
use nsh_core::{
	element,
	prelude::{self, ElementRef},
	text_edit,
};

use crate::{
	composer::{Client, Selection, Signal, State},
	tabs::find,
};

impl State {
	pub(crate) fn selection(self) -> Selection {
		self.selections.with(|saved| saved.get(&self.active.get()).copied().unwrap_or_default())
	}

	pub(crate) fn begin_search(self) {
		if self.focused.get_untracked() && !self.composing.get_untracked() {
			self.search_selection.replace(Some(self.selection()));
		}
	}
}

#[derive(Clone, Copy)]
pub(super) struct Handoff {
	client: Client,
	editor: ElementRef,
	native: Signal<Option<String>>,
}
impl Handoff {
	pub fn new(client: Client, editor: ElementRef) -> Self {
		let state = client.composer;

		prelude::effect(move || {
			if !state.focused.get() {
				state.search_selection.replace(None);
			}
		});

		prelude::cleanup(move || {
			state.focused.try_set(false);

			state.search_selection.try_with(|pending| *pending = None);
		});

		Self { client, editor, native: prelude::signal(None) }
	}

	pub fn displayed(self) -> String {
		self.native.get().unwrap_or_else(|| self.client.draft.get())
	}

	pub fn change(self, value: &str) {
		let client = self.client;
		let state = client.composer;
		let palette = client.search.get_untracked();

		if let Some(selection) = state.search_selection.get()
			&& (palette || find::active(client))
		{
			// ChangeText carries the full editor contents, not the last key.
			// Replace the query from the original selection, never append successive snapshots.
			client.draft.with_untracked(|draft| {
				if let Some(query) = inserted(draft, value, selection) {
					if palette {
						client.search_query.set(query.into());
					} else {
						find::edit(query);
					}
				}
			});

			// The controlled editor must first acknowledge the native edit, then
			// restore the actual draft. No transient value reaches autosave.
			let first = self.native.with_untracked(Option::is_none);

			self.native.set(Some(value.to_owned()));

			if first {
				element::after_render(move || {
					if self.native.try_set(None) {
						self.editor.set_selection(selection.start, selection.end);
					}
				});
			}

			return;
		}

		state.armed.set(None);
		client.draft.set(value.into());
	}
}

/// Before the draft write completes, AppKit can report another full value that
/// still includes the submitted text. Only the inserted portion belongs to the
/// next editor. A replacement we cannot identify stays intact.
pub(crate) fn after_submit(sent: &str, value: &str, selection: Selection) -> String {
	if value == sent {
		String::new()
	} else {
		inserted(sent, value, selection).unwrap_or(value).to_owned()
	}
}

fn inserted<'a>(draft: &str, value: &'a str, selection: Selection) -> Option<&'a str> {
	let left = text_edit::utf16_to_byte(draft, selection.start);
	let right = text_edit::utf16_to_byte(draft, selection.end);

	value
		.strip_prefix(&draft[..left])
		.and_then(|s| s.strip_suffix(&draft[right..]))
		.or_else(|| value.strip_prefix(draft))
}

#[cfg(test)]
mod tests {
	use crate::composer::typeahead::{self, Selection};

	#[test]
	fn typing_after_return_keeps_only_the_next_draft_even_before_the_first_paint() {
		let sent = "Compare tides on Friday and Saturday.";
		let next = "Ask about the next survey.";

		assert_eq!(
			typeahead::after_submit(sent, &format!("{sent}{next}"), Selection::default()),
			next
		);
		assert_eq!(
			typeahead::after_submit("潮汐🌊图", "潮汐新的一行图", Selection { start: 2, end: 4 }),
			"新的一行"
		);
		assert_eq!(
			typeahead::after_submit(sent, "A replacement", Selection::default()),
			"A replacement"
		);
		assert_eq!(typeahead::after_submit(sent, sent, Selection::default()), "");
		assert_eq!(typeahead::after_submit("same", "samesame", Selection::default()), "same");
	}

	#[test]
	fn keep_the_draft_out_of_search_even_when_the_caret_notification_is_late() {
		let end = Selection { start: 6, end: 6 };

		assert_eq!(typeahead::inserted("draft ", "draft 路线", end), Some("路线"));
		assert_eq!(typeahead::inserted("draft ", "draft 路线", Selection::default()), Some("路线"));
		assert_eq!(typeahead::inserted("draft ", "different", end), None);
		assert_eq!(typeahead::inserted("draft ", "draft ", end), Some(""));
		assert_eq!(
			typeahead::inserted("同🌊文", "同潮文", Selection { start: 1, end: 3 }),
			Some("潮")
		);
	}
}
