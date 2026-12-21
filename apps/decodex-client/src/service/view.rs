//! All reads for the visible conversation share one cancellable source binding.
use std::{sync::Arc, time::Duration};

use decodex_protocol::{
	AgentClient, AgentHistoryResult, AgentOutputResult, AgentSnapshotDto, AgentTimelineResult,
	EntityId, WireText,
};
use tokio::{
	sync::{mpsc, watch},
	task::JoinSet,
	time,
};

use super::{Event, Publisher};

#[derive(Clone, PartialEq, Eq)]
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
	) -> Option<Self> {
		if snapshot.archived_work_ids.contains(work)
			|| snapshot.connection_initializing && snapshot.runtime_source.is_none()
		{
			return None;
		}
		let item = snapshot.work_items.iter().find(|item| item.id == work)?;
		Some(Self {
			generation,
			runtime: snapshot.runtime_source.clone(),
			work: EntityId::new(work).ok()?,
			thread: item.codex_thread_id.as_deref().map(EntityId::new).transpose().ok()?,
		})
	}
}

pub(super) struct View {
	pub(super) source: Source,
	refresh: watch::Sender<u64>,
	older: mpsc::Sender<String>,
	// Dropping JoinSet aborts all child reads. No mutation is tied to a window selection.
	_reads: JoinSet<()>,
}

impl View {
	pub(super) fn open(source: Source, client: &Arc<AgentClient>, events: &Publisher) -> Self {
		let (refresh, signal) = watch::channel(0);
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

	pub(super) fn refresh(&self, force: bool) {
		self.refresh.send_modify(|id| {
			if force {
				*id = id.wrapping_add(1);
			}
		});
	}

	pub(super) fn older(&self, cursor: String) {
		let _ = self.older.try_send(cursor);
	}
}

async fn history(
	client: Arc<AgentClient>,
	source: Source,
	events: Publisher,
	mut refresh: watch::Receiver<u64>,
) {
	let mut previous = None;
	let mut last = 0;
	loop {
		let version = *refresh.borrow_and_update();
		let result =
			client.history(source.work.clone()).await.unwrap_or(AgentHistoryResult::Unavailable);
		if previous.as_ref() != Some(&result) || last != version {
			events.selected(
				source.generation,
				Event::History {
					work: source.work.as_str().to_owned(),
					result: Box::new(result.clone()),
				},
			);
			previous = Some(result);
			last = version;
		}
		tokio::select! {
			_ = refresh.changed() => {},
			() = time::sleep(Duration::from_secs(4)) => {},
		}
	}
}

async fn timeline(
	client: Arc<AgentClient>,
	source: Source,
	thread: EntityId,
	events: Publisher,
	mut refresh: watch::Receiver<u64>,
	mut pages: mpsc::Receiver<String>,
) {
	let mut previous = None;
	let mut cursor: Option<String> = None;
	let mut last = 0;
	loop {
		let version = if cursor.is_none() { *refresh.borrow_and_update() } else { last };
		let result = match cursor.as_deref().map(WireText::new).transpose() {
			Ok(token) => client
				.timeline(source.work.clone(), thread.clone(), token)
				.await
				.unwrap_or(AgentTimelineResult::Unavailable),
			Err(_) => AgentTimelineResult::Unavailable,
		};
		let retry = match &result {
			AgentTimelineResult::Available { .. } => 4,
			AgentTimelineResult::Unsupported | AgentTimelineResult::Summary { .. } => 30,
			_ => 10,
		};
		if cursor.is_some() || previous.as_ref() != Some(&result) || version != last {
			if cursor.is_none() {
				last = version;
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
			() = time::sleep(Duration::from_secs(retry)) => None,
		};
	}
}

async fn observe(
	client: Arc<AgentClient>,
	source: Source,
	events: Publisher,
	refresh: watch::Sender<u64>,
) {
	let mut previous = None;
	loop {
		let (sender, mut updates) = watch::channel(None);
		let observation = client.observe_output(source.work.clone(), sender);
		let receiver = async {
			// Drain the last published update even if the socket closes in the same poll.
			while updates.changed().await.is_ok() {
				let Some(AgentOutputResult::Available { work_id, messages, .. }) =
					updates.borrow_and_update().clone()
				else {
					continue;
				};
				if work_id != source.work || previous.as_ref() == Some(&messages) {
					continue;
				}
				if messages.is_empty() && previous.is_some() {
					// The live stream may end before the completed item reaches the page.
					refresh.send_modify(|_| {});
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
