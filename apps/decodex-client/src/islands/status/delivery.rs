//! A reminder is local presentation state. Only the originating record can resolve an action.
use std::{
	collections::{HashSet, VecDeque},
	time::{Duration, Instant},
};

use nsh_core::prelude::{self, Memo};

use crate::{
	attention,
	islands::status::{Action, Client, Key, Notice, settings},
};
use decodex_core::BlobHash;
use decodex_protocol::{AgentSnapshotDto, EntityId};

const RECEIPTS: &str = "DecodexDismissedReminders";
const LIMIT: usize = 256;

#[derive(Default)]
pub(super) struct Arrivals {
	source: Option<(String, Option<EntityId>)>,
	revision: Option<i64>,
	questions: VecDeque<String>,
	live: HashSet<String>,
}
impl Arrivals {
	pub(super) fn begin(&mut self, profile: &str, snapshot: &AgentSnapshotDto) {
		let scope = Some((profile.to_owned(), snapshot.runtime_source.clone()));

		if self.source != scope {
			*self = Self { source: scope, ..Self::default() };

			// An approval can temporarily cover a question. Resolving it must
			// not announce an older question as a fresh message.
			for item in &snapshot.work_items {
				if let Some(q) = snapshot.pending_questions.get(&item.id)
					&& let Some(thread) = &item.codex_thread_id
				{
					let key = attention::question_key(&item.id, thread, &q.id);

					self.questions.push_back(fingerprint(profile, &key));
				}
			}
		}
	}

	// An initial snapshot, a restore, or turning off quiet mode must not
	// announce an old answer request or historic acceptance as new.
	pub(super) fn arrival(
		&mut self,
		key: &str,
		live: bool,
		revision: Option<i64>,
		enabled: bool,
	) -> bool {
		let fresh = match revision {
			// Work already has a durable, monotonically increasing watermark.
			Some(n) => self.revision.is_some_and(|previous| n > previous),
			None => {
				// Keep the active question heads and a bounded history across
				// transient disappearance. The snapshot holds at most 100 chats.
				let found = self.questions.iter().position(|k| k == key);

				if let Some(i) = found {
					self.questions.remove(i);
				}

				self.questions.push_front(key.into());
				self.questions.truncate(LIMIT);

				self.revision.is_some() && found.is_none()
			},
		};

		if !live || !enabled {
			self.live.remove(key);
		} else if fresh {
			self.live.insert(key.into());
		}

		self.live.contains(key)
	}

	pub(super) fn finish(&mut self, revision: i64, rows: &[Notice]) {
		self.revision = self.revision.max(Some(revision));

		self.live.retain(|k| rows.iter().any(|row| row.identity.as_ref() == Some(k)));
	}
}

#[derive(Clone, Default, PartialEq)]
pub(super) struct Dismissed {
	temporary: HashSet<Key>,
	saved: VecDeque<String>,
}
impl Dismissed {
	pub(super) fn load() -> Self {
		Self::restore(&settings::preference(RECEIPTS, None).unwrap_or_default())
	}

	fn restore(content: &str) -> Self {
		let saved = content
			.split_whitespace()
			.filter(|k| BlobHash::parse(k).is_ok())
			.take(LIMIT)
			.map(str::to_owned)
			.collect();

		Self { saved, ..Default::default() }
	}

	pub(super) fn remember(&mut self, n: &Notice) -> bool {
		if matches!(n.action, Action::Chat(_) | Action::Work(_))
			&& let Some(id) = &n.identity
		{
			if self.saved.contains(id) {
				return false;
			}

			self.saved.push_front(id.clone());
			self.saved.truncate(LIMIT);

			true
		} else {
			self.temporary.insert(n.key());

			false
		}
	}

	pub(super) fn dismiss(&mut self, notices: &[Notice]) {
		let mut changed = false;

		for n in notices {
			changed |= self.remember(n);
		}

		if changed {
			settings::preference(RECEIPTS, Some(&self.saved.make_contiguous().join(" ")));
		}
	}

	pub(super) fn retain(&mut self, rows: &[Notice]) {
		self.temporary.retain(|k| rows.iter().any(|n| &n.key() == k));
	}

	pub(super) fn contains(&self, n: &Notice) -> bool {
		self.temporary.contains(&n.key())
			|| n.identity.as_ref().is_some_and(|k| self.saved.contains(k))
	}
}

