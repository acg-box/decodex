//! All reads for the visible conversation share one cancellable source binding.
use std::{sync::Arc, time::Duration};

use tokio::{
	sync::{mpsc, watch},
	task::JoinSet,
	time,
};

use crate::service::{Event, Publisher};
use decodex_protocol::{
	AgentClient, AgentDispatchStateDto, AgentHistoryResult, AgentLiveMessageDto, AgentOutputResult,
	AgentSnapshotDto, AgentTimelineResult, EntityId, WireText,
};

const ACTIVE_RECHECK: Duration = Duration::from_secs(4);
const IDLE_RECHECK: Duration = Duration::from_secs(30);

#[derive(Clone, Eq, PartialEq)]
pub(super) struct Source {
	generation: u64,
	runtime: Option<EntityId>,
	work: EntityId,
	thread: Option<EntityId>,
}
impl Source {
	pub(super) fn from_snapshot(
		snapshot: &AgentSnapshotDto,
		work: &str,
		generation: u64,
	) -> Option<(Self, bool)> {
		if snapshot.archived_work_ids.contains(work)
			|| snapshot.connection_initializing && snapshot.runtime_source.is_none()
		{
			return None;
		}

		let item = snapshot.work_items.iter().find(|item| item.id == work)?;
		let active = snapshot.connection_initializing
			|| item.active_turn_id.is_some()
			|| item.dispatch_state != AgentDispatchStateDto::Idle;
		let source = Self {
			generation,
			runtime: snapshot.runtime_source.clone(),
			work: EntityId::new(work).ok()?,
			thread: item.codex_thread_id.as_deref().map(EntityId::new).transpose().ok()?,
		};

		Some((source, active))
	}

	pub(super) fn changed(&self, before: &AgentSnapshotDto, after: &AgentSnapshotDto) -> bool {
		let work = self.work.as_str();

		before.runtime_source != after.runtime_source
			|| before.connection_initializing != after.connection_initializing
			|| after.archived_work_ids.contains(work)
			|| before.work_items.iter().find(|item| item.id == work)
				!= after.work_items.iter().find(|item| item.id == work)
			|| before.pending_questions.get(work) != after.pending_questions.get(work)
			|| before.pending_events.iter().filter(|event| event.work_item_id == work)
				.ne(after.pending_events.iter().filter(|event| event.work_item_id == work))
			|| self.thread.as_ref().is_some_and(|thread| {
				after.unread_threads.get(thread.as_str()).is_some_and(|revision| {
					before.unread_threads.get(thread.as_str()) != Some(revision)
				})
			})
			// Work assignments and reply links can change the visible page without a new turn.
			|| before.work_status.revision != after.work_status.revision
            || before.work_status.draft_revision != after.work_status.draft_revision
			|| before.work_status.latest_reply_link != after.work_status.latest_reply_link
	}
}

pub(super) struct View {
	pub(super) source: Source,
	refresh: watch::Sender<Refresh>,
	older: mpsc::Sender<String>,
	// Dropping JoinSet aborts all child reads. No mutation is tied to a window selection.
	_reads: JoinSet<()>,
}
impl View {
	pub(super) fn open(
		source: Source,
		active: bool,
		client: &Arc<AgentClient>,
		events: &Publisher,
	) -> Self {
		let (refresh, signal) = watch::channel(Refresh { active, version: 0 });
		let (older, pages) = mpsc::channel(1);
		let mut reads = JoinSet::new();

		reads.spawn(history(client.clone(), source.clone(), events.clone(), signal.clone()));

		if let Some(thread) = &source.thread {
			reads.spawn(timeline(
				client.clone(),
				source.clone(),
				thread.clone(),
				events.clone(),
				signal,
				pages,
			));
		}

		reads.spawn(observe(client.clone(), source.clone(), events.clone(), refresh.clone()));

		Self { source, refresh, older, _reads: reads }
	}

