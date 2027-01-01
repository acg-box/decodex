//! Opt-in idle recaps. The service owns inference, including cancellation by request ID.
use std::{collections::BTreeSet, time::Duration};

use nsh_core::{
	platform::Lifecycle,
	prelude::{self, View},
};
use oneshot::error::TryRecvError;
use tokio::{
	sync::{oneshot, oneshot::Receiver},
	time,
};

use crate::{
	composer::voice,
	settings::{
		self, Client,
		connections::{self, ConversationSource},
	},
};
use decodex_protocol::{
	AgentActionDto, AgentClient, AgentCommandResponse, AgentDispatchStateDto, AgentTimelineContent,
	AgentTimelinePage, AgentTimelineResult, EntityId, IdempotencyKey, TaskRecapPhase,
	TaskRecapStatus, WireText,
};

const KEY: &str = "DecodexAutomaticTaskRecaps";
const QUIET: Duration = Duration::from_secs(30 * 60);
const RETRY: Duration = Duration::from_secs(30);

#[derive(Clone, Copy)]
struct Enabled(bool);
impl Default for Enabled {
	fn default() -> Self {
		Self(!settings::isolated() && settings::preference(KEY, None).as_deref() == Some("enabled"))
	}
}

#[derive(Clone, Default)]
struct Last(Option<(ConversationSource, WireText, Vec<String>)>);

#[derive(PartialEq)]
enum Attempt {
	Done,
	Retry,
}

pub(super) fn control() -> View {
	let enabled = prelude::global::<Enabled>();

	settings::toggle(
		"Automatic task recaps",
		if settings::isolated() {
			"Automatic recaps are unavailable in an isolated profile."
		} else {
			"Recap the selected chat after 30 quiet minutes. This uses model quota."
		},
		enabled.get().0,
		!settings::isolated(),
		move |on| {
			settings::preference(KEY, Some(if on { "enabled" } else { "disabled" }));

			enabled.set(Enabled(on));
		},
	)
}

/// A manual recap counts as progress already summarized, even after new input invalidates it.
pub(crate) fn record_recap(client: Client, status: &TaskRecapStatus) {
	if status.phase != TaskRecapPhase::Ready || !prelude::global::<Enabled>().get_untracked().0 {
		return;
	}

	let Some(id) = status.request_id.clone() else { return };
	let Some(source) = prelude::untracked(|| connections::selected_source(client)) else { return };

	if !matches_source(status, &source)
		|| prelude::global::<Last>().with_untracked(|last| {
			last.0.as_ref().is_some_and(|(owner, request, _)| owner == &source && request == &id)
		}) {
		return;
	}

	let mut completed = Vec::new();

	for page in client.timeline.get_untracked().iter().rev() {
		if page.thread_id != source.thread {
			return;
		}
		if collect(page, &mut completed) || page.next_cursor.is_none() {
			prelude::global::<Last>().set(Last(Some((source, id, completed))));

			return;
		}
	}
}

pub(crate) fn observe_recaps(client: Client) {
	if settings::isolated() {
		return;
	}

	// Repeated snapshots of the same quiet conversation leave the deadline intact. A changed
	// source or focus regain drops the timer and the sender for this request only.
	let eligible = prelude::computed(move || quiet_source(client));

	prelude::effect(move || {
		let Some((source, _)) = eligible.get() else { return };

		prelude::spawn(async move {
			prelude::timer(QUIET).await;

			if attempt(source.clone()).await == Attempt::Retry {
				prelude::timer(RETRY).await;

				attempt(source).await;
			}
		});
	});
}

fn quiet_source(client: Client) -> Option<(ConversationSource, i64)> {
	if !prelude::global::<Enabled>().get().0
		|| prelude::lifecycle() == Lifecycle::Active
		|| client.busy.get()
		|| client.pending.get().is_some()
		|| voice::active(client)
		|| voice::in_background(client)
	{
		return None;
	}

	let source = connections::selected_source(client)?;
	let snapshot = client.snapshot.get()?;
	let work = snapshot.work_items.iter().find(|w| w.id == source.work.as_str())?;

	if work.dispatch_state != AgentDispatchStateDto::Idle
		|| work.active_turn_id.is_some()
		|| snapshot.pending_events.iter().any(|e| e.work_item_id == work.id)
		|| snapshot.archived_work_ids.contains(&work.id)
	{
		return None;
	}

	Some((source, work.updated_at_micros))
}

fn has_new_progress(current: &[String], previous: Option<&[String]>) -> bool {
	current.len() >= 3
		&& previous.is_none_or(|prior| current.iter().filter(|id| !prior.contains(id)).count() >= 2)
}

fn matches_source(status: &TaskRecapStatus, source: &ConversationSource) -> bool {
	status.is_valid()
		&& status.work_id == source.work
		&& status.thread_id.as_ref().is_none_or(|thread| thread.as_str() == source.thread)
}

