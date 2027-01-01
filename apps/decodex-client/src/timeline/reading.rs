//! A window remembers how a conversation was being read. Codex still supplies
//! each page on return. No messages or command output are stored here.
use std::{
	cell::{Cell, RefCell},
	collections::HashSet,
	rc::Rc,
};

use nsh_core::{
	element::ViewableItems,
	prelude::{
		self, ElementRef, Interactive as _, List, ListLayout as _, Memo, Percentage, Point, Points,
		Scrollable as _, Signal, Spawned, WheelEvent,
	},
};

use crate::timeline::{Client, Key, Row, rail::Viewport};
use decodex_protocol::EntityId;

pub(crate) struct Bookmark {
	account: EntityId,
	thread: String,
	state: Rc<RefCell<State>>,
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
		let Some(state) = self.0.clone() else { return prelude::signal(HashSet::new()) };
		let expanded = prelude::signal(state.borrow().open.clone());

		prelude::effect(move || state.borrow_mut().open = expanded.get());

		expanded
	}

	fn remember(&self, rows: Memo<Vec<Rc<Row>>>, index: usize, offset: Points) {
		let Some(state) = &self.0 else { return };
		let mut state = state.borrow_mut();

		rows.with_untracked(|rows| {
			let Some(row) = rows.get(index) else { return };

			if let Some(anchor) = &mut state.anchor
				&& anchor.first == row.key
			{
				anchor.offset = offset;
			} else {
				state.anchor = Some(Anchor { first: row.key.clone(), offset });
			}
		});
	}

	pub fn attach(
		self,
		list: List,
		rows: Memo<Vec<Rc<Row>>>,
		target: ElementRef,
		viewport: Viewport,
		opening: Option<usize>,
	) -> List {
		// A direct message jump takes precedence over both the latest message and
		// the offset restored on the first scroll callback.
		let start = if opening.is_none() { self.resume(rows) } else { None };
		let list = match opening.or(start.map(|(index, _)| index)) {
			Some(index) => list.initial_scroll_index(index),
			None => list.initial_scroll_at_end(),
		};
		let restore = Cell::new(start);
		let pending = Cell::new(None::<Spawned<()>>);

		// The list estimates unseen rows again on each visit. Only the offset
		// within a stable row survives, even if the page has not changed.
		prelude::watch_scroll(
			move || target.node(),
			move |scroll| {
				if scroll.size.height.0 <= 0. {
					return;
				}

				let extent = (scroll.content_size.height.0 - scroll.size.height.0).max(0.);
				let distance = extent - scroll.offset.y.0;

				viewport.extent.set(extent);
				viewport.away.set(distance > 48.);

				let Some(state) = &self.0 else { return };

				if let Some((index, offset)) = restore.take() {
					target.scroll_to_index(index as u32, Percentage(0.), -offset, false);

					return;
				}
				if let Some(measurement) = pending.take() {
					measurement.cancel();
				}

				if distance <= 24. {
					state.borrow_mut().anchor = None;

					return;
				}

				let position = target.measure_scroll_position();
				let reading = self.clone();

				pending.set(Some(prelude::spawn(async move {
					if let Some(at) = position.await {
						reading.remember(rows, at.index as usize, at.offset);
					}
				})));
			},
		);

		list.scrollbar(false)
			.on_scroll_drag_start(move |_: &Point<Points>| viewport.chosen.set(None))
			.on_wheel(move |_: &WheelEvent| viewport.chosen.set(None))
			.on_viewable_items_change(move |items: &ViewableItems| {
				viewport.visible.set(items.viewable)
			})
	}

	fn resume(&self, rows: Memo<Vec<Rc<Row>>>) -> Option<(usize, Points)> {
		let state = self.0.as_ref()?.borrow();
		let anchor = state.anchor.as_ref()?;
		let index =
			rows.with_untracked(|items| items.iter().position(|row| row.key == anchor.first))?;

		Some((index, anchor.offset))
	}
}

#[derive(Default)]
struct State {
	open: HashSet<Key>,
	anchor: Option<Anchor>,
}

