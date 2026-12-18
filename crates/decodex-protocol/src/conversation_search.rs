//! Literal matching shared by loaded conversation rows and native search excerpts.

use std::{borrow::Cow, ops::Range};

use caseless::Caseless as _;
use serde::{Deserialize, Serialize};
use unicode_properties::{GeneralCategoryGroup, UnicodeGeneralCategory as _};

/// Options for a literal conversation search.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct ConversationSearchOptions {
	/// Require the same case in the query and the message.
	pub case_sensitive: bool,
	/// Require the match to have no adjacent letters, numbers, marks, or underscores.
	pub whole_word: bool,
}
impl ConversationSearchOptions {
	/// Whether the request uses the native case-insensitive substring search.
	pub fn is_default(&self) -> bool {
		*self == Self::default()
	}
}

/// A literal query prepared for matching multiple messages.
pub struct ConversationSearchMatcher {
	needle: String,
	options: ConversationSearchOptions,
}
impl ConversationSearchMatcher {
	/// Prepare a query. An empty query never matches.
	pub fn new(term: &str, options: ConversationSearchOptions) -> Self {
		let needle = if options.case_sensitive {
			term.to_owned()
		} else {
			term.chars().flat_map(fold_char).collect()
		};

		Self { needle, options }
	}

	/// Return the first match as a byte range in the original UTF-8 text.
	pub fn find(&self, text: &str) -> Option<Range<usize>> {
		self.find_in_excerpt(text, false, false)
	}

	/// Check for a match anywhere in the original text.
	pub fn is_match(&self, text: &str) -> bool {
		if self.needle.is_empty() {
			return false;
		}
		if self.options.whole_word {
			return self.find(text).is_some();
		}
		if self.options.case_sensitive {
			return text.contains(&self.needle);
		}
		if text.is_ascii() {
			return fold_ascii(text).contains(&self.needle);
		}

		let folded: String = text.chars().flat_map(fold_char).collect();

		folded.contains(&self.needle)
	}

	/// Find a match in a native excerpt with its synthetic ellipses removed.
	///
	/// A clipped edge cannot prove a whole-word boundary.
	pub fn find_in_excerpt(
		&self,
		text: &str,
		start_clipped: bool,
		end_clipped: bool,
	) -> Option<Range<usize>> {
		if self.needle.is_empty() {
			return None;
		}

		let accepted = |range: &Range<usize>| {
			!self.options.whole_word
				|| ((!start_clipped || range.start > 0)
					&& (!end_clipped || range.end < text.len())
					&& !text[..range.start].chars().next_back().is_some_and(word_character)
					&& !text[range.end..].chars().next().is_some_and(word_character))
		};

		if self.options.case_sensitive {
			return self.find_in_folded(text, accepted);
		}
		if text.is_ascii() {
			return self.find_in_folded(&fold_ascii(text), accepted);
		}

		let mut folded = String::with_capacity(text.len());
		let mut offsets = Vec::new();

		for (original, character) in text.char_indices() {
			offsets.push((folded.len(), original));
			folded.extend(fold_char(character));
		}

		offsets.push((folded.len(), text.len()));

		let mut cursor = 0;

		while let Some(start) = folded[offsets[cursor].0..].find(&self.needle) {
			let start = offsets[cursor].0 + start;
			let end = start + self.needle.len();

			while offsets[cursor + 1].0 <= start {
				cursor += 1;
			}

			let next = cursor + 1;
			let mut end_index = next;

			while offsets[end_index].0 < end {
				end_index += 1;
			}

			let range = offsets[cursor].1..offsets[end_index].1;

			// A whole word must contain the complete fold of every original character.
			if (!self.options.whole_word
				|| (offsets[cursor].0 == start && offsets[end_index].0 == end))
				&& accepted(&range)
			{
				return Some(range);
			}

			cursor = next;
		}

		None
	}

	fn find_in_folded(
		&self,
		text: &str,
		accepted: impl Fn(&Range<usize>) -> bool,
	) -> Option<Range<usize>> {
		let mut offset = 0;

		while let Some(start) = text[offset..].find(&self.needle) {
			let start = offset + start;
			let range = start..start + self.needle.len();

			if accepted(&range) {
				return Some(range);
			}

			offset = start + text[start..].chars().next()?.len_utf8();
		}

		None
	}
}

fn fold_char(character: char) -> impl Iterator<Item = char> {
	// Match the native search index, including Rust's newer Unicode lowercase table.
	character.to_lowercase().default_case_fold()
}