fn collect(page: &AgentTimelinePage, completed: &mut Vec<String>) -> bool {
	for entry in page.entries.iter().rev() {
		if let AgentTimelineContent::TurnBoundary {
			turn_id,
			completed: true,
			status: Some(status),
			..
		} = &entry.content
			&& status == "completed"
			&& !completed.contains(turn_id)
		{
			completed.push(turn_id.clone());

			if completed.len() == 3 {
				return true;
			}
		}
	}

	false
}

async fn attempt(source: ConversationSource) -> Attempt {
	let read = source.clone();
	let Ok(Some((turns, status))) = crate::background(async move {
		time::timeout(Duration::from_secs(25), progress(&read)).await.ok().flatten()
	})
	.await
	else {
		return Attempt::Retry;
	};

	if matches!(status.phase, TaskRecapPhase::Pending | TaskRecapPhase::Cancelling) {
		return Attempt::Done;
	}

	let last = prelude::global::<Last>();
	let baseline = last.get_untracked().0.filter(|(owner, _, _)| *owner == source);

	if status.phase == TaskRecapPhase::Ready
		&& let Some(request) = status.request_id
		&& baseline.as_ref().is_none_or(|(_, previous, _)| previous != &request)
	{
		last.set(Last(Some((source, request, turns))));

		return Attempt::Done;
	}
	if !has_new_progress(&turns, baseline.as_ref().map(|(_, _, ids)| ids.as_slice())) {
		return Attempt::Done;
	}

	let (keep, cancelled) = oneshot::channel();
	let target = source.clone();
	let result = crate::background(async move { generate(target, cancelled).await }).await;

	drop(keep);

	match result {
		Ok(Some((id, TaskRecapPhase::Ready))) => last.set(Last(Some((source, id, turns)))),
		Ok(Some((_, TaskRecapPhase::Failed))) => return Attempt::Retry,
		// Never replay an uncertain command or a cancellation.
		_ => {},
	}

	Attempt::Done
}

async fn progress(source: &ConversationSource) -> Option<(Vec<String>, TaskRecapStatus)> {
	let api = AgentClient::new(source.profile.clone());
	let thread = EntityId::new(&source.thread).ok()?;
	let mut cursor = None;
	let mut seen = BTreeSet::new();
	let mut account = None;
	let mut completed = Vec::new();

	for _ in 0..8 {
		let result = api.timeline(source.work.clone(), thread.clone(), cursor).await.ok()?;
		let AgentTimelineResult::Available { work_id, account_id, page } = result else {
			return None;
		};

		if work_id != source.work
			|| page.thread_id != source.thread
			|| account.as_ref().is_some_and(|id| id != &account_id)
		{
			return None;
		}

		account = Some(account_id);

		if collect(&page, &mut completed) || page.next_cursor.is_none() {
			let status = api.recap(source.work.clone()).await.ok()?;

			return matches_source(&status, source).then_some((completed, status));
		}

		let next = page.next_cursor?;

		if !seen.insert(next.clone()) {
			return None;
		}

		cursor = Some(WireText::new(next).ok()?);
	}

	None
}

async fn generate(
	source: ConversationSource,
	mut cancelled: Receiver<()>,
) -> Option<(WireText, TaskRecapPhase)> {
	let api = AgentClient::new(source.profile.clone());
	let key = IdempotencyKey::new(crate::request_id()).ok()?;
	let id = WireText::new(key.as_str()).ok()?;
	let command = AgentActionDto::GenerateRecap {
		work_id: source.work.clone(),
		thread_id: WireText::new(&source.thread).ok()?,
	};

	if cancelled.try_recv() != Err(TryRecvError::Empty) {
		return None;
	}

	match api.execute(command, key).await {
		Ok(AgentCommandResponse::Rejected { .. }) => return None,
		Ok(AgentCommandResponse::Accepted { work_id }) if work_id != source.work => return None,
		_ => {},
	}

	loop {
		tokio::select! {
			biased;

			_ = &mut cancelled => {
				let cancel = AgentActionDto::CancelRecap { work_id: source.work, request_id: id };
				let _ = api.execute(cancel, IdempotencyKey::new(crate::request_id()).ok()?).await;

				return None;
			}

			_ = time::sleep(Duration::from_secs(1)) => {}
		}

		let Ok(state) = api.recap(source.work.clone()).await else { continue };

		if !matches_source(&state, &source) || state.request_id.as_ref() != Some(&id) {
			return None;
		}
		if !matches!(state.phase, TaskRecapPhase::Pending | TaskRecapPhase::Cancelling) {
			return Some((id, state.phase));
		}
	}
}

#[cfg(test)]
mod tests {
	use crate::settings::recaps::{self, Enabled};

	#[test]
	fn only_recap_three_completed_turns_and_then_two_new_ones() {
		let ids = ["third".to_owned(), "second".to_owned(), "first".to_owned()];

		assert!(!recaps::has_new_progress(&ids[..2], None));
		assert!(recaps::has_new_progress(&ids, None));
		assert!(!recaps::has_new_progress(&ids, Some(&ids[1..])));
		assert!(recaps::has_new_progress(&ids, Some(&ids[2..])));
	}

	#[test]
	fn isolated_profiles_never_enable_inference() {
		assert!(!Enabled::default().0);
	}
}
