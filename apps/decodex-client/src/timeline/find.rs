//! Loaded messages (including closed disclosures) come first. Native matches can refer to an
//! older context that has never been loaded into this viewport.
mod context;
pub(super) use context::reader;
use decodex_protocol::{ConversationMatch, ConversationSearchMatcher, ConversationSearchOptions};
use nsh_core::prelude::{
	ElementRef, Memo, Percentage, Signal, computed, effect, px, stored, untracked,
};
use std::{collections::HashSet, rc::Rc};

use super::{Body, Client, Item, Key, Kind, Row};
use crate::tabs::find;

#[derive(Clone, PartialEq)]
struct Hit {
	index: usize,
	process: Option<Key>,
	batch: Option<Key>,
	item: Key,
	open: bool,
}

fn matches(query: &str, options: ConversationSearchOptions, rows: &[Rc<Row>]) -> Vec<Hit> {
	let matcher = ConversationSearchMatcher::new(query, options);
	let mut hits = Vec::new();
	for (index, row) in rows.iter().enumerate() {
		let (items, process): (&[Rc<Item>], _) = match &row.body {
			Body::Message(item) => (std::slice::from_ref(item), None),
			Body::Steps(items) | Body::Tools { items, .. } => (items.as_slice(), Some(&row.key)),
		};
		let mut batches = if matches!(row.body, Body::Steps(_)) {
			super::batches::batches(items)
		} else {
			vec![]
		}
		.into_iter()
		.peekable();
		for (position, item) in items.iter().enumerate() {
			while batches.peek().is_some_and(|(span, _)| span.end <= position) {
				batches.next();
			}
			if matcher.is_match(&item.text)
				|| matcher.is_match(&item.label)
				|| item.voice.as_ref().is_some_and(|call| matcher.is_match(&call.text))
				|| item
					.activity
					.as_ref()
					.is_some_and(|a| matcher.is_match(&a.label) || matcher.is_match(&a.detail))
				|| item.attachments.iter().any(|label| matcher.is_match(label))
			{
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
		super::Turn {
			thread: hit.thread_id.as_str().to_owned(),
			turn: hit.turn_id.as_str().to_owned(),
		},
		hit.item_id.as_str().to_owned(),
	)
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
) -> (Memo<Option<Key>>, Memo<Option<Rc<ConversationMatch>>>) {
	let terms = computed(move || (find::query(client), find::options(client)));
	let local = computed(move || {
		let (query, options) = terms.get();
		if query.is_empty() {
			return Vec::new();
		}
		rows.with(|rows| matches(&query, options, rows))
	});
	let indexed = computed(move || find::messages(client));
	let hits = computed(move || Matches::new(local.get(), indexed.get()));
	// Preserve the exact selection when preceding activity arrives, even when an indexed hit
	// now has its own row on screen. Never carry an old index into a different query.
	let previous = stored(None::<((String, ConversationSearchOptions), Vec<Key>)>);
	effect(move || {
		let scope = terms.get();
		let keys = hits.with(Matches::keys);
		let count = keys.len();
		let position = untracked(|| find::index(client));
		let selected = previous.with(|old| {
			let (before, list) = old.as_ref()?;
			if before != &scope {
				return None;
			}
			let wanted = list.get(position)?;
			keys.iter().position(|id| id == wanted)
		});
		previous.replace(Some((scope, keys)));
		untracked(move || find::set_count(client, count, selected));
	});
	let current = computed(move || hits.with(|all| all.loaded.get(find::index(client)).cloned()));
	let remote = computed(move || {
		hits.with(|all| {
			let index = find::index(client).checked_sub(all.loaded.len())?;
			all.indexed.get(index).cloned()
		})
	});
	effect(move || {
		let Some(hit) = current.get() else { return };
		if hit.process.is_some() || hit.open {
			expanded.update(|keys| {
				keys.extend(hit.process);
				keys.extend(hit.batch);
				if hit.open {
					keys.insert(hit.item);
				}
			});
		}
		target.scroll_to_index(
			hit.index as u32,
			Percentage(0.35),
			px(0.),
			!crate::settings::reduced_motion(),
		);
	});
	(computed(move || current.get().map(|hit| hit.item)), remote)
}

#[cfg(test)]
mod tests {
	use super::*;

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
		let hits = matches("lisbon", Default::default(), &rows);
		assert!(
			matches(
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
	fn search_keeps_repeated_text_from_distinct_turns_or_earlier_assistant_contexts() {
		use decodex_protocol::{EntityId, WireText};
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
			vec![Hit { index: 0, process: None, batch: None, item: key(&here), open: false }];
		let items =
			vec![here.clone(), hit("current", "two"), hit("retired", "one"), hit("retired", "one")];
		let results = Matches::new(loaded, items);
		assert_eq!(
			results.keys(),
			vec![key(&here), key(&hit("current", "two")), key(&hit("retired", "one"))]
		);
	}
}