fn fold_ascii(text: &str) -> Cow<'_, str> {
	if text.bytes().any(|byte| byte.is_ascii_uppercase()) {
		Cow::Owned(text.to_ascii_lowercase())
	} else {
		Cow::Borrowed(text)
	}
}

fn word_character(character: char) -> bool {
	character.is_alphanumeric()
		|| character == '_'
		|| character.general_category_group() == GeneralCategoryGroup::Mark
}

#[cfg(test)]
mod tests {

	use crate::conversation_search::{
		ConversationSearchMatcher, ConversationSearchOptions, Deserialize,
	};

	#[test]
	fn default_wire_request_is_unchanged_and_legacy_peers_reject_explicit_options() {
		#[derive(Deserialize)]
		#[serde(
			tag = "name",
			content = "arguments",
			rename_all = "snake_case",
			deny_unknown_fields
		)]
		enum LegacyQuery {
			SearchConversation {
				work_id: crate::EntityId,
				thread_id: crate::EntityId,
				term: crate::WireText,
				cursor: Option<crate::WireText>,
			},
		}

		let request = serde_json::json!({
			"name": "search_conversation",
			"arguments": {"work_id":"work", "thread_id":"thread", "term":"Task", "cursor":null}
		});
		let decoded = serde_json::from_value::<crate::QueryPayload>(request.clone()).unwrap();
		let LegacyQuery::SearchConversation { work_id, thread_id, term, cursor } =
			serde_json::from_value::<LegacyQuery>(request.clone()).unwrap();

		assert_eq!(serde_json::to_value(&decoded).unwrap(), request);
		assert_eq!(
			decoded,
			crate::QueryPayload::SearchConversation {
				work_id: work_id.clone(),
				thread_id: thread_id.clone(),
				term: term.clone(),
				options: Default::default(),
				cursor: cursor.clone(),
			}
		);

		let selected = crate::QueryPayload::SearchConversation {
			work_id,
			thread_id,
			term,
			options: ConversationSearchOptions { case_sensitive: true, whole_word: true },
			cursor,
		};
		let explicit = serde_json::to_value(&selected).unwrap();

		assert_eq!(
			serde_json::from_value::<crate::QueryPayload>(explicit.clone()).unwrap(),
			selected
		);
		assert!(serde_json::from_value::<LegacyQuery>(explicit).is_err());
	}

	#[test]
	fn literal_options_match_the_original_text() {
		let text = "🚀 TASKS, task_one, Task, task!";
		let default = ConversationSearchMatcher::new("task", Default::default());
		let case = ConversationSearchOptions { case_sensitive: true, whole_word: false };
		let word = ConversationSearchOptions { case_sensitive: false, whole_word: true };
		let both = ConversationSearchOptions { case_sensitive: true, whole_word: true };
		let exact = ConversationSearchMatcher::new("task", case);
		let whole = ConversationSearchMatcher::new("task", word);
		let exact_whole = ConversationSearchMatcher::new("task", both);

		assert_eq!(default.find(text).map(|r| &text[r]), Some("TASK"));
		assert_eq!(exact.find(text), text.find("task").map(|start| start..start + 4));
		assert_eq!(whole.find(text).map(|r| &text[r]), Some("Task"));
		assert_eq!(exact_whole.find(text).map(|r| &text[r]), Some("task"));
		assert!(ConversationSearchMatcher::new("aA", case).is_match("aaA"));
		assert!(ConversationSearchMatcher::new("a-a", word).is_match("xa-a-a"));
		assert!(!ConversationSearchMatcher::new("t.*", Default::default()).is_match(text));
	}

	#[test]
	fn unicode_folds_use_source_boundaries() {
		let word = ConversationSearchOptions { whole_word: true, ..Default::default() };
		let text = "🌊 Straße.";

		assert_eq!(
			ConversationSearchMatcher::new("STRASSE", word).find(text).map(|r| &text[r]),
			Some("Straße")
		);
		assert!(ConversationSearchMatcher::new("s", Default::default()).is_match("ß"));
		assert!(!ConversationSearchMatcher::new("s", word).is_match("ß"));
		assert!(!ConversationSearchMatcher::new("cafe", word).is_match("cafe\u{301}"));
	}

	#[test]
	fn clipped_excerpt_edges_do_not_create_whole_words() {
		let word = ConversationSearchOptions { whole_word: true, ..Default::default() };
		let matcher = ConversationSearchMatcher::new("test", word);

		assert_eq!(matcher.find_in_excerpt("test, testing, test", true, true), None);
		assert_eq!(matcher.find_in_excerpt("test, testing, test", true, false), Some(15..19));
		assert_eq!(matcher.find_in_excerpt("test, testing, test", false, true), Some(0..4));
	}
}
