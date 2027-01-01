//! Search visible native messages without resuming a thread. A continuation belongs to one
//! search term, its options and the original connection. Loaded actions remain searchable locally.
use std::{rc::Rc, time::Duration};

use nsh_core::prelude::{
	self, Interactive as _, IntoElement, ParentElement as _, Signal, Styled as _,
};

use crate::{
	settings, tabs,
	tabs::find::{Client, Find},
};
use decodex_protocol::{
	AgentClient, ClientProfile, ConversationMatch, ConversationMatches, ConversationSearchOptions,
	EntityId, WireText,
};

#[derive(Clone, Default)]
pub(super) struct Messages {
	pub data: Vec<Rc<ConversationMatch>>,
	pub cursor: Option<WireText>,
	pub loading: bool,
	pub failed: bool,
	attempt: u64,
}
impl Messages {
	// Reopening the same query from the palette must request the first page again.
	pub(super) fn reopen(&self) -> Self {
		Self { attempt: self.attempt.wrapping_add(1), ..Self::default() }
	}

	fn finish(&mut self, result: Option<ConversationMatches>) {
		self.loading = false;
		self.failed = result.is_none();

		if let Some(page) = result {
			self.data.extend(page.data.into_iter().map(Rc::new));

			self.cursor = page.next_cursor;
		}
	}
}

#[derive(Clone, PartialEq)]
struct Search {
	profile: ClientProfile,
	runtime: EntityId,
	work: EntityId,
	thread: EntityId,
	query: WireText,
	options: ConversationSearchOptions,
}

pub(super) fn observe(client: Client, state: Signal<Find>) {
	let scope = prelude::computed(move || {
		let profile = client.profile.get()?;
		let runtime = client.snapshot.with(|value| value.as_ref()?.runtime_source.clone())?;
		let selection = super::selection(client);

		state.with(|s| {
			let target = s.target.as_ref()?;
			let term = s.text.trim();

			if term.is_empty() || term.len() > 512 || selection.as_ref() != Some(target) {
				return None;
			}

			Some(Search {
				profile,
				runtime,
				work: target.work.clone(),
				thread: EntityId::new(target.thread.as_str()).ok()?,
				query: WireText::new(term).ok()?,
				options: s.options,
			})
		})
	});
	let attempt = prelude::computed(move || state.with(|s| s.messages.attempt));
	// NSH disposes of the last request (including its debounce timer) before each new load.
	// Explicit pagination and retries alone can reuse the cursor.
	let previous = prelude::stored(None::<Search>);

	prelude::resource(
		move || {
			let search = scope.get();
			let step = attempt.get();
			let changed = previous.replace(search.clone()) != search;

			if changed {
				state.update(|s| s.messages = Messages { attempt: step, ..Default::default() });
			}

			Some((search, changed, step))
		},
		move |(search, first, step), _| async move {
			let Some(search) = search else { return Ok::<_, ()>(()) };
			let current = search.clone();
			let is_current = || {
				scope.get_untracked().as_ref() == Some(&current) && attempt.get_untracked() == step
			};
			let cursor = state.with_untracked(|s| s.messages.cursor.clone());

			state.update(|s| {
				s.messages.loading = true;
				s.messages.failed = false;
			});

			if first {
				prelude::timer(Duration::from_millis(180)).await;
			}
			if !is_current() {
				return Ok(());
			}

			let result = crate::background(async move {
				AgentClient::new(search.profile)
					.search_conversation_with_options(
						search.work,
						search.thread,
						search.query,
						search.options,
						cursor,
					)
					.await
			})
			.await
			.ok()
			.and_then(Result::ok)
			.flatten();

			if is_current() {
				state.update(|s| s.messages.finish(result));
			}

			Ok(())
		},
	);
}

pub(super) fn controls(state: Signal<Find>) -> impl IntoElement {
	let status = prelude::computed(move || {
		state.with(|s| (s.messages.failed, s.messages.cursor.is_some(), s.messages.loading))
	});

	prelude::dynamic(move || {
		let (failed, more, loading) = status.get();
		let mut line = prelude::view().flex_row().gap(prelude::px(6.)).items_center().min_w_0();

		if (!failed && !more) || loading {
			return line;
		}

		let (label, id) = if failed {
			line = line.child(
				tabs::caption("Message search unavailable.", 11.5, settings::muted()).truncate(),
			);

			("Retry", "find-retry")
		} else {
			("More matches", "find-more")
		};

		line.child(
			tabs::control(label)
				.test_id(id)
				.h(prelude::px(24.))
				.px(prelude::px(6.))
				.flex_none()
				.child(tabs::caption(label, 11.5, settings::muted()))
				.on_press(move || {
					state.update(|s| s.messages.attempt = s.messages.attempt.wrapping_add(1))
				}),
		)
	})
}

#[cfg(test)]
mod tests {
	use crate::tabs::find::search::{
		ConversationMatch, ConversationMatches, EntityId, Messages, WireText,
	};

	#[test]
	fn unavailable_page_keeps_the_exact_cursor_and_existing_matches_for_retry() {
		let mut messages = Messages::default();
		let cursor = WireText::new("cursor-for-this-thread").unwrap();

		messages.finish(Some(ConversationMatches {
			data: vec![ConversationMatch {
				thread_id: EntityId::new("source").unwrap(),
				turn_id: WireText::new("turn").unwrap(),
				item_id: WireText::new("item").unwrap(),
				snippet: "Examples".into(),
			}],
			next_cursor: Some(cursor.clone()),
		}));
		messages.finish(None);

		assert!(messages.failed);
		assert_eq!(messages.cursor, Some(cursor));
		assert_eq!(messages.data.len(), 1);

		messages.finish(Some(ConversationMatches { data: vec![], next_cursor: None }));

		assert!(messages.cursor.is_none());
		assert!(!messages.failed);
		assert_eq!(messages.data[0].snippet, "Examples");
	}
}
