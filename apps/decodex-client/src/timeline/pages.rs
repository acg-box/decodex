//! Apply selected reads without mixing native positions, local layout indices or account sources.
use std::rc::Rc;

use nsh_core::prelude::{self, Interactive, Memo, ParentElement, Signal, Styled, View};

use crate::{Client, settings};
use decodex_protocol::{
	AgentClient, AgentCollaborationDto, AgentHistoryResult, AgentLiveMessageDto,
	AgentTimelineContent, AgentTimelineEntry, AgentTimelinePage, AgentTimelineResult, EntityId,
};

type History = Option<Rc<AgentHistoryResult>>;

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) enum Mode {
	#[default]
	Native,
	Timeline(EntityId),
	Saved(EntityId),
	Summary(EntityId),
	Fallback(&'static str),
}
impl Mode {
	pub(crate) fn account(&self) -> Option<&EntityId> {
		match self {
			Self::Timeline(account) | Self::Saved(account) | Self::Summary(account) =>
				Some(account),
			Self::Native | Self::Fallback(_) => None,
		}
	}
}

pub(super) fn local_history(client: Client, older: Signal<History>) -> Memo<History> {
	prelude::computed(move || {
		let head = client.history.get()?;

		if client.timeline.with(|pages| pages.is_empty())
			&& let Some(prefix) = older.get()
			&& let Some(joined) = extend(&prefix, head.clone(), None)
		{
			return Some(joined);
		}

		Some(head)
	})
}

pub(super) fn local_button(client: Client, older: Signal<History>, head: History) -> Option<View> {
	let head = head?;
	let AgentHistoryResult::Available { next_before: Some(before), .. } = head.as_ref() else {
		return None;
	};
	let before = *before;
	let work = EntityId::new(client.selected.get()?).ok()?;
	let loading = prelude::signal(false);

	Some(
		super::control("Show earlier messages")
			.h(prelude::px(28.))
			.px(prelude::px(10.))
			.on_press(move || {
				if loading.get_untracked() {
					return;
				}

				let Some(profile) = client.profile.get() else {
					client.chat_error("Reconnect to load earlier messages.".into());

					return;
				};

				loading.set(true);

				let work = work.clone();
				let head = head.clone();

				prelude::spawn(async move {
					let result = crate::background(async move {
						AgentClient::new(profile).history_page(work, Some(before)).await
					})
					.await;

					loading.set(false);

					if let Ok(Ok(page)) = result
						&& let Some(joined) = extend(&page, head, Some(before))
					{
						older.set(Some(joined));
					} else {
						client.chat_error("Earlier messages could not load. Try again.".into());
					}
				});
			})
			.child(
				prelude::text(move || {
					if loading.get() {
						"Loading earlier messages…"
					} else {
						"Show earlier messages"
					}
				})
				.text_size(prelude::px(11.))
				.text_color(|| prelude::rgb(settings::muted())),
			),
	)
}

/// Keep loaded native positions and their origin while the Assistant's new head loads.
/// Saved pages use local layout indices, so they must be read again.
pub(crate) fn renew(client: Client, old: &str, new: &str) -> bool {
	if !matches!(client.timeline_mode.get_untracked(), Mode::Timeline(_)) {
		return false;
	}

	let mut pages = client.timeline.get_untracked();

	if pages.is_empty() || pages.iter().any(|p| p.thread_id != old) {
		return false;
	}

	for page in Rc::make_mut(&mut pages) {
		if let Some(cursor) = page.next_cursor.as_deref() {
			let Some((source, token)) = AgentTimelinePage::cursor_source(old, Some(cursor)) else {
				return false;
			};

			page.next_cursor =
				Some(AgentTimelinePage::assistant_cursor(new, &source, token.as_deref()));
		}

		for entry in &page.entries {
			page.source_threads.entry(entry.position).or_insert_with(|| old.to_owned());
		}

		page.thread_id = new.to_owned();
		page.thread_token_total = None;
		page.thread_token_breakdown = None;
		page.thread_metrics = None;
		page.safety_buffering_turn_id = None;
	}

	client.timeline.set(pages);

	true
}

// Pages can start with items inherited from the parent of a native fork.
// Progress, the collaboration pane and suggestions all refer to this chat.
pub(crate) fn own_entries<'a>(
	pages: &'a [AgentTimelinePage],
	thread: &'a str,
) -> impl DoubleEndedIterator<Item = &'a AgentTimelineContent> {
	pages.iter().filter(move |page| page.thread_id == thread).flat_map(move |page| {
		page.entries
			.iter()
			.filter(move |e| page.source_threads.get(&e.position).is_none_or(|id| id == thread))
			.map(|e| &e.content)
	})
}