	pub(super) fn refresh(&self, active: bool, force: bool) {
		self.refresh.send_modify(|signal| {
			signal.active = active;

			if force {
				signal.version = signal.version.wrapping_add(1);
			}
		});
	}

	pub(super) fn older(&self, cursor: String) {
		let _ = self.older.try_send(cursor);
	}
}

#[derive(Clone, Copy)]
struct Refresh {
	version: u64,
	active: bool,
}
impl Refresh {
	fn history_delay(self, result: &AgentHistoryResult) -> Duration {
		match result {
			AgentHistoryResult::Available {
				live,
				questions_recovering: false,
				missing_folder: None,
				..
			} if !self.active && live.is_empty() => IDLE_RECHECK,
			_ => ACTIVE_RECHECK,
		}
	}

	fn timeline_delay(self, result: &AgentTimelineResult) -> Duration {
		match result {
			AgentTimelineResult::Available { page, .. } => {
				let live = page
					.thread_metrics
					.as_ref()
					.is_some_and(|metrics| metrics.generating || metrics.active_ms.is_some());

				if self.active || live { ACTIVE_RECHECK } else { IDLE_RECHECK }
			},
			AgentTimelineResult::Saved { .. } if !self.active => IDLE_RECHECK,
			AgentTimelineResult::Unsupported | AgentTimelineResult::Summary { .. } => IDLE_RECHECK,
			_ => Duration::from_secs(10),
		}
	}
}

fn output_needs_refresh(
	previous: Option<&[AgentLiveMessageDto]>,
	messages: &[AgentLiveMessageDto],
	first: bool,
) -> bool {
	// Reconcile after a stream gap or a turn boundary, never on each text delta.
	previous.is_some_and(|prior| {
		first
			|| prior.first().map(|message| &message.turn_id)
				!= messages.first().map(|message| &message.turn_id)
	})
}

async fn history(
	client: Arc<AgentClient>,
	source: Source,
	events: Publisher,
	mut refresh: watch::Receiver<Refresh>,
) {
	let mut previous = None;
	let mut last = 0;

	loop {
		let signal = *refresh.borrow_and_update();
		let result =
			client.history(source.work.clone()).await.unwrap_or(AgentHistoryResult::Unavailable);
		let retry = signal.history_delay(&result);

		if previous.as_ref() != Some(&result) || last != signal.version {
			events.selected(
				source.generation,
				Event::History {
					work: source.work.as_str().to_owned(),
					result: Box::new(result.clone()),
				},
			);

			previous = Some(result);
			last = signal.version;
		}

		tokio::select! {
			_ = refresh.changed() => {},
			() = time::sleep(retry) => {},
		}
	}
}

async fn timeline(
	client: Arc<AgentClient>,
	source: Source,
	thread: EntityId,
	events: Publisher,
	mut refresh: watch::Receiver<Refresh>,
	mut pages: mpsc::Receiver<String>,
) {
	let mut previous = None;
	let mut cursor: Option<String> = None;
	let mut last = 0;
	let mut retry = ACTIVE_RECHECK;

	loop {
		let signal = cursor.is_none().then(|| *refresh.borrow_and_update());
		let result = match cursor.as_deref().map(WireText::new).transpose() {
			Ok(token) => client
				.timeline(source.work.clone(), thread.clone(), token)
				.await
				.unwrap_or(AgentTimelineResult::Unavailable),
			Err(_) => AgentTimelineResult::Unavailable,
		};

		if let Some(signal) = signal {
			retry = signal.timeline_delay(&result);
		}

		if signal.is_none_or(|s| s.version != last) || previous.as_ref() != Some(&result) {
			if let Some(signal) = signal {
				last = signal.version;
				previous = Some(result.clone());
			}

			events.selected(
				source.generation,
				Event::Timeline {
					work: source.work.as_str().to_owned(),
					thread: thread.as_str().to_owned(),
					cursor,
					result: Box::new(result),
				},
			);
		}

		cursor = tokio::select! {
			Some(older) = pages.recv() => Some(older),
			_ = refresh.changed() => None,
			() = time::sleep(retry) => None,
		};
	}
}