struct Anchor {
	first: Key,
	offset: Points,
}

#[cfg(test)]
mod tests {
	use nsh_core::{
		ApproxTextEngine, Core, MountItem,
		element::{Element, JsEvent, ListLayout, Root},
		prelude::{
			self, Accessible as _, Component, Environment, EventKind, EventPayload,
			Interactive as _, IntoElement, NoEvent, ParentElement as _, Scope, Styled as _, view,
		},
	};

	use crate::{
		client::tests,
		tabs::find,
		timeline::{
			Body, Item, Kind, Turn,
			reading::{Client, EntityId, Key, Rc, Reading, Row, Viewport},
		},
	};
	use decodex_protocol::{ConversationMatch, WireText};

	#[derive(Clone, PartialEq, nsh_core::prelude::Props)]
	struct ReaderProps {
		bookmarked: bool,
	}

	struct PaletteReader;
	impl Component for PaletteReader {
		type Event = NoEvent;
		type Props = ReaderProps;

		fn view(props: ReaderProps, _: Scope<NoEvent>) -> impl IntoElement {
			let client = Client::new();

			client.snapshot.set(Some(Rc::from(tests::snapshot(&["notes"]))));
			client.open("notes".into());

			let hit = Rc::new(ConversationMatch {
				thread_id: EntityId::new("thread-notes").unwrap(),
				turn_id: WireText::new("turn").unwrap(),
				item_id: WireText::new("reply").unwrap(),
				snippet: "潮汐观察记录".into(),
			});

			find::open_match(client, "观察记录", hit.clone());

			let rows = prelude::computed(move || {
				(0..100)
					.map(|id| {
						let (key, text) = if id == 7 {
							let turn = Turn { thread: "thread-notes".into(), turn: "turn".into() };

							(Key::Native(turn, "reply".into()), hit.snippet.as_str())
						} else {
							(Key::Local(id), "Other text")
						};
						let item = Item::new(key.clone(), Kind::Answer, text);

						Rc::new(Row { key, body: Body::Message(Rc::new(item)), compact: false })
					})
					.collect::<Vec<_>>()
			});
			let target = prelude::element_ref();
			let reading = Reading(Some(Rc::default()));

			if props.bookmarked {
				reading.remember(rows, 75, prelude::px(12.));
			}

			let (hit, _) = crate::timeline::find::selected(
				client,
				rows,
				reading.expanded(),
				target,
				prelude::computed(|| None),
			);

			assert_eq!(hit.opening, Some(7));

			let list = prelude::list(100_usize, move |_| view().h(prelude::px(60.)))
				.flex_1()
				.estimated_item_size(prelude::px(60.))
				.element_ref(&target)
				.label("Conversation")
				.on_press(move || find::step(client, false));

			view().flex_1().child(reading.attach(list, rows, target, Viewport::new(), hit.opening))
		}
	}

	struct ExpandingCommandFixture;
	impl Component for ExpandingCommandFixture {
		type Event = NoEvent;
		type Props = ();

		fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
			let viewport = Viewport::new();
			let away = viewport.away;
			let target = prelude::element_ref();
			let expanded = prelude::signal(false);
			let list = prelude::list(1_usize, move |_| {
				view().h(move || prelude::px(if expanded.get() { 640. } else { 60. }))
			})
			.on_press(move || expanded.update(|v| *v = !*v))
			.label("Conversation")
			.flex_1()
			.element_ref(&target);