/// A fork can continue through a completed turn in this conversation only.
/// The oldest loaded page can end in the middle of that turn.
pub(crate) fn latest_input<'a>(
	pages: &'a [AgentTimelinePage],
	thread: &'a str,
) -> Option<(&'a str, &'a str)> {
	let turn = own_entries(pages, thread).rev().find_map(|entry| match entry {
		AgentTimelineContent::TurnBoundary { turn_id, completed: true, .. } => Some(turn_id),
		_ => None,
	})?;

	own_entries(pages, thread).find_map(|entry| match entry {
		AgentTimelineContent::Item { turn_id, item_id, kind, .. }
			if turn_id == turn && kind == "userMessage" =>
			Some((turn_id.as_str(), item_id.as_str())),
		_ => None,
	})
}

pub(crate) fn latest_discussion(
	pages: &[AgentTimelinePage],
) -> impl Iterator<Item = (&str, &str, &AgentCollaborationDto)> {
	let thread = pages.last().map_or("", |p| p.thread_id.as_str());
	let calls =
		move || {
			own_entries(pages, thread).rev().filter_map(move |content| {
				let AgentTimelineContent::Item {
					turn_id, item_id, collaboration: Some(call), ..
				} = content
				else {
					return None;
				};

				(call.sender_thread_id == thread && !call.receiver_thread_ids.is_empty())
					.then_some((turn_id.as_str(), item_id.as_str(), call))
			})
		};
	let latest = calls().next().map(|(turn, ..)| turn);

	calls().take_while(move |(turn, ..)| Some(*turn) == latest)
}

pub(crate) fn completed_answer(pages: &[AgentTimelinePage], thread: &str) -> Option<String> {
	let mut recent = own_entries(pages, thread).rev();
	let AgentTimelineContent::TurnBoundary {
		turn_id: id, completed: true, status, work_links, ..
	} = recent.next()?
	else {
		return None;
	};

	// A Work action already supplies the next step. A sample has no way to know
	// whether the user has reviewed a plan or saved an observation in the client.
	if status.as_deref() != Some("completed") || !work_links.is_empty() {
		return None;
	}

	let final_text =
		recent.take_while(|e| !matches!(e, AgentTimelineContent::TurnBoundary { .. })).any(|e| {
			let AgentTimelineContent::Item { turn_id, kind, text, phase, .. } = e else {
				return false;
			};

			turn_id == id
				&& kind == "agentMessage"
				&& phase.as_deref().is_none_or(|p| p == "final_answer")
				&& !text.trim().is_empty()
		});

	final_text.then(|| id.clone())
}

/// A page can include a parent fork or an older Assistant context reusing a turn ID.
pub(crate) fn turn_ended(page: &AgentTimelinePage, turn: &str) -> bool {
	(page.terminal_turns.contains_key(turn) && page.turn_source(turn) == Some(&page.thread_id))
		|| page.entries.iter().rev().any(|entry| {
			matches!(&entry.content, AgentTimelineContent::TurnBoundary { turn_id, completed: true, .. }
				if turn_id == turn && page.source_threads.get(&entry.position)
					.is_none_or(|source| *source == page.thread_id))
		})
}

