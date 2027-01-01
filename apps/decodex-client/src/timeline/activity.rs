//! Project Codex's public turn state into the same action as the active transcript.
use std::{
	cell::RefCell,
	rc::Rc,
	time::{Duration, Instant},
};

use nsh_core::prelude::{self, Memo};

use crate::{
	cloudlet::State,
	requests,
	timeline::{Client, Current, Saved, Turn},
};
use decodex_protocol::{
	AgentDispatchStateDto, AgentHistoryResult, AgentLiveMessageDto, AgentLiveMessageKind,
	AgentRequestResult, AgentTimelineContent, AgentTimelinePage,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Status {
	pub action: State,
	pub pose: State,
	pub label: &'static str,
	pub started: Instant,
}
impl Status {
	pub fn sweeps(self) -> bool {
		!matches!(self.pose, State::Attention | State::Still | State::Done)
	}
}

// A running tool has no native timeline position until Codex saves the item.
// The pinned status line must also consult the observed call for this turn.
pub(super) fn assignment(page: &AgentTimelinePage, thread: &str, turn: &str) -> Option<String> {
	if page.turn_source(turn) != Some(thread)
		|| page.terminal_turns.contains_key(turn)
		|| page.safety_buffering_turn_id.as_deref() == Some(turn)
	{
		return None;
	}

	let native = page.entries.iter().rev().filter_map(|entry| match &entry.content {
		AgentTimelineContent::Item { turn_id, activity: Some(a), .. } if turn_id == turn => Some(a),
		_ => None,
	});

	native.chain(page.observed_activities.iter().rev()).find_map(|a| {
		(a.turn_id == turn
			&& a.kind == "mcpToolCall"
			&& a.detail == "decodex/work_manage"
			&& a.status == "running")
			.then(|| a.mcp_progress.clone().unwrap_or_else(|| a.label.clone()))
	})
}

pub(super) fn status(
	client: Client,
	saved: Memo<Rc<Saved>>,
	source: Memo<Current>,
) -> Memo<Option<Status>> {
	let clock = RefCell::new(None);
	let slow_start = prelude::signal(false);

	prelude::effect(move || {
		slow_start.set(false);

		if matches!(source.get(), Some((None, AgentDispatchStateDto::Dispatching, None))) {
			// The native thread can be waiting on system UI before it accepts any input.
			// The source owns this timeout. A thread acknowledgement cancels it.
			prelude::set_timeout(Duration::from_secs(10), move || slow_start.set(true));
		}
	});

	prelude::computed(move || {
		let (thread, dispatch, active) = source.get()?;
		let (action, label) = match dispatch {
			AgentDispatchStateDto::Idle => {
				clock.take();

				return None;
			},
			AgentDispatchStateDto::Dispatching if thread.is_none() && slow_start.get() =>
				(State::Waiting, "Waiting for Codex. Check for a macOS permission prompt."),
			AgentDispatchStateDto::Dispatching if thread.is_none() =>
				(State::Working, "Starting Codex…"),
			AgentDispatchStateDto::Dispatching => (State::Working, "Sending…"),
			AgentDispatchStateDto::Unknown if thread.is_none() && active.is_none() =>
				(State::Attention, "Codex did not finish starting."),
			AgentDispatchStateDto::Unknown => (
				State::Attention,
				"Delivery is unconfirmed. Check the conversation before resending.",
			),
			AgentDispatchStateDto::Running => {
				if let (Some(thread), Some(turn)) = (thread.clone(), active.clone())
					&& saved.with(|s| s.closed.contains(&Turn { thread, turn }))
				{
					clock.take();

					return None;
				}

				let pages = client.timeline.get();
				let request=client.request.with(|r|r.as_ref().is_some_and(|(_,r)|matches!(r.as_ref(), AgentRequestResult::Available{work_id,..} if client.selected.with(|id| id.as_ref()==Some(work_id)))));
				let action = if request || requests::question(client).is_some() {
					State::Attention
				} else if let Some(turn) = active.as_deref() {
					let history = client.history.get();
					let fallback = match history.as_deref() {
						Some(AgentHistoryResult::Available { live, .. }) => live.as_slice(),
						_ => &[],
					};

					activity(&pages, thread.as_deref(), turn, &client.live.get(), fallback)
				} else {
					State::Working
				};
				let buffering = action != State::Attention
					&& active.as_ref().is_some_and(|id| {
						pages
							.last()
							.is_some_and(|page| page.safety_buffering_turn_id.as_ref() == Some(id))
					});

				if buffering {
					(State::Inspecting, "Checking the response…")
				} else {
					(action, action.label())
				}
			},
		};
		let key = (thread, active, action);
		let mut clock = clock.borrow_mut();

		if clock.as_ref().is_none_or(|(old, _)| old != &key) {
			*clock = Some((key, Instant::now()));
		}

		Some(Status { action, pose: action, label, started: clock.as_ref()?.1 })
	})
}

fn tool_action(kind: &str, read_only: Option<bool>, collaboration: Option<&str>) -> State {
	match collaboration {
		Some("wait") => State::Waiting,
		Some("sendInput" | "subAgentActivity/interacted" | "spawnAgent" | "resumeAgent") =>
			State::Handoff,
		_ => match kind {
			"fileChange" => State::Writing,
			"webSearch" => State::Reading,
			"imageView" => State::Inspecting,
			"mcpToolCall" | "dynamicToolCall" if read_only == Some(true) => State::Reading,
			_ => State::Working,
		},
	}
}

fn activity(
	pages: &[AgentTimelinePage],
	thread: Option<&str>,
	turn: &str,
	live: &[AgentLiveMessageDto],
	saved: &[AgentLiveMessageDto],
) -> State {
	let native = || {
		pages.iter().rev().flat_map(|page| {
			let current = thread.unwrap_or(&page.thread_id);

			page.entries.iter().rev().filter_map(move |e| {
				(page.source_threads.get(&e.position).unwrap_or(&page.thread_id) == current)
					.then_some(&e.content)
			})
		})
	};

	for entry in native() {
		if let AgentTimelineContent::Item { turn_id, activity: Some(action), collaboration, .. } =
			entry
			&& turn_id == turn
			&& matches!(action.status.as_str(), "running" | "inProgress")
		{
			return tool_action(
				&action.kind,
				action.read_only_hint,
				collaboration.as_ref().map(|c| c.tool.as_str()),
			);
		}
	}

	// Both sources are complete snapshots. A saved item supersedes its own live draft.
	let drafts = if live.iter().any(|m| m.turn_id == turn) { live } else { saved };

	drafts
		.iter()
		.rev()
		.find(|m| {
			m.turn_id == turn
				&& !native().any(
					|e| matches!(e,AgentTimelineContent::Item{turn_id,item_id,..} if turn_id==turn && item_id==&m.item_id),
				)
		})
		.map_or(State::Working, |m| match m.kind {
			AgentLiveMessageKind::ReasoningSummary | AgentLiveMessageKind::Plan => State::Thinking,
			AgentLiveMessageKind::AgentMessage => State::Writing,
		})
}

#[cfg(test)]
mod tests {
	use crate::timeline::activity::{self, AgentLiveMessageDto, AgentLiveMessageKind, State};
	#[test]
	fn typed_activities_pick_the_prop_and_collaboration_takes_priority() {
		assert_eq!(activity::tool_action("webSearch", None, None), State::Reading);
		assert_eq!(activity::tool_action("fileChange", None, None), State::Writing);
		assert_eq!(activity::tool_action("imageView", None, None), State::Inspecting);
		assert_eq!(activity::tool_action("dynamicToolCall", Some(true), None), State::Reading);
		assert_eq!(activity::tool_action("mcpToolCall", Some(false), None), State::Working);
		assert_eq!(
			activity::tool_action("dynamicToolCall", Some(true), Some("wait")),
			State::Waiting
		);

		for tool in ["spawnAgent", "resumeAgent", "sendInput", "subAgentActivity/interacted"] {
			assert_eq!(activity::tool_action("collabToolCall", None, Some(tool)), State::Handoff);
		}
	}
	#[test]
	fn use_only_live_drafts_for_the_active_turn() {
		let draft = |turn: &str, kind| AgentLiveMessageDto {
			turn_id: turn.into(),
			item_id: "1".into(),
			kind,
			text: "partial".into(),
			truncated: false,
		};
		let summary = [draft("active", AgentLiveMessageKind::ReasoningSummary)];
		let live = [draft("active", AgentLiveMessageKind::AgentMessage)];

		assert_eq!(activity::activity(&[], None, "active", &[], &summary), State::Thinking);
		assert_eq!(activity::activity(&[], None, "active", &live, &summary), State::Writing);
		assert_eq!(activity::activity(&[], None, "next", &live, &summary), State::Working);
	}
}
