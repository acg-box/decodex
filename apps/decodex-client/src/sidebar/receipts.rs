//! These local handoffs belong to one work, thread and update. Opening a conversation
//! clears only that handoff. The native unread mark requires an explicit user action.
use std::collections::{BTreeMap, HashSet};

use nsh_core::prelude::{self, Memo, Signal};

use crate::{Client, Section, settings};
use decodex_protocol::{
	AgentDispatchStateDto, AgentHistoryResult, AgentSnapshotDto, AgentWorkItemDto,
	AgentWorkStatusDto, ClientProfile, EntityId,
};

type Seen = BTreeMap<String, String>;

#[derive(Clone, Copy)]
pub(super) struct Receipts {
	results: Memo<HashSet<String>>,
	reopened: Signal<u64>,
}
impl Receipts {
	pub fn observe(
		client: Client,
		source: Memo<Option<(ClientProfile, Option<EntityId>)>>,
	) -> Self {
		let seen = prelude::signal(None);
		let reopened = prelude::signal(0_u64);
		let scope = prelude::computed(move || {
			source
				.get()
				.map(|(profile, _)| format!("DecodexHandoffs-{}", profile.draft_scope_key()))
		});

		prelude::effect(move || {
			let Some(key) = scope.get() else {
				seen.set(None);

				return;
			};
			let Some(s) = client.snapshot.get_untracked() else {
				return;
			};
			let saved = settings::preference(&key, None)
				.and_then(|data| serde_json::from_str::<Seen>(&data).ok());
			// Seed historical completions only on first use, as in the original client.
			let receipts = saved.unwrap_or_else(|| {
				let initial = baseline(&s);

				save(&key, &initial);

				initial
			});

			seen.set(Some(receipts));
		});

		// Capture only when the user opens the conversation, never on a stream update.
		let pending = prelude::signal(None);

		prelude::effect(move || {
			let _ = reopened.get();
			let target = (|| {
				let key = scope.get()?;

				if client.section.get() != Section::Chat || !client.visible.get() {
					return None;
				}

				let id = client.selected.get()?;
				let s = client.snapshot.get_untracked()?;
				let w = s.work_items.iter().find(|w| w.id == id)?;

				seen.with_untracked(|items| {
					items.as_ref().is_some_and(|items| unread(items, &s, w))
				})
				.then(|| (key, id, receipt(w)))
			})();

			pending.set(target);
		});
		prelude::effect(move || {
			let Some((key, id, revision)) = pending.get() else {
				return;
			};

			if client.selected.get().as_ref() != Some(&id) || scope.get().as_ref() != Some(&key) {
				return;
			}

			let Some(s) = client.snapshot.get() else {
				return;
			};
			let Some(work) = s.work_items.iter().find(|w| w.id == id) else {
				return;
			};

			if !completed(work) || receipt(work) != revision {
				pending.set(None);

				return;
			}

			let loaded = matches!(
				client.history.get().as_deref(),
				Some(AgentHistoryResult::Available { .. })
			) || client.timeline.with(|pages| {
				pages.iter().any(|page| Some(&page.thread_id) == work.codex_thread_id.as_ref())
			});

			if !loaded {
				return;
			}

			seen.update(|items| {
				if let Some(items) = items {
					let active: HashSet<_> = s.work_items.iter().map(|w| w.id.as_str()).collect();

					items.retain(|id, _| active.contains(id.as_str()));
					items.insert(id, revision);

					save(&key, items);
				}
			});

			pending.set(None);
		});

		let results = prelude::computed(move || {
			let Some(s) = client.snapshot.get() else { return HashSet::new() };

			seen.with(|stored| {
				let Some(stored) = stored.as_ref() else { return HashSet::new() };

				s.work_items
					.iter()
					.filter(|work| unread(stored, &s, work))
					.map(|work| work.id.clone())
					.collect()
			})
		});

		Self { results, reopened }
	}

	pub fn result_ready(self, id: &str) -> bool {
		self.results.with(|ids| ids.contains(id))
	}

	pub fn reopen(self) {
		self.reopened.update(|count| *count = count.wrapping_add(1));
	}
}

fn receipt(work: &AgentWorkItemDto) -> String {
	serde_json::json!([work.codex_thread_id, work.updated_at_micros]).to_string()
}

fn completed(work: &AgentWorkItemDto) -> bool {
	work.status == AgentWorkStatusDto::Resolved
		&& work.dispatch_state == AgentDispatchStateDto::Idle
}

fn baseline(snapshot: &AgentSnapshotDto) -> Seen {
	snapshot
		.work_items
		.iter()
		.filter(|w| completed(w))
		.map(|w| (w.id.clone(), receipt(w)))
		.collect()
}

