//! A completion belongs to one work, thread and update. Reading an older revision
//! must not clear a result that arrived while its conversation was loading.
use std::collections::{BTreeMap, HashSet};

use decodex_protocol::{
	AgentDispatchStateDto, AgentHistoryResult, AgentSnapshotDto, AgentWorkItemDto,
	AgentWorkStatusDto, ClientProfile, EntityId,
};
use nsh_core::prelude::{Memo, Signal, computed, effect, signal};

use crate::{Client, Section, settings::preference};

type Seen = BTreeMap<String, String>;

#[derive(Clone, Copy)]
pub(super) struct Receipts {
	results: Memo<HashSet<String>>,
	reopened: Signal<u64>,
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
		preference(key, Some(&data));
	}
}

impl Receipts {
	pub fn observe(
		client: Client,
		source: Memo<Option<(ClientProfile, Option<EntityId>)>>,
	) -> Self {
		let seen = signal(None);
		let reopened = signal(0u64);
		let scope = computed(move || {
			source
				.get()
				.map(|(profile, _)| format!("DecodexHandoffs-{}", profile.draft_scope_key()))
		});
		effect(move || {
			let Some(key) = scope.get() else {
				seen.set(None);
				return;
			};
			let Some(s) = client.snapshot.get_untracked() else {
				return;
			};
			let saved =
				preference(&key, None).and_then(|data| serde_json::from_str::<Seen>(&data).ok());
			// Seed historical completions only on first use, as in the original client.
			let receipts = saved.unwrap_or_else(|| {
				let initial = baseline(&s);
				save(&key, &initial);
				initial
			});
			seen.set(Some(receipts));
		});
		// Capture only when the user opens the conversation, never on a stream update.
		let pending = signal(None);
		effect(move || {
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
		effect(move || {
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
		let results = computed(move || {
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

	pub fn unread(self, id: &str) -> bool {
		self.results.with(|ids| ids.contains(id))
	}

	pub fn reopen(self) {
		self.reopened.update(|count| *count = count.wrapping_add(1));
	}
}

#[cfg(test)]
mod tests {
	use super::{AgentWorkStatusDto, baseline, receipt, unread};

	#[test]
	fn old_receipts_never_clear_a_new_result_or_a_rebound_thread() {
		let mut s = super::super::model::tests::fixture();
		s.work_items[2].status = AgentWorkStatusDto::Resolved;
		let mut seen = baseline(&s);
		assert!(!unread(&seen, &s, &s.work_items[2]));
		s.work_items[2].updated_at_micros += 1;
		assert!(unread(&seen, &s, &s.work_items[2]));
		seen.insert("venue".into(), receipt(&s.work_items[2]));
		s.work_items[2].codex_thread_id = Some("replacement".into());
		assert!(unread(&seen, &s, &s.work_items[2]));
		s.connection_initializing = true;
		assert!(!unread(&seen, &s, &s.work_items[2]));
	}
}
