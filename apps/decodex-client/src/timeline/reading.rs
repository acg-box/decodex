//! A window remembers how a conversation was being read. Codex still supplies
//! each page on return. No messages or command output are stored here.
use super::{Client, Key, Row};
use decodex_protocol::EntityId;
use nsh_core::prelude::{ElementRef, List, Memo, Signal, effect, px, signal, watch_scroll};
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
	offset: Option<f32>,
}

struct Anchor {
	first: Key,
	index: usize,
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

	// NSH can deliver a new visible range after the scroll that caused it.
	// Read the key only when that range changes, even after a single jump.
	fn remember_row(&self, rows: Memo<Vec<Rc<Row>>>, visible: Option<(usize, usize)>) {
		let Some(state) = &self.0 else { return };
		state.borrow_mut().anchor = visible.and_then(|(index, _)| {
			rows.with_untracked(|rows| Some(Anchor { first: rows.get(index)?.key.clone(), index }))
		});
	}

	fn remember_offset(&self, offset: f32, distance: f32) {
		if let Some(state) = &self.0 {
			state.borrow_mut().offset = (distance > 24.).then_some(offset);
		}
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
		let position = self.clone();
		// NSH reports the offset, viewport and content size together. Expanding a
		// command or opening a pane can change the distance without a scroll.
		watch_scroll(
			move || target.node(),
			move |scroll| {
				if scroll.size.height.0 <= 0. {
					return;
				}
				let distance =
					scroll.content_size.height.0 - scroll.size.height.0 - scroll.offset.y.0;
				away.set(distance > 48.);
				// The initial row is in place. Restore the position within it once.
				if let Some(offset) = restore.take() {
					target.scroll_to_offset(px(offset), false);
					return;
				}
				position.remember_offset(scroll.offset.y.0, distance);
			},
		);
		list.on_viewable_items_change(move |items: &nsh_core::element::ViewableItems| {
			self.remember_row(rows, items.viewable);
			visible.set(items.viewable)
		})
	}

	fn resume(&self, rows: Memo<Vec<Rc<Row>>>) -> Option<(usize, Option<f32>)> {
		let state = self.0.as_ref()?.borrow();
		let offset = state.offset?;
		let anchor = state.anchor.as_ref()?;
		let index =
			rows.with_untracked(|items| items.iter().position(|row| row.key == anchor.first))?;
		// When the page changed, let NSH locate the same row. The old absolute
		// offset is useful only if this row is still at the same index.
		Some((index, (index == anchor.index).then_some(offset)))
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use nsh_core::prelude::computed;

	#[test]
	fn expanding_a_command_can_reveal_the_jump_button_without_scrolling() {
		use nsh_core::{ApproxTextEngine, Core, MountItem, element::Root, prelude::*};
		struct Reader;
		impl Component for Reader {
			type Event = NoEvent;
			type Props = ();

			fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
				let away = signal(false);
				let target = element_ref();
				let expanded = signal(false);
				let list = list(1usize, move |_| {
					view().h(move || px(if expanded.get() { 640. } else { 60. }))
				})
				.on_press(move || expanded.update(|v| *v = !*v))
				.label("Conversation")
				.flex_1()
				.element_ref(&target);
				view()
					.flex_1()
					.child(Reading::default().attach(
						list,
						computed(Vec::new),
						target,
						signal(None),
						away,
					))
					.child(text(move || if away.get() { "Jump" } else { "Latest" }))
			}
		}
		let mut core = Core::new(ApproxTextEngine, size(px(480.), px(400.)));
		core.mount_root(&Root::new::<Reader>(|| ()));
		let first = core.commit().expect("conversation");
		let list = first
			.items
			.iter()
			.find_map(|m| match m {
				MountItem::ViewProps { id, props }
					if props.accessibility.label.as_deref() == Some("Conversation") =>
					Some(*id),
				_ => None,
			})
			.unwrap();
		for title in ["Jump", "Latest"] {
			assert!(core.component_event(list, EventKind::Press, &EventPayload::None));
			let batch = core.commit().expect("new content size");
			assert!(
				batch
					.items
					.iter()
					.any(|item| matches!(item,MountItem::Text{text,..} if text.text==title))
			);
		}
	}

	#[test]
	fn a_single_scroll_jump_remembers_the_new_first_row_and_offset() {
		use nsh_core::{
			ApproxTextEngine, Core, MountItem,
			element::{JsEvent, Root},
			prelude::*,
		};
		thread_local! { static READING: Reading = Reading(Some(Rc::default())); }

		struct Reader;
		impl Component for Reader {
			type Event = NoEvent;
			type Props = ();

			fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
				let target = element_ref();
				let reading = READING.with(Clone::clone);
				let rows = computed(|| {
					(0..30)
						.map(|id| {
							Rc::new(Row {
								key: Key::Local(id),
								body: super::super::Body::Steps(Vec::new()),
								compact: false,
							})
						})
						.collect::<Vec<_>>()
				});
				let list = list(30usize, |_| view().h(px(80.)))
					.flex_1()
					.estimated_item_size(px(80.))
					.element_ref(&target)
					.label("Conversation");
				view().flex_1().child(reading.attach(
					list,
					rows,
					target,
					signal(None),
					signal(false),
				))
			}
		}
		let mut core = Core::new(ApproxTextEngine, size(px(480.), px(400.)));
		core.mount_root(&Root::new::<Reader>(|| ()));
		let mut list = None;
		for jump in [None, Some(415.)] {
			if let Some(offset) = jump {
				core.set_scroll_offset(list.unwrap(), point(px(0.), px(offset)), u32::MAX);
			}
			if let Some(batch) = core.commit() {
				for item in batch.items {
					if let MountItem::ViewProps { id, props } = item
						&& props.accessibility.label.as_deref() == Some("Conversation")
					{
						list = Some(id);
					}
				}
			}
			let mut events = Vec::new();
			core.take_events(&mut events);
			for event in events {
				if let JsEvent::Event(id, EventKind::ViewableItemsChange, payload) = event {
					core.component_event(id, EventKind::ViewableItemsChange, &payload);
				}
			}
		}
		let list = list.unwrap();
		assert_eq!(core.list_scroll_position(list).unwrap().index, 5);
		READING.with(|reading| {
			let state = reading.0.as_ref().unwrap().borrow();
			let anchor = state.anchor.as_ref().expect("reading anchor");
			assert_eq!((anchor.index, state.offset), (5, Some(415.)));
			assert_eq!(anchor.first, Key::Local(5));
		});
	}

	#[test]
	fn return_to_the_same_row_without_replaying_a_stale_offset() {
		crate::client::tests::run(|_| {
			let row = |key| {
				Rc::new(Row { key, body: super::super::Body::Steps(Vec::new()), compact: false })
			};
			let items = signal(vec![row(Key::Local(2)), row(Key::Local(3))]);
			let rows = computed(move || items.get());
			let reading = Reading(Some(Rc::default()));
			reading.remember_offset(230.5, 60.);
			reading.remember_row(rows, Some((1, 1)));
			assert_eq!(reading.resume(rows), Some((1, Some(230.5))));
			items.update(|list| list.insert(0, row(Key::Local(1))));
			assert_eq!(reading.resume(rows), Some((2, None)));
			items.update(|list| list.truncate(1));
			assert_eq!(reading.resume(rows), None);
			reading.remember_row(rows, Some((0, 0)));
			assert_eq!(reading.resume(rows), Some((0, Some(230.5))));
			reading.remember_offset(230.5, 24.);
			assert_eq!(reading.resume(rows), None);
		});
	}
}