fn unread(seen: &Seen, s: &AgentSnapshotDto, w: &AgentWorkItemDto) -> bool {
	!s.connection_initializing
		&& !s.archived_work_ids.contains(&w.id)
		&& completed(w)
		&& w.parent_goal_id
			.as_ref()
			.is_none_or(|id| s.work_items.iter().any(|p| &p.id == id && p.parent_goal_id.is_none()))
		&& seen.get(&w.id) != Some(&receipt(w))
}

fn save(key: &str, seen: &Seen) {
	if let Ok(data) = serde_json::to_string(seen) {
		settings::preference(key, Some(&data));
	}
}

#[cfg(test)]
mod tests {
	use crate::sidebar::{
		model::{Chat, tests},
		receipts::{self, AgentWorkStatusDto},
	};
	use decodex_protocol::{AgentDispatchStateDto, EntityId};

	#[test]
	fn native_read_hints_are_limited_to_visible_roots_on_a_ready_source() {
		let mut s = tests::fixture();

		s.runtime_source = Some(EntityId::new("source").unwrap());
		s.work_items[4].parent_goal_id = Some("venue".into());

		assert_eq!(s.read_state_threads().collect::<Vec<_>>(), ["thread-personal", "thread-venue"]);

		for thread in ["thread-side", "thread-past", "thread-note", "unknown"] {
			s.unread_threads.insert(thread.into(), "receipt".into());

			assert!(!s.is_valid());

			s.unread_threads.clear();
		}

		s.unread_threads.insert("thread-venue".into(), "receipt".into());

		assert!(s.is_valid());

		s.connection_initializing = true;

		assert!(!s.is_valid());
		assert!(!Chat::saved(&s, &s.work_items[2], None).unread);
	}

	#[test]
	fn native_unread_is_independent_of_work_handoffs_and_keeps_attention_priority() {
		let mut s = tests::fixture();
		let row = |s: &super::AgentSnapshotDto| Chat::saved(s, &s.work_items[2], None);

		s.runtime_source = Some(EntityId::new("source").unwrap());

		let mut seen = receipts::baseline(&s);

		assert_eq!(row(&s).indicator(), "Open");

		s.unread_threads.insert("thread-venue".into(), "native-revision".into());

		assert!(s.is_valid());
		assert_eq!(row(&s).indicator(), "Unread");
		assert!(!receipts::unread(&seen, &s, &s.work_items[2]));

		s.work_items[2].dispatch_state = AgentDispatchStateDto::Running;

		assert_eq!(row(&s).indicator(), "Running");

		s.work_items[2].dispatch_state = AgentDispatchStateDto::Idle;
		s.work_items[2].status = AgentWorkStatusDto::UserDecision;

		assert_eq!(row(&s).indicator(), "Needs you");

		s.work_items[2].status = AgentWorkStatusDto::Resolved;

		s.unread_threads.clear();

		assert!(receipts::unread(&seen, &s, &s.work_items[2]));

		s.unread_threads.insert("thread-venue".into(), "new".into());

		let mut ready = row(&s);

		ready.status = "Result ready";

		assert_eq!(ready.indicator(), "Result ready");

		seen.insert("venue".into(), receipts::receipt(&s.work_items[2]));

		assert!(!receipts::unread(&seen, &s, &s.work_items[2]));
		assert_eq!(row(&s).indicator(), "Unread");

		s.runtime_source = None;

		assert!(!s.is_valid());
		assert!(!row(&s).unread);

		s.runtime_source = Some(EntityId::new("new-source").unwrap());
		s.work_items[2].codex_thread_id = Some("replacement".into());

		assert!(!row(&s).unread);

		s.retain_conversation_labels();

		assert!(s.unread_threads.is_empty());
		assert!(s.is_valid());
	}

	#[test]
	fn old_receipts_never_clear_a_new_result_or_a_rebound_thread() {
		let mut s = tests::fixture();

		s.work_items[2].status = AgentWorkStatusDto::Resolved;

		let mut seen = receipts::baseline(&s);

		assert!(!receipts::unread(&seen, &s, &s.work_items[2]));

		s.work_items[2].updated_at_micros += 1;

		assert!(receipts::unread(&seen, &s, &s.work_items[2]));

		seen.insert("venue".into(), receipts::receipt(&s.work_items[2]));

		s.work_items[2].codex_thread_id = Some("replacement".into());

		assert!(receipts::unread(&seen, &s, &s.work_items[2]));

		s.connection_initializing = true;

		assert!(!receipts::unread(&seen, &s, &s.work_items[2]));
	}
}