pub(crate) fn receive(
	client: Client,
	work: &str,
	thread: &str,
	cursor: Option<&str>,
	result: AgentTimelineResult,
) {
	let current = client.snapshot.with_untracked(|snapshot| {
		snapshot.as_ref().is_some_and(|snapshot| {
			snapshot
				.work_items
				.iter()
				.any(|w| w.id == work && w.codex_thread_id.as_deref() == Some(thread))
		})
	});

	if !current {
		return;
	}

	let unavailable = match &result {
		AgentTimelineResult::Unsupported => Some("This conversation supports local history only."),
		AgentTimelineResult::CapacityExceeded =>
			Some("The conversation is too large to load. Showing local history."),
		AgentTimelineResult::Unavailable =>
			Some("The full conversation is unavailable. Showing local history."),
		_ => None,
	};
	let Some((mode, page)) = read(work, thread, result) else {
		if cursor.is_some() {
			client.chat_error("Earlier messages could not load. Try again.".into());
		} else if let Some(reason) = unavailable
			&& client.timeline.with_untracked(|pages| pages.is_empty())
		{
			client.timeline_mode.set(Mode::Fallback(reason));
		}

		return;
	};
	let previous = client.timeline_mode.get_untracked();
	let mut pages = client.timeline.get_untracked();

	if previous != mode {
		if cursor.is_some() {
			return;
		}
		if matches!((&previous, &mode), (Mode::Timeline(a) | Mode::Saved(a), Mode::Summary(b)) if a == b)
			&& !pages.is_empty()
		{
			return;
		}
		if previous.account().zip(mode.account()).is_some_and(|(a, b)| a != b) {
			client.live.set(Rc::default());
			client.history.set(None);
			client.refresh();
		}

		pages = Rc::default();
	}
	if matches!(mode, Mode::Summary(_)) {
		pages = Rc::default();
	}

	let native = matches!(mode, Mode::Timeline(_));

	if !merge(Rc::make_mut(&mut pages), cursor, page, native) {
		client.chat_error(
			"This history page is no longer available. Refresh the conversation.".into(),
		);

		return;
	}
	if cursor.is_none()
		&& let Some(page) = pages.last()
	{
		let mut live = client.live.get_untracked();

		if !live.is_empty() {
			retire(Rc::make_mut(&mut live), page);

			client.live.set(live);
		}
	}

	client.timeline_mode.set(mode);
	client.timeline.set(pages);
}

// A local service cursor is an exclusive saved event ID. Keep the latest usage, live drafts
// and questions on the fresh head. Reuse an older prefix only while there is no gap.
fn extend(
	older: &AgentHistoryResult,
	mut head: Rc<AgentHistoryResult>,
	before: Option<i64>,
) -> Option<Rc<AgentHistoryResult>> {
	let AgentHistoryResult::Available { entries: prefix, next_before, has_more, .. } = older else {
		return None;
	};
	let AgentHistoryResult::Available { entries, next_before: cursor, has_more: limited, .. } =
		Rc::make_mut(&mut head)
	else {
		return None;
	};
	let first = entries.first()?.id;
	let keep = match before {
		Some(before)
			if Some(before) == *cursor
				&& before == first
				&& prefix.last().is_some_and(|item| item.id < before)
				&& next_before.is_none_or(|next| next < before) =>
			prefix.len(),
		Some(_) => return None,
		None => prefix.iter().position(|item| item.id == first)?,
	};

	entries.splice(..0, prefix[..keep].iter().cloned());

	*cursor = *next_before;
	*limited = *has_more;

	Some(head)
}

fn local_page(thread_id: String, items: Vec<AgentTimelineContent>) -> AgentTimelinePage {
	// These indices are solely for layout. Only the service's opaque cursor is returned to it.
	let entries = items
		.into_iter()
		.enumerate()
		.map(|(i, content)| AgentTimelineEntry { position: i as u64, content })
		.collect();

	AgentTimelinePage {
		thread_id,
		entries,
		source_threads: Default::default(),
		observed_activities: Vec::new(),
		thread_token_total: None,
		thread_token_breakdown: None,
		thread_metrics: None,
		safety_buffering_turn_id: None,
		terminal_turns: Default::default(),
		scheduled_followup_turns: Default::default(),
		next_cursor: None,
		weather: Default::default(),
		active_realtime_session_at_page_start: None,
	}
}