#[derive(Default)]
pub(super) struct Gate(HashSet<Key>);
impl Gate {
	pub(super) fn filter(&mut self, mut rows: Vec<Notice>, writing: bool) -> Vec<Notice> {
		if writing {
			rows.retain(|n| !n.optional() || self.0.contains(&n.key()));
		}

		// Keep only live actions, including during a hold. A resolution must
		// never leave an actionable stale row or release a queued copy later.
		self.0 = rows.iter().map(Notice::key).collect();

		rows
	}
}

#[derive(Clone, Copy, Default, PartialEq)]
struct Writing(Option<Instant>);

// No prompt, title, account detail, project name or command goes into user defaults.
pub(super) fn fingerprint(profile: &str, identity: &str) -> String {
	BlobHash::digest(format!("{profile}\0{identity}").as_bytes()).to_hex()
}

pub(super) fn writing_now(client: Client) -> Memo<bool> {
	// A parked draft should never hold notifications. NSH cancels the old
	// owner's timer when another edit invalidates this effect.
	prelude::effect(move || {
		let stamp = prelude::global::<Writing>().get();

		if stamp.0.is_some() {
			prelude::set_timeout(Duration::from_millis(1_500), move || {
				if prelude::global::<Writing>().get_untracked() == stamp {
					prelude::global::<Writing>().set(Writing(None));
				}
			});
		}
	});

	prelude::computed(move || {
		prelude::global::<Writing>().get().0.is_some() || client.composer.is_composing()
	})
}

pub(crate) fn writing() {
	prelude::global::<Writing>().set(Writing(Some(Instant::now())));
}

#[cfg(test)]
mod tests {
	use crate::{
		feedback::Tone,
		islands::status::delivery::{
			self, Action, Arrivals, BlobHash, Dismissed, LIMIT, Notice, RECEIPTS, settings,
		},
	};
	use decodex_protocol::work::{WorkNotice, WorkNoticeKind};

	fn reminder(scope: &str, sequence: i64) -> Notice {
		let action = Action::Work(WorkNotice {
			kind: WorkNoticeKind::Decision,
			target: "confidential project".into(),
			sequence,
			question_owner: None,
			input_version: String::new(),
		});

		Notice::new("Decision needed", "private question", Tone::Warning, action)
			.identified(delivery::fingerprint(scope, &sequence.to_string()))
	}

	#[test]
	fn relaunch_restores_only_bounded_receipts_for_the_same_request_and_profile() {
		let current = reminder("one", 5);
		let mut dismissed = Dismissed::default();

		dismissed.dismiss(&[current.clone(), current.clone()]);

		let encoded = settings::preference(RECEIPTS, None).unwrap();

		assert_eq!(encoded.len(), 64);
		assert!(BlobHash::parse(&encoded).is_ok());

		let reloaded = Dismissed::load();

		assert!(reloaded.contains(&current));
		assert!(!reloaded.contains(&reminder("two", 5)));
		assert!(!reloaded.contains(&reminder("one", 6)));

		let mut many = Dismissed::restore("invalid receipt");

		assert!(many.saved.is_empty());

		for sequence in 0..=LIMIT {
			many.remember(&reminder("one", sequence as i64));
		}

		assert_eq!(many.saved.len(), LIMIT);
		assert!(!many.contains(&reminder("one", 0)));
		assert!(many.contains(&reminder("one", LIMIT as i64)));
	}

	#[test]
	fn deliveries_hidden_behind_a_review_are_not_new_when_the_review_closes() {
		let mut arrivals = Arrivals::default();

		arrivals.finish(1, &[]);
		arrivals.finish(5, &[]);

		assert!(!arrivals.arrival("accepted", true, Some(3), true));
		assert!(arrivals.arrival("replacement", true, Some(6), true));

		arrivals.finish(6, &[]);

		assert!(!arrivals.arrival("replacement", true, Some(6), true));

		for i in 0..LIMIT * 3 {
			arrivals.arrival("current", true, None, false);
			arrivals.arrival(&i.to_string(), true, None, true);
			arrivals.finish(6, &[]);
		}

		assert_eq!(arrivals.questions.len(), LIMIT);
		assert!(!arrivals.arrival("current", true, None, true));
	}
}
