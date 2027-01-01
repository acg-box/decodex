//! Loaded messages (including closed disclosures) come first. Native matches can refer to an
//! older context that has never been loaded into this viewport.
mod context;

pub(super) use context::show_context;

use std::{collections::HashSet, ops::Range, rc::Rc, slice};

use nsh_core::{
	element,
	prelude::{self, Element, ElementRef, Memo, Percentage, Signal, Stored, View},
};

use crate::{
	settings,
	tabs::find,
	timeline::{Body, Client, Item, Key, Kind, Row, Turn, batches, rail::LATEST_CLEARANCE},
};
use decodex_protocol::{ConversationMatch, ConversationSearchMatcher, ConversationSearchOptions};

#[derive(Clone, PartialEq)]
pub(crate) struct Query {
	pub(super) term: String,
	pub(super) options: ConversationSearchOptions,
}
impl Query {
	pub(super) fn selected(client: Client, highlight: Memo<bool>) -> Memo<Option<Self>> {
		prelude::computed(move || {
			if !highlight.get() {
				return None;
			}

			let term = find::query(client);

			(!term.is_empty()).then(|| Self { term, options: find::options(client) })
		})
	}

	pub(super) fn range(&self, text: &str) -> Option<Range<usize>> {
		ConversationSearchMatcher::new(&self.term, self.options).find(text)
	}
}

// A process and all its command batches occupy one virtual list row. First
// mount that row if necessary, then align the requested child exactly once.
#[derive(Clone, Copy)]
pub(super) struct Selection {
	pub key: Signal<Option<Key>>,
	pub viewport: ElementRef,
	pub opening: Option<usize>,
	group: Option<ElementRef>,
	pending: Stored<Option<u32>>,
	list: ElementRef,
}
impl Selection {
	pub fn in_group(self, group: ElementRef) -> Self {
		Self { group: Some(group), ..self }
	}

	pub fn locate(self, highlight: Memo<bool>, body: View) -> View {
		let Some(group) = self.group else { return body };
		let item = prelude::element_ref();

		prelude::effect(move || {
			if !highlight.get() {
				return;
			}

			let Some(index) = self.pending.replace(None) else { return };

			prelude::spawn(async move {
				// Use the whole reading area. The list already excludes any part
				// of the latest-message button that is currently visible.
				let viewport = self.viewport.measure();
				let row = group.measure();
				let child = item.measure();
				let (Some(viewport), Some(row), Some(child)) =
					(viewport.await, row.await, child.await)
				else {
					return;
				};
				let offset = child_offset(
					viewport.frame.size.height.0,
					child.page.y.0 - row.page.y.0,
					child.frame.size.height.0,
				);

				self.list.scroll_to_index(
					index,
					Percentage(0.),
					prelude::px(offset),
					!settings::reduced_motion(),
				);
			});
		});

		body.element_ref(&item)
	}
}

#[derive(Clone, PartialEq)]
struct Hit {
	index: usize,
	process: Option<Key>,
	batch: Option<Key>,
	item: Key,
	open: bool,
}

#[derive(PartialEq)]
struct Matches {
	loaded: Vec<Hit>,
	indexed: Vec<Rc<ConversationMatch>>,
}
impl Matches {
	fn new(loaded: Vec<Hit>, mut indexed: Vec<Rc<ConversationMatch>>) -> Self {
		let mut seen: HashSet<_> = loaded.iter().map(|hit| hit.item.clone()).collect();

		indexed.retain(|entry| seen.insert(key(entry)));

		Self { loaded, indexed }
	}

	fn keys(&self) -> Vec<Key> {
		self.loaded
			.iter()
			.map(|hit| hit.item.clone())
			.chain(self.indexed.iter().map(|item| key(item)))
			.collect()
	}
}