fn read(
	work: &str,
	thread: &str,
	result: AgentTimelineResult,
) -> Option<(Mode, AgentTimelinePage)> {
	match result {
		AgentTimelineResult::Available { work_id, account_id, page }
			if work_id.as_str() == work && page.thread_id == thread =>
			Some((Mode::Timeline(account_id), page)),
		AgentTimelineResult::Saved {
			work_id,
			account_id,
			thread_id,
			items,
			observed_activities,
			scheduled_followup_turns,
			next_cursor,
		} if work_id.as_str() == work && thread_id == thread => {
			let mut page = local_page(thread_id, items);

			page.observed_activities = observed_activities;
			page.scheduled_followup_turns = scheduled_followup_turns;
			page.next_cursor = next_cursor;

			Some((Mode::Saved(account_id), page))
		},
		AgentTimelineResult::Summary { work_id, thread_id, account_id, mut items }
			if work_id.as_str() == work && thread_id == thread =>
		{
			// A summary cannot establish completion or retire a live draft.
			items.retain(|item| !matches!(item, AgentTimelineContent::TurnBoundary { .. }));

			Some((Mode::Summary(account_id), local_page(thread_id, items)))
		},
		_ => None,
	}
}

fn identity(entry: &AgentTimelineEntry) -> (u8, &str, &str) {
	match &entry.content {
		AgentTimelineContent::Item { turn_id, item_id, .. } => (1, turn_id, item_id),
		AgentTimelineContent::TurnBoundary { turn_id, completed, .. } =>
			(if *completed { 3 } else { 0 }, turn_id, ""),
		AgentTimelineContent::Speech { session_id, item_id, .. }
		| AgentTimelineContent::VoiceBoundary { session_id, item_id, .. }
		| AgentTimelineContent::Promotion { session_id, item_id, .. } => (2, session_id, item_id),
	}
}

fn same_item(
	old: &AgentTimelinePage,
	a: &AgentTimelineEntry,
	new: &AgentTimelinePage,
	b: &AgentTimelineEntry,
	native: bool,
) -> bool {
	identity(a) == identity(b)
		&& (!native
			|| a.position == b.position
				&& old.source_threads.get(&a.position).unwrap_or(&old.thread_id)
					== new.source_threads.get(&b.position).unwrap_or(&new.thread_id))
}

fn overlap(
	pages: &[AgentTimelinePage],
	page: &AgentTimelinePage,
	native: bool,
) -> Option<(usize, usize)> {
	let first = page.entries.first()?;
	let (index, at) = pages.iter().enumerate().rev().find_map(|(i, old)| {
		let at = old.entries.iter().position(|item| same_item(old, item, page, first, native))?;

		Some((i, at))
	})?;
	let mut incoming = page.entries.iter();

	for (offset, old) in pages[index..].iter().enumerate() {
		let start = if offset == 0 { at } else { 0 };

		if old.thread_id != page.thread_id {
			return None;
		}

		for item in &old.entries[start..] {
			if !same_item(old, item, page, incoming.next()?, native) {
				return None;
			}
		}
	}

	Some((index, at))
}

fn merge(
	pages: &mut Vec<AgentTimelinePage>,
	cursor: Option<&str>,
	page: AgentTimelinePage,
	native: bool,
) -> bool {
	if let Some(cursor) = cursor {
		let Some(first) = pages.first() else { return false };

		if first.thread_id != page.thread_id
			|| first.next_cursor.as_deref() != Some(cursor)
			|| page
				.next_cursor
				.as_ref()
				.is_some_and(|next| pages.iter().any(|p| p.next_cursor.as_ref() == Some(next)))
			|| page.entries.is_empty() && page.next_cursor.is_some()
			|| native
				&& page
					.entries
					.last()
					.zip(first.entries.first())
					.is_some_and(|(a, b)| a.position > b.position)
		{
			return false;
		}

		pages.insert(0, page);

		return true;
	}
	// A fresh Assistant head may overlap several loaded pages. Keep the prefix only
	// when all overlapping entries agree, including native positions and origins.
	if let Some((index, at)) = overlap(pages, &page, native) {
		pages.truncate(index + usize::from(at > 0));

		if at > 0 {
			pages[index].entries.truncate(at);
		}
	} else {
		pages.clear();
	}

	pages.push(page);

	true
}

fn retire(live: &mut Vec<AgentLiveMessageDto>, page: &AgentTimelinePage) {
	live.retain(|message| !turn_ended(page, &message.turn_id));
}

#[cfg(test)]
#[path = "tests.rs"]
pub(super) mod tests;
