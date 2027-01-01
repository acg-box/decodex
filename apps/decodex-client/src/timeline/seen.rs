//! Acknowledge only a completed reply actually shown at the end of the foreground transcript.
use std::{rc::Rc, time::Duration};

use nsh_core::{
	element::desktop,
	prelude::{self, Memo},
};

use crate::{
	Section,
	timeline::{self, Body, Client, Key, Kind, Row, Turn, rail::Viewport},
};
use decodex_protocol::{
	AgentActionDto, AgentClient, AgentDispatchStateDto, AgentReadStateResult, AgentTimelineResult,
	AgentUnreadPosition, EntityId, IdempotencyKey,
};

#[derive(Clone, PartialEq)]
struct Seen {
	runtime: EntityId,
	work: EntityId,
	reply: Turn,
	revision: String,
}

pub(super) fn observe(client: Client, rows: Memo<Vec<Rc<Row>>>, viewport: Viewport) {
	let shown = prelude::computed(move || displayed(client, rows, viewport));

	prelude::effect(move || {
		let (Some(seen), Some(profile)) = (shown.get(), client.profile.get()) else { return };

		// NSH cancels the dwell on navigation, focus loss or a newer revision.
		prelude::spawn(async move {
			prelude::timer(Duration::from_millis(400)).await;

			let target = seen.clone();
			let Ok(Some((api, action))) = crate::background(async move {
				let api = AgentClient::new(profile);
				let action = review(&api, &target).await?;

				Some((api, action))
			})
			.await
			else {
				return;
			};

			if shown.get_untracked().as_ref() != Some(&seen) {
				return;
			}

			let Ok(key) = IdempotencyKey::new(crate::request_id()) else { return };
			// Keep input usable and let the native change notification clear the dot.
			// A conflict leaves the new revision unread. Never replay this write.
			let _ = crate::background(async move { api.execute(action, key).await }).await;

			client.refresh();
		});
	});
}

fn last_reply(rows: &[Rc<Row>], range: Option<(usize, usize)>) -> Option<Turn> {
	let end = rows.len().checked_sub(1)?;
	let (first, last) = range?;
	let row = rows.last()?;
	let (Key::Native(turn, _), Body::Message(item)) = (&row.key, &row.body) else { return None };

	(first <= end
		&& end <= last
		&& item.kind == Kind::Answer
		&& !item.streaming
		&& !item.text.trim().is_empty())
	.then(|| turn.clone())
}

fn displayed(client: Client, rows: Memo<Vec<Rc<Row>>>, viewport: Viewport) -> Option<Seen> {
	if !client.visible.get()
		|| !client.connected.get()
		|| client.section.get() != Section::Chat
		|| client.search.get()
		|| client.browser.is_browsing()
		|| client.browser.reading()
		|| viewport.away.get()
		|| !desktop::window_state().is_some_and(|w| w.visible && w.focused)
	{
		return None;
	}

	let state = client.snapshot.get()?;
	let work = client.selected.get()?;
	let item = state.work_items.iter().find(|w| w.id == work)?;

	if state.connection_initializing
		|| item.dispatch_state != AgentDispatchStateDto::Idle
		|| item.active_turn_id.is_some()
	{
		return None;
	}

	let thread = item.codex_thread_id.as_ref()?;
	let revision = state.unread_threads.get(thread)?;
	let reply = rows.with(|rows| last_reply(rows, viewport.visible.get()))?;

	if reply.thread != *thread
		|| client.timeline.with(|p| timeline::completed_answer(p, thread))? != reply.turn
	{
		return None;
	}

	Some(Seen {
		runtime: state.runtime_source.clone()?,
		work: EntityId::new(work).ok()?,
		reply,
		revision: revision.clone(),
	})
}

fn receipt(seen: &Seen, state: AgentReadStateResult) -> Option<(String, AgentActionDto)> {
	// An explicit "Mark as unread" is a thread-start mark, not a new result.
	let AgentReadStateResult::Available {
		work_id,
		thread_id,
		first_unread: Some(AgentUnreadPosition::Turn { turn_id }),
		revision,
		review_token,
	} = state
	else {
		return None;
	};

	if work_id != seen.work
		|| thread_id.as_str() != seen.reply.thread
		|| revision.as_str() != seen.revision
	{
		return None;
	}

	Some((
		turn_id,
		AgentActionDto::SetThreadReadState {
			work_id,
			thread_id,
			read: true,
			revision,
			review_token,
		},
	))
}

async fn review(api: &AgentClient, seen: &Seen) -> Option<AgentActionDto> {
	let thread = EntityId::new(&seen.reply.thread).ok()?;
	let state = api.read_state(seen.work.clone(), thread.clone()).await.ok()?;
	let (first, action) = receipt(seen, state)?;

	// Several results can share the same first unread position. Check the head only
	// in that case, so a newer unseen reply cannot be cleared by an older transcript.
	if first != seen.reply.turn {
		let AgentTimelineResult::Available { page, .. } =
			api.timeline(seen.work.clone(), thread.clone(), None).await.ok()?
		else {
			return None;
		};

		if timeline::completed_answer(&[page], thread.as_str())? != seen.reply.turn {
			return None;
		}
	}

	Some(action)
}

#[cfg(test)]
mod tests {
	use crate::timeline::seen::{
		self, AgentReadStateResult, AgentUnreadPosition, Body, EntityId, Key, Kind, Rc, Row, Seen,
		Turn,
	};
	use decodex_protocol::WireText;

	#[test]
	fn only_the_displayed_revision_can_clear_a_native_result() {
		let seen = Seen {
			runtime: EntityId::new("runtime").unwrap(),
			work: EntityId::new("books").unwrap(),
			reply: Turn { thread: "ocean".into(), turn: "one".into() },
			revision: "r1".into(),
		};
		let state = |thread: &str, rev: &str, pos| AgentReadStateResult::Available {
			work_id: seen.work.clone(),
			thread_id: EntityId::new(thread).unwrap(),
			first_unread: pos,
			revision: WireText::new(rev).unwrap(),
			review_token: WireText::new("token").unwrap(),
		};
		let result = Some(AgentUnreadPosition::Turn { turn_id: "one".into() });

		assert!(seen::receipt(&seen, state("ocean", "r1", result.clone())).is_some());
		assert!(seen::receipt(&seen, state("ocean", "r2", result.clone())).is_none());
		assert!(seen::receipt(&seen, state("other", "r1", result)).is_none());
		assert!(seen::receipt(&seen, state("ocean", "r1", None)).is_none());
		assert!(
			seen::receipt(&seen, state("ocean", "r1", Some(AgentUnreadPosition::ThreadStart)))
				.is_none()
		);
	}

	#[test]
	fn a_scrolled_away_or_streaming_reply_does_not_count_as_read() {
		let turn = Turn { thread: "ocean".into(), turn: "one".into() };
		let key = Key::Native(turn.clone(), "item".into());
		let row = |streaming| {
			let mut item = super::super::Item::new(key.clone(), Kind::Answer, "Coral reefs");

			item.streaming = streaming;

			Rc::new(Row { key: key.clone(), body: Body::Message(Rc::new(item)), compact: false })
		};

		assert_eq!(seen::last_reply(&[row(false)], None), None);
		assert_eq!(seen::last_reply(&[row(false), row(false)], Some((0, 0))), None);
		assert_eq!(seen::last_reply(&[row(true)], Some((0, 0))), None);
		assert_eq!(seen::last_reply(&[row(false)], Some((0, 0))), Some(turn));
	}
}
