//! Match the visible text in the native search index.

use std::{collections::HashSet, mem};

use serde_json::Value;

use decodex_protocol::ConversationSearchMatcher;

// Codex keeps up to this much original source on either side of each hit and adds an
// ellipsis only when source was clipped. The leading index is inclusive in Codex.
const LEADING_CONTEXT_CHARS: usize = 49;
const TRAILING_CONTEXT_CHARS: usize = 96;

pub(super) fn retain_matching(page: &mut Value, matcher: &ConversationSearchMatcher) -> Option<()> {
	let rows = page.get_mut("data")?.as_array_mut()?;
	let mut retained = Vec::with_capacity(rows.len());
	let mut items = HashSet::new();

	for row in mem::take(rows) {
		if excerpt_matches(&row, matcher)? {
			let key = (row["turnId"].as_str()?.to_owned(), row["itemId"].as_str()?.to_owned());

			if items.insert(key) {
				retained.push(row);
			}
		}
	}

	*rows = retained;

	Some(())
}

fn excerpt_matches(row: &Value, matcher: &ConversationSearchMatcher) -> Option<bool> {
	let snippet = row["snippet"].as_str()?;
	let range = &row["snippetMatchRange"];
	let start = utf16_position(snippet, range["start"].as_u64()?)?;
	let end = utf16_position(snippet, range["end"].as_u64()?)?;

	if start >= end {
		return None;
	}

	// Use the exact native offsets to distinguish a synthetic ellipsis from literal dots in
	// a message. Search the surrounding context too: the index can skip overlapping hits.
	let clipped_start = snippet[..start].chars().count() > LEADING_CONTEXT_CHARS;
	let clipped_end = snippet[end..].chars().count() > TRAILING_CONTEXT_CHARS;
	let mut source = snippet;

	if clipped_start {
		source = source.strip_prefix("... ")?;
	}
	if clipped_end {
		source = source.strip_suffix(" ...")?;
	}

	Some(matcher.find_in_excerpt(source, clipped_start, clipped_end).is_some())
}

fn utf16_position(text: &str, index: u64) -> Option<usize> {
	let mut offset = 0;

	for (byte, character) in text.char_indices() {
		if offset == index {
			return Some(byte);
		}

		offset += character.len_utf16() as u64;
	}

	(offset == index).then_some(text.len())
}

#[cfg(test)]
mod tests {
	use crate::agent_host::conversation_search::{self, ConversationSearchMatcher, Value};
	use decodex_protocol::ConversationSearchOptions;

	fn row(item: &str, snippet: &str, start: u64, end: u64) -> Value {
		serde_json::json!({
			"turnId":"turn-1",
			"itemId":item,
			"snippet":snippet,
			"snippetMatchRange":{"start":start,"end":end}
		})
	}

	#[test]
	fn verifies_modes_before_deduplicating_canonical_items() {
		let matcher = ConversationSearchMatcher::new(
			"Task",
			ConversationSearchOptions { case_sensitive: true, whole_word: true },
		);
		let mut page = serde_json::json!({
			"data": [
				row("word", "🚀 TASK", 3, 7),
				row("prefix", "🚀 Tasks", 3, 7),
				row("word", "🚀 Task!", 3, 7),
				row("word", "Task", 0, 4),
				row("other", "Task", 0, 4)
			],
			"nextCursor": "opaque"
		});

		assert_eq!(conversation_search::retain_matching(&mut page, &matcher), Some(()));
		assert_eq!(
			page["data"],
			serde_json::json!([row("word", "🚀 Task!", 3, 7), row("other", "Task", 0, 4)])
		);
		assert_eq!(page["nextCursor"], "opaque");
	}

	#[test]
	fn checks_overlap_and_preserves_real_punctuation() {
		let case = ConversationSearchOptions { case_sensitive: true, ..Default::default() };
		let matcher = ConversationSearchMatcher::new("aA", case);

		assert_eq!(
			conversation_search::excerpt_matches(&row("item", "aaA", 0, 2), &matcher),
			Some(true)
		);

		let matcher = ConversationSearchMatcher::new("... task", case);

		assert_eq!(
			conversation_search::excerpt_matches(&row("item", "... task", 0, 8), &matcher),
			Some(true)
		);
		assert_eq!(
			conversation_search::excerpt_matches(&row("item", "🚀task", 1, 6), &matcher),
			None
		);
	}

	#[test]
	fn clipped_context_never_supplies_synthetic_matches() {
		let snippet = format!("... {}task", "a".repeat(49));
		let matcher = ConversationSearchMatcher::new(
			"... a",
			ConversationSearchOptions { case_sensitive: true, ..Default::default() },
		);

		assert_eq!(
			conversation_search::excerpt_matches(&row("item", &snippet, 53, 57), &matcher),
			Some(false)
		);
	}
}
