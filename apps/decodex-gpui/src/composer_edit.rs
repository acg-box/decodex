//! Undo and redo for the conversation draft.
use std::time::{Duration, Instant};

use crate::composer_input::{
	self, ComposerInput, Context, DeleteToEndOfParagraph, InsertNewlineBeforeCaret, InsertTab,
	PasteDeletedText, Range, Redo, Transpose, Undo, Window,
};
use decodex_protocol::PromptDraft;

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum EditGroup {
	Typing,
	Backspace,
	Delete,
	Kill,
}

pub(super) enum Edit {
	Replace,
	Group(EditGroup),
	Marked(Option<Range<usize>>),
}

#[derive(Clone)]
pub(super) struct Snapshot {
	content: String,
	native_part: Option<PromptDraft>,
	bytes: usize,
	selection: Range<usize>,
	reversed: bool,
	after_wrap: bool,
}
impl ComposerInput {
	fn snapshot(&self) -> Snapshot {
		Snapshot {
			content: self.content.clone(),
			native_part: self.native_part.clone(),
			bytes: self.content.len()
				+ self.native_part.as_ref().map_or(0, |part| part.parts()[0].to_string().len()),
			selection: self.selected_range.clone(),
			reversed: self.selection_reversed,
			after_wrap: self.caret_after_wrap,
		}
	}

	pub(super) fn checkpoint(&mut self, edit: &Edit) {
		if self.marked_range.is_some() {
			self.edit_group = None;

			return;
		}

		let previous = self.edit_group.take();

		if let Edit::Group(kind) = edit {
			let now = Instant::now();

			self.edit_group = Some((*kind, now));

			if previous.is_some_and(|(previous_kind, at)| {
				previous_kind == *kind && now.duration_since(at) <= Duration::from_secs(1)
			}) {
				return;
			}
		}

		if self.undo.len() >= 100 {
			self.undo.remove(0);
		}

		self.undo.push(self.snapshot());
		self.redo.clear();

		// Large restored inputs must not turn 100 undo entries into gigabytes.
		let mut bytes: usize = self.undo.iter().map(|snapshot| snapshot.bytes).sum();

		while bytes > 16 * 1_024 * 1_024 && self.undo.len() > 1 {
			bytes -= self.undo.remove(0).bytes;
		}
	}

	fn restore(&mut self, snapshot: Snapshot, cx: &mut Context<Self>) {
		self.content = snapshot.content;
		self.native_part = snapshot.native_part;
		self.selected_range = snapshot.selection;
		self.marked_range = None;
		self.selection_reversed = snapshot.reversed;
		self.caret_after_wrap = snapshot.after_wrap;
		self.edit_group = None;
		self.last_layout = None;

		self.changed(cx);
	}

	pub(super) fn undo(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
		if let Some(snapshot) = self.undo.pop() {
			self.redo.push(self.snapshot());
			self.restore(snapshot, cx);
		}
	}

	pub(super) fn redo(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<Self>) {
		if let Some(snapshot) = self.redo.pop() {
			self.undo.push(self.snapshot());
			self.restore(snapshot, cx);
		}
	}

	pub(super) fn delete_to_end_of_paragraph(
		&mut self,
		_: &DeleteToEndOfParagraph,
		_: &mut Window,
		cx: &mut Context<Self>,
	) {
		let mut range = self.replacement_range(None);

		if range.is_empty() {
			let remaining = &self.content[range.start..];

			range.end += match remaining.find('\n') {
				Some(0) => 1,
				Some(end) => end,
				None => remaining.len(),
			};
		}
		if range.is_empty() {
			return;
		}

		let copy =
			(!self.secret && !self.is_composing()).then(|| self.content[range.clone()].to_owned());
		let append = self.edit_group.is_some_and(|(kind, at)| {
			kind == EditGroup::Kill && at.elapsed() <= Duration::from_secs(1)
		});

		if self.replace_bytes(range, "", Edit::Group(EditGroup::Kill), cx)
			&& let Some(copy) = copy
		{
			if !append {
				self.deleted_text.clear();
			}

			self.deleted_text.push_str(&copy);
		}
	}

	pub(super) fn paste_deleted_text(
		&mut self,
		_: &PasteDeletedText,
		_: &mut Window,
		cx: &mut Context<Self>,
	) {
		if !self.secret && !self.deleted_text.is_empty() {
			let text = self.deleted_text.clone();

			self.replace_bytes(self.replacement_range(None), &text, Edit::Replace, cx);
		}
	}

	pub(super) fn transpose(&mut self, _: &Transpose, _: &mut Window, cx: &mut Context<Self>) {
		if !self.selected_range.is_empty() || self.is_composing() {
			return;
		}

		let cursor = self.cursor_offset();
		let (middle, end) =
			if cursor == self.content.len() || self.content[cursor..].starts_with('\n') {
				(composer_input::previous_boundary(&self.content, cursor), cursor)
			} else {
				(cursor, composer_input::next_boundary(&self.content, cursor))
			};
		let start = composer_input::previous_boundary(&self.content, middle);

		if start < middle {
			let replacement =
				format!("{}{}", &self.content[middle..end], &self.content[start..middle]);

			self.replace_bytes(start..end, &replacement, Edit::Replace, cx);
		}
	}

	pub(super) fn insert_newline_before_caret(
		&mut self,
		_: &InsertNewlineBeforeCaret,
		_: &mut Window,
		cx: &mut Context<Self>,
	) {
		if self.appearance.multiline() {
			let range = self.replacement_range(None);
			let start = range.start;

			if self.replace_bytes(range, "\n", Edit::Replace, cx) {
				self.move_to(start, cx);
			}
		}
	}

	pub(super) fn insert_tab(&mut self, _: &InsertTab, _: &mut Window, cx: &mut Context<Self>) {
		if self.appearance.multiline() {
			self.replace_bytes(self.replacement_range(None), "\t", Edit::Replace, cx);
		}
	}
}