			view()
				.flex_1()
				.child(Reading::default().attach(
					list,
					prelude::computed(Vec::new),
					target,
					viewport,
					None,
				))
				.child(prelude::text(move || if away.get() { "Jump" } else { "Latest" }))
		}
	}

	struct ReadingPositionFixture;
	impl Component for ReadingPositionFixture {
		type Event = NoEvent;
		type Props = ();

		fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
			thread_local! { static READING: Reading = Reading(Some(Rc::default())); }

			let target = prelude::element_ref();
			let reading = READING.with(Clone::clone);
			let rows = prelude::computed(|| {
				(0..300)
					.map(|id| {
						Rc::new(Row {
							key: Key::Local(id),
							body: super::super::Body::Steps(Vec::new()),
							compact: false,
						})
					})
					.collect::<Vec<_>>()
			});
			let list = prelude::list(300_usize, move |row| {
				view().h(move || prelude::px(if row.index().is_multiple_of(2) { 54. } else { 77. }))
			})
			.flex_1()
			.estimated_item_size(prelude::px(88.))
			.content_padding_y(prelude::px(16.))
			.element_ref(&target)
			.label("Conversation");

			view().flex_1().child(reading.attach(list, rows, target, Viewport::new(), None))
		}
	}

	#[test]
	fn expanding_a_command_can_reveal_the_jump_button_without_scrolling() {
		let mut core =
			Core::new(ApproxTextEngine, prelude::size(prelude::px(480.), prelude::px(400.)));

		core.mount_root(&Root::new::<ExpandingCommandFixture>(|| ()));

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
	fn a_palette_hit_beats_the_latest_message_and_a_saved_reading_position() {
		for bookmarked in [false, true] {
			let window = prelude::size(prelude::px(480.), prelude::px(400.));
			let mut core = Core::new(ApproxTextEngine, window);

			core.set_environment(Environment { window, reduce_motion: true, ..Default::default() });
			core.mount_root(&Root::new::<PaletteReader>(move || ReaderProps { bookmarked }));

			let mut list = None;

			for step in 0..9 {
				if step == 4 {
					let position = core.list_scroll_position(list.unwrap()).unwrap();

					assert!((1..=7).contains(&position.index), "{position:?}");

					core.set_scroll_offset(
						list.unwrap(),
						prelude::point(prelude::px(0.), prelude::px(3_000.)),
						u32::MAX,
					);
				}
				if step == 6 {
					assert!(core.list_scroll_position(list.unwrap()).unwrap().index > 30);
					assert!(core.component_event(
						list.unwrap(),
						EventKind::Press,
						&EventPayload::None
					));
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

				core.run_component_tasks();
			}

			let position = core.list_scroll_position(list.unwrap()).unwrap();

			assert!((1..=7).contains(&position.index), "{position:?}");
		}
	}

	#[test]
	fn a_single_jump_keeps_the_same_place_across_repeated_visits() {
		let mut expected = None;

		for visit in 0..3 {
			let mut core =
				Core::new(ApproxTextEngine, prelude::size(prelude::px(480.), prelude::px(400.)));

			core.mount_root(&Root::new::<ReadingPositionFixture>(|| ()));

			let mut list = None;

			for step in 0..8 {
				if visit == 0 && step == 3 {
					core.set_scroll_offset(
						list.unwrap(),
						prelude::point(prelude::px(0.), prelude::px(12_345.)),
						u32::MAX,
					);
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

				core.run_component_tasks();
			}

			let position = core.list_scroll_position(list.unwrap()).unwrap();

			assert!((50..250).contains(&position.index));
			assert!(position.offset.0 > 0.);
			assert_eq!(position, *expected.get_or_insert(position), "visit {visit}");
		}
	}

	#[test]
	fn an_earlier_page_moves_the_row_but_keeps_its_local_offset() {
		tests::run(|_| {
			let row = |key| {
				Rc::new(Row { key, body: super::super::Body::Steps(Vec::new()), compact: false })
			};
			let items = prelude::signal(vec![row(Key::Local(2)), row(Key::Local(3))]);
			let rows = prelude::computed(move || items.get());
			let reading = Reading(Some(Rc::default()));

			reading.remember(rows, 1, prelude::px(30.5));

			assert_eq!(reading.resume(rows), Some((1, prelude::px(30.5))));

			items.update(|list| list.insert(0, row(Key::Local(1))));

			assert_eq!(reading.resume(rows), Some((2, prelude::px(30.5))));

			items.update(|list| list.truncate(1));

			assert_eq!(reading.resume(rows), None);
		});
	}
}
