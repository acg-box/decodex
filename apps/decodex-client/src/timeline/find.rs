//! Search the loaded transcript, including the messages inside closed disclosures.
use decodex_protocol::{ConversationSearchMatcher, ConversationSearchOptions};
use nsh_core::prelude::{ElementRef, Memo, Percentage, Signal, computed, effect, px, untracked};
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

pub(super) fn selected(
	client: Client,
	rows: Memo<Vec<Rc<Row>>>,
	expanded: Signal<HashSet<Key>>,
	target: ElementRef,
) -> Memo<Option<Key>> {
	let hits = computed(move || {
		let query = find::query(client);
		if query.is_empty() {
			return Vec::new();
		}
		rows.with(|rows| matches(&query, find::options(client), rows))
	});
	effect(move || {
		let count = hits.with(Vec::len);
		untracked(move || find::set_count(client, count));
	});
	let current = computed(move || hits.with(|hits| hits.get(find::index(client)).cloned()));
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
	computed(move || current.get().map(|hit| hit.item))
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
}