async fn observe(
	client: Arc<AgentClient>,
	source: Source,
	events: Publisher,
	refresh: watch::Sender<Refresh>,
) {
	let mut previous: Option<Vec<AgentLiveMessageDto>> = None;

	loop {
		let (sender, mut updates) = watch::channel(None);
		let observation = client.observe_output(source.work.clone(), sender);
		let receiver = async {
			let mut first = true;

			// Drain the last published update even if the socket closes in the same poll.
			while updates.changed().await.is_ok() {
				let Some(AgentOutputResult::Available { work_id, messages, .. }) =
					updates.borrow_and_update().clone()
				else {
					continue;
				};

				if work_id != source.work {
					continue;
				}
				if output_needs_refresh(previous.as_deref(), &messages, first) {
					refresh.send_modify(|_| {});
				}

				first = false;

				if previous.as_ref() == Some(&messages) {
					continue;
				}

				previous = Some(messages.clone());

				events.selected(
					source.generation,
					Event::Output { work: source.work.as_str().to_owned(), messages },
				);
			}
		};
		let _ = tokio::join!(observation, receiver);

		time::sleep(Duration::from_secs(2)).await;
	}
}

#[cfg(test)]
mod tests {
	use crate::service::view::{
		self, AgentHistoryResult, AgentLiveMessageDto, AgentTimelineResult, Duration, EntityId,
		Refresh,
	};

	#[test]
	fn only_an_idle_conversation_waits_for_the_slow_recheck() {
		let idle = Refresh { version: 0, active: false };
		let active = Refresh { active: true, ..idle };
		let history = AgentHistoryResult::Available {
			missing_folder: None,
			questions: vec![],
			expired_question_ids: vec![],
			questions_truncated: false,
			questions_recovering: false,
			misalignment: None,
			usage: None,
			entries: vec![],
			has_more: false,
			next_before: None,
			live: vec![],
		};
		let mut timeline = AgentTimelineResult::Available {
			work_id: EntityId::new("venue").expect("work"),
			account_id: EntityId::new("account").expect("account"),
			page: serde_json::from_value(serde_json::json!({
				"thread_id":"venue-thread","entries":[],"weather":{}
			}))
			.expect("native page"),
		};

		assert_eq!(idle.history_delay(&history), Duration::from_secs(30));
		assert_eq!(idle.timeline_delay(&timeline), Duration::from_secs(30));
		assert_eq!(active.history_delay(&history), Duration::from_secs(4));
		assert_eq!(active.timeline_delay(&timeline), Duration::from_secs(4));
		assert_eq!(idle.history_delay(&AgentHistoryResult::Unavailable), Duration::from_secs(4));
		assert_eq!(idle.timeline_delay(&AgentTimelineResult::Unavailable), Duration::from_secs(10));

		if let AgentTimelineResult::Available { page, .. } = &mut timeline {
			page.thread_metrics.get_or_insert_default().active_ms = Some(1_000);
		}

		assert_eq!(idle.timeline_delay(&timeline), Duration::from_secs(4));
	}

	#[test]
	fn output_reconnect_and_turn_boundaries_refresh_history_but_deltas_do_not() {
		let message = |turn: &str, text: &str| AgentLiveMessageDto {
			turn_id: turn.into(),
			item_id: "answer".into(),
			kind: Default::default(),
			text: text.into(),
			truncated: false,
		};
		let live = [message("a", "Capacity")];

		assert!(!view::output_needs_refresh(None, &live, true));
		assert!(view::output_needs_refresh(Some(&[]), &live, false));
		assert!(!view::output_needs_refresh(
			Some(&live),
			&[message("a", "Capacity is 80.")],
			false
		));
		assert!(view::output_needs_refresh(Some(&live), &[message("b", "Booked")], false));
		assert!(view::output_needs_refresh(Some(&live), &[], false));
		assert!(view::output_needs_refresh(Some(&[]), &[], true));
	}
}