pub(super) fn selected(
	client: Client,
	rows: Memo<Vec<Rc<Row>>>,
	expanded: Signal<HashSet<Key>>,
	target: ElementRef,
	cursor: Memo<Option<String>>,
) -> (Selection, context::Reader) {
	let terms = prelude::computed(move || (find::query(client), find::options(client)));
	let local = prelude::computed(move || {
		let (query, options) = terms.get();

		if query.is_empty() {
			return Vec::new();
		}

		rows.with(|rows| matches(&query, options, rows))
	});
	let indexed = prelude::computed(move || find::messages(client));
	let initial = prelude::computed(move || find::initial(client).map(|hit| key(&hit)));
	let opening = initial.get_untracked().and_then(|wanted| {
		local.with_untracked(|hits| hits.iter().find(|hit| hit.item == wanted).map(|hit| hit.index))
	});
	let hits = prelude::computed(move || Matches::new(local.get(), indexed.get()));

	// Preserve the exact selection when preceding activity arrives, even when an indexed hit
	// now has its own row on screen. Never carry an old index into a different query.
	preserve_selection(client, terms, hits, initial);

	let current =
		prelude::computed(move || hits.with(|all| all.loaded.get(find::index(client)).cloned()));
	let remote = prelude::computed(move || {
		hits.with(|all| {
			let index = find::index(client).checked_sub(all.loaded.len())?;

			all.indexed.get(index).cloned()
		})
	});
	let reader = context::Reader::new(client, remote, cursor);
	let located = reader.located;
	let focused = prelude::computed(move || {
		if let Some(wanted) = located.get() {
			return rows
				.with(|all| matching_items(all, |item| item.key == wanted).into_iter().next());
		}

		current.get()
	});
	let pending = prelude::stored(None);
	let key = prelude::signal(None);
	let jump = prelude::computed(move || find::jump(client));

	prelude::effect(move || {
		jump.get();
		pending.replace(None);

		let Some(hit) = focused.get() else {
			key.set(None);

			return;
		};
		let nested = hit.process.is_some();

		if nested || hit.open {
			expanded.update(|keys| {
				keys.extend(hit.process);
				keys.extend(hit.batch);

				if hit.open {
					keys.insert(hit.item.clone());
				}
			});
		}

		let index = hit.index as u32;

		if nested {
			pending.replace(Some(index));
		}

		key.set(Some(hit.item.clone()));

		// A palette jump can predate the list's first mount. Send it once the ref
		// is attached, after the initial scroll, unless a nested row claimed it.
		let mounted = target.node().is_some();

		element::after_render(move || {
			if key.try_get().flatten().as_ref() == Some(&hit.item)
				&& (!nested || pending.get() == Some(index))
			{
				target.scroll_to_index(
					index,
					Percentage(0.35),
					prelude::px(0.),
					mounted && !settings::reduced_motion(),
				);
			}
		});
	});

	(
		Selection {
			key,
			viewport: prelude::element_ref(),
			opening,
			group: None,
			pending,
			list: target,
		},
		reader,
	)
}

fn preserve_selection(
	client: Client,
	terms: Memo<(String, ConversationSearchOptions)>,
	hits: Memo<Matches>,
	initial: Memo<Option<Key>>,
) {
	let previous = prelude::stored(None::<((String, ConversationSearchOptions), Vec<Key>)>);

	prelude::effect(move || {
		let scope = terms.get();
		let keys = hits.with(Matches::keys);
		let count = keys.len();
		let position = prelude::untracked(|| find::index(client));
		let wanted = initial.get().or_else(|| {
			previous.with(|old| {
				let (before, list) = old.as_ref()?;

				if before != &scope {
					return None;
				}

				list.get(position).cloned()
			})
		});
		let selected = wanted.and_then(|wanted| keys.iter().position(|id| *id == wanted));

		previous.replace(Some((scope, keys)));

		prelude::untracked(move || find::set_count(client, count, selected));
	});
}

fn matches(query: &str, options: ConversationSearchOptions, rows: &[Rc<Row>]) -> Vec<Hit> {
	let matcher = ConversationSearchMatcher::new(query, options);

	matching_items(rows, |item| {
		matcher.is_match(&item.text)
			|| matcher.is_match(&item.label)
			|| item.voice.as_ref().is_some_and(|call| matcher.is_match(&call.text))
			|| item
				.activity
				.as_ref()
				.is_some_and(|a| matcher.is_match(&a.label) || matcher.is_match(&a.detail))
			|| item.attachments.iter().any(|part| matcher.is_match(&part.label))
	})
}

// Search and direct references must open the same nested group for the same native item.
fn matching_items(rows: &[Rc<Row>], matches: impl Fn(&Item) -> bool) -> Vec<Hit> {
	let mut hits = Vec::new();

	for (index, row) in rows.iter().enumerate() {
		let (items, process): (&[Rc<Item>], _) = match &row.body {
			Body::Message(item) => (slice::from_ref(item), None),
			Body::Steps(items) | Body::Tools { items, .. } => (items.as_slice(), Some(&row.key)),
		};
		let mut batches =
			if matches!(row.body, Body::Steps(_)) { batches::batches(items) } else { vec![] }
				.into_iter()
				.peekable();

		for (position, item) in items.iter().enumerate() {
			while batches.peek().is_some_and(|(span, _)| span.end <= position) {
				batches.next();
			}

			if matches(item) {
				hits.push(Hit {
					index,
					process: process.cloned(),
					batch: batches
						.peek()
						.filter(|(span, _)| span.contains(&position))
						.map(|(_, row)| row.key.clone()),
					item: item.key.clone(),
					open: item.kind == Kind::Tool || item.voice.is_some(),
				});
			}
		}
	}

	hits
}

