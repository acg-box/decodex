//! A window remembers how a conversation was being read. Codex still supplies
//! each page on return. No messages or command output are stored here.
use super::{Client, Key, Row};
use decodex_protocol::EntityId;
use nsh_core::prelude::{
	ElementRef, List, Memo, ScrollEvent, Scrollable, Signal, effect, px, signal,
};
use std::{
	cell::{Cell, RefCell},
	collections::HashSet,
	rc::Rc,
};

pub(crate) struct Bookmark {
	account: EntityId,
	thread: String,
	state: Rc<RefCell<State>>,
}

#[derive(Default)]
struct State {
	open: HashSet<Key>,
	anchor: Option<Anchor>,
}

struct Anchor {
	first: Key,
	index: usize,
	offset: f32,
}

#[derive(Clone, Default)]
pub(super) struct Reading(Option<Rc<RefCell<State>>>);

impl Reading {
	pub fn open(client: Client, work: Option<&str>) -> Self {
		let Some(work) = work else { return Self::default() };
		let Some(account) = client.timeline_mode.get_untracked().account().cloned() else {
			return Self::default();
		};
		let Some(thread) =
			client.timeline.with_untracked(|pages| pages.last().map(|p| p.thread_id.clone()))
		else {
			return Self::default();
		};
		client.bookmarks.with(|saved| {
			let entry = saved.entry(work.to_owned()).or_insert_with(|| Bookmark {
				account: account.clone(),
				thread: thread.clone(),
				state: Rc::default(),
			});
			if entry.account != account || entry.thread != thread {
				*entry = Bookmark { account, thread, state: Rc::default() };
			}
			Self(Some(entry.state.clone()))
		})
	}

	pub fn expanded(&self) -> Signal<HashSet<Key>> {
		let Some(state) = self.0.clone() else { return signal(HashSet::new()) };
		let expanded = signal(state.borrow().open.clone());
		effect(move || state.borrow_mut().open = expanded.get());
		expanded
	}

	fn remember(
		&self,
		scroll: &ScrollEvent,
		rows: Memo<Vec<Rc<Row>>>,
		visible: Option<(usize, usize)>,
		away: bool,
	) {
		let Some(state) = &self.0 else { return };
		let mut state = state.borrow_mut();
		if !away {
			state.anchor = None;
			return;
		}
		let Some((index, _)) = visible else { return };
		let offset = scroll.offset.y.0;
		rows.with_untracked(|rows| {
			let Some(row) = rows.get(index) else { return };
			if let Some(anchor) = &mut state.anchor
				&& anchor.first == row.key
				&& anchor.index == index
			{
				anchor.offset = offset;
			} else {
				state.anchor = Some(Anchor { first: row.key.clone(), index, offset });
			}
		});
	}

	pub fn attach(
		self,
		list: List,
		rows: Memo<Vec<Rc<Row>>>,
		target: ElementRef,
		visible: Signal<Option<(usize, usize)>>,
		away: Signal<bool>,
	) -> List {
		let (list, offset) = match self.resume(rows) {
			Some((index, offset)) => (list.initial_scroll_index(index), offset),
			None => (list.initial_scroll_at_end(), None),
		};
		let restore = Cell::new(offset);
		list.on_viewable_items_change(move |items: &nsh_core::element::ViewableItems| {
			visible.set(items.viewable)
		})
		.on_scroll(move |scroll: &ScrollEvent| {
			let distance = scroll.content_size.height.0 - scroll.size.height.0 - scroll.offset.y.0;
			away.set(distance > 48.);
			// NSH resolves the initial row first. Apply the position within it
			// only after the list has measured its expanded content.
			if let Some(offset) = restore.take() {
				target.scroll_to_offset(px(offset), false);
			}
			self.remember(scroll, rows, visible.get_untracked(), distance > 24.);
		})
	}

	fn resume(&self, rows: Memo<Vec<Rc<Row>>>) -> Option<(usize, Option<f32>)> {
		let state = self.0.as_ref()?.borrow();
		let anchor = state.anchor.as_ref()?;
		let index =
			rows.with_untracked(|items| items.iter().position(|row| row.key == anchor.first))?;
		// When the page changed, let NSH locate the same row. The old absolute
		// offset is useful only if this row is still at the same index.
		Some((index, (index == anchor.index).then_some(anchor.offset)))
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use nsh_core::prelude::{computed, point};

	#[test]
	fn return_to_the_same_row_without_replaying_a_stale_offset() {
		crate::client::tests::run(|_| {
			let row = |key| {
				Rc::new(Row { key, body: super::super::Body::Steps(Vec::new()), compact: false })
			};
			let items = signal(vec![row(Key::Local(2)), row(Key::Local(3))]);
			let rows = computed(move || items.get());
			let reading = Reading(Some(Rc::default()));
			let scroll = ScrollEvent { offset: point(px(0.), px(230.5)), ..Default::default() };
			reading.remember(&scroll, rows, Some((1, 1)), true);
			assert_eq!(reading.resume(rows), Some((1, Some(230.5))));
			items.update(|list| list.insert(0, row(Key::Local(1))));
			assert_eq!(reading.resume(rows), Some((2, None)));
			items.update(|list| list.truncate(1));
			assert_eq!(reading.resume(rows), None);
			reading.remember(&scroll, rows, Some((0, 0)), true);
			assert_eq!(reading.resume(rows), Some((0, Some(230.5))));
			reading.remember(&scroll, rows, Some((0, 0)), false);
			assert_eq!(reading.resume(rows), None);
		});
	}
}