fn key(hit: &ConversationMatch) -> Key {
	Key::Native(
		Turn { thread: hit.thread_id.as_str().to_owned(), turn: hit.turn_id.as_str().to_owned() },
		hit.item_id.as_str().to_owned(),
	)
}

fn child_offset(viewport: f32, top: f32, height: f32) -> f32 {
	let free = viewport - LATEST_CLEARANCE - height;

	(free * 0.35).max(8.) - top
}

#[cfg(test)]
mod tests {
	use crate::timeline::find::{
		self, Body, ConversationMatch, ConversationSearchOptions, Hit, Item, Key, Kind, Matches,
		Rc, Row,
	};
	use decodex_protocol::{EntityId, WireText};

	#[test]
	fn a_jump_places_the_selected_tool_above_the_latest_message_button() {
		// The row can be much taller than the reading area after groups open.
		for top in [28., 228., 2_400.] {
			let viewport = 392.;
			let height = 155.;
			let y = top + find::child_offset(viewport, top, height);

			assert!((y - 67.55).abs() < 0.01);
			assert!(y + height < viewport - super::super::rail::LATEST_CLEARANCE);
		}

		// For an oversized result keep the command header readable.
		assert_eq!(find::child_offset(260., 1_200., 580.) + 1_200., 8.);
	}

	#[test]
	fn folded_commands_are_searchable_in_reading_order() {
		let turn = super::super::Turn { thread: "thread".into(), turn: "turn".into() };
		let key = Key::Process(turn.clone());
		let step =
			Rc::new(Item::new(Key::Native(turn, "result".into()), Kind::Tool, "LISBON train"));
		let rows = [Rc::new(Row {
			key: key.clone(),
			body: Body::Steps(vec![step.clone()]),
			compact: false,
		})];
		let hits = find::matches("lisbon", Default::default(), &rows);

		assert!(
			find::matches(
				"lisbon",
				ConversationSearchOptions { case_sensitive: true, ..Default::default() },
				&rows
			)
			.is_empty()
		);
		assert_eq!(hits.len(), 1);
		assert_eq!(hits[0].process, Some(key));
		assert_eq!(hits[0].item, step.key);
	}

	#[test]
	fn a_tool_reference_opens_only_the_requested_branch_and_turn() {
		let row = |thread: &str, turn: &str| {
			let turn = super::super::Turn { thread: thread.into(), turn: turn.into() };

			Rc::new(Row {
				key: Key::Process(turn.clone()),
				body: Body::Steps(vec![Rc::new(Item::new(
					Key::Native(turn, "read".into()),
					Kind::Tool,
					"Read chart.csv",
				))]),
				compact: false,
			})
		};
		let rows = [row("retired", "one"), row("new", "one"), row("new", "two")];
		let turn = super::super::Turn { thread: "new".into(), turn: "one".into() };
		let wanted = Key::Native(turn.clone(), "read".into());
		let hits = find::matching_items(&rows, |item| item.key == wanted);

		assert_eq!(hits.len(), 1);
		assert_eq!(hits[0].index, 1);
		assert_eq!(hits[0].process, Some(Key::Process(turn)));
		assert!(hits[0].open);
	}

	#[test]
	fn search_keeps_repeated_text_from_distinct_turns_or_earlier_assistant_contexts() {
		let hit = |thread: &str, turn: &str| {
			Rc::new(ConversationMatch {
				thread_id: EntityId::new(thread).unwrap(),
				turn_id: WireText::new(turn).unwrap(),
				item_id: WireText::new("reply").unwrap(),
				snippet: "The same answer".into(),
			})
		};
		let here = hit("current", "one");
		let loaded =
			vec![Hit { index: 0, process: None, batch: None, item: find::key(&here), open: false }];
		let items =
			vec![here.clone(), hit("current", "two"), hit("retired", "one"), hit("retired", "one")];
		let results = Matches::new(loaded, items);

		assert_eq!(
			results.keys(),
			vec![
				find::key(&here),
				find::key(&hit("current", "two")),
				find::key(&hit("retired", "one"))
			]
		);
	}
}
