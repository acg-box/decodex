//! Native timeline page state. Native IDs remain distinct from local inbox row IDs.
#[path = "agent_timeline_completion.rs"] mod completion;
#[path = "agent_timeline_find.rs"] mod find;
#[path = "agent_timeline_groups.rs"] mod groups;
#[path = "agent_timeline_inputs.rs"] mod inputs;
#[path = "agent_timeline_media.rs"] mod media;
#[path = "agent_timeline_motion.rs"] mod motion;
#[path = "agent_timeline_receipts.rs"] mod receipts;
#[path = "agent_timeline_render.rs"] mod render;
#[path = "agent_timeline_schedule.rs"] mod schedule;
#[path = "agent_timeline_scroll.rs"] mod scroll;
#[path = "agent_timeline_waits.rs"] mod waits;

pub(super) use self::{
	find::{ContextReveal, context_expand_control},
	render::activity_label,
};

use std::{
	borrow::Cow,
	cell::{Cell, RefCell},
	collections::{BTreeMap, BTreeSet},
	mem,
	rc::Rc,
	time::Duration,
};

use gpui::{AnyElement, Div, FocusHandle, Role, StatefulInteractiveElement as _};
use serde_json::Value;
use tokio::runtime::Builder;

#[cfg(test)] use crate::shell::agent_surface::AgentSnapshotResult;
#[cfg(test)] use crate::shell::agent_surface::wire_test_support;
use crate::{
	frame_trace,
	shell::{
		CloseFind,
		agent_surface::{
			self, AgentClient, AgentHistoryResult, AgentSurface, AgentWorkItemDto, Context,
			EntityId, FluentBuilder, InteractiveElement, IntoElement, ParentElement, SharedString,
			Styled, StyledImage, Task, WireText, auth_recovery_entry, markdown,
			voice::{
				VoiceTimeline,
				history::{self, Conversation, VoiceBlock},
			},
		},
	},
	ui_cloudlet::State,
	ui_feedback::{self, Feedback},
	ui_loading::{self, ContentArrival},
	ui_motion,
	ui_theme::{self, ACCENT, PROCESS_CONTENT_GAP, PROCESS_STEP_GAP, typography},
};
use completion::{Closing, Completion, Completions};
use decodex_protocol::{
	AgentActivityDto, AgentLiveMessageKind, AgentRequestResult, AgentSnapshotDto,
	AgentTimelineContent, AgentTimelineEntry, AgentTimelineError, AgentTimelinePage,
	AgentTimelineResult, AgentTimelineTurnOutcome, ItemContextRequest, WeatherForecast,
};
use find::{Key, Panel};
use inputs::InputReceipts;
use media::Preview;
use motion::{Arrivals, ToolBatch};
use schedule::Markers;
use scroll::{HistoryRows, ROW_GAP, Viewport};

const SUMMARY_NOTICE: &str =
	"Up to 100 recent prompts and final replies are shown. Intermediate activity is unavailable.";

enum ProcessContent<'a> {
	Closing(&'a Completion),
	Saved,
	Batch,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum TurnNoticeKind {
	Failed,
	Interrupted,
}
impl TurnNoticeKind {
	fn from_status(status: Option<&str>) -> Option<Self> {
		match status {
			Some("failed") => Some(Self::Failed),
			Some("interrupted") => Some(Self::Interrupted),
			_ => None,
		}
	}

	pub(super) fn label(self) -> &'static str {
		match self {
			Self::Failed => "Response failed",
			Self::Interrupted => "Response interrupted",
		}
	}
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Pagination {
	#[default]
	Idle,
	Loading,
	Failed,
}

impl AgentSurface {
	pub(super) fn entry_thread(&self, entry: &AgentTimelineEntry) -> Option<&str> {
		self.timeline
			.native
			.source_threads
			.get(&entry.position)
			.or_else(|| self.timeline.native.binding.as_ref().map(|b| &b.thread))
			.map(String::as_str)
	}

	fn is_revealed_history_item(&self, entry: &AgentTimelineEntry) -> bool {
		self.is_conversation_match(entry)
			|| self.is_located_item(self.entry_thread(entry), &entry.content)
	}

	pub(super) fn pause_item_history_navigation(&mut self) {
		self.timeline.native.cancel_read();

		self.timeline.latest_follow_work = None;
		self.timeline.navigation = None;
		self.timeline.wheel_scroll = None;

		if let Some(work) = &self.selected {
			self.timeline.follow_paused.insert(work.clone());
		}

		self.set_voice_follow(false);
	}

	pub(super) fn locate_loaded_history_item(&mut self, request: &ItemContextRequest) -> bool {
		let Some(entry) = self.timeline.native.located_entry(request) else {
			return false;
		};
		let (position, kind, id) = key(entry);
		let key = (position, kind, id.to_owned());

		self.timeline.native.viewport.find(key);

		true
	}

	pub(super) fn has_loaded_history_item(&self, request: &ItemContextRequest) -> bool {
		self.timeline.native.located_entry(request).is_some()
	}

	pub(super) fn install_located_history_pages(
		&mut self,
		request: &ItemContextRequest,
		binding: &Binding,
		pages: Vec<(String, AgentTimelineResult)>,
	) -> bool {
		let native = &mut self.timeline.native;

		if native.binding.as_ref() != Some(binding) {
			return false;
		}

		let mut staged = Timeline {
			binding: Some(binding.clone()),
			entries: native.entries.clone(),
			observed_activities: native.observed_activities.clone(),
			terminal_turns: native.terminal_turns.clone(),
			scheduled_followup_turns: native.scheduled_followup_turns.clone(),
			weather: native.weather.clone(),
			source_threads: native.source_threads.clone(),
			older_cursor: native.older_cursor.clone(),
			seen_cursors: native.seen_cursors.clone(),
			saved_positions: native.saved_positions,
			browsing_window: native.browsing_window,
			opening_session: native.opening_session.clone(),
			..Timeline::default()
		};

		for (cursor, page) in pages {
			let projected = match page {
				AgentTimelineResult::Available { work_id, account_id, page }
					if work_id.as_str() == binding.work
						&& account_id.as_str() == binding.account =>
					Some(page),
				AgentTimelineResult::Saved {
					work_id,
					account_id,
					thread_id,
					items,
					observed_activities,
					scheduled_followup_turns,
					next_cursor,
				} if work_id.as_str() == binding.work
					&& account_id.as_str() == binding.account
					&& thread_id == binding.thread =>
					staged.saved_page(
						binding,
						Some(&cursor),
						items,
						next_cursor,
						observed_activities,
						scheduled_followup_turns,
					),
				_ => None,
			};

			if !projected.is_some_and(|page| staged.prepend(binding, &cursor, page)) {
				return false;
			}
		}

		if staged.located_entry(request).is_none() {
			return false;
		}

		native.entries = staged.entries;
		native.observed_activities = staged.observed_activities;
		native.terminal_turns = staged.terminal_turns;
		native.scheduled_followup_turns = staged.scheduled_followup_turns;
		native.weather = staged.weather;
		native.source_threads = staged.source_threads;
		native.older_cursor = staged.older_cursor;
		native.seen_cursors = staged.seen_cursors;
		native.opening_session = staged.opening_session;
		native.browsing_window = staged.browsing_window;
		native.pagination = Pagination::Idle;
		native.revision = native.revision.wrapping_add(1);

		native.find.invalidate_targets();
		native.recovered();

		true
	}

	#[cfg(feature = "visual-capture")]
	pub(crate) fn visual_mermaid_scroll_page(&mut self, cx: &mut Context<Self>) {
		self.visual_workspace_page("markdown", cx);

		let work = "agent";
		let thread = "mermaid-scroll-fixture";
		let fixtures: Vec<(String, String)> =
			serde_json::from_str(include_str!("agent_mermaid/fixtures.json")).expect("fixtures");
		let diagrams: Vec<_> = fixtures
			.into_iter()
			.filter(|(kind, _)| matches!(kind.as_str(), "flowchart" | "sequence" | "pie"))
			.collect();
		let plain = std::env::var("DECODEX_VISUAL_SCROLL_CONTENT").as_deref() == Ok("plain");
		let entries = (0..36)
			.map(|position| {
				let (kind, source) = &diagrams[position as usize % diagrams.len()];
				let language = if plain { "text" } else { "mermaid" };

				AgentTimelineEntry {
					position,
					content: AgentTimelineContent::Item {
						turn_id: format!("turn-{position}"),
						item_id: format!("item-{position}"),
						kind: "agentMessage".into(),
						text: format!(
							"## Review {} ({kind})\n\n中文与 English 混合内容，检查滚动时的文字、图形和布局稳定性。\n\n```{language}\n{source}\n%% Entry {position}\n```\n\nThis response keeps the original source available for copying.\n",
							position + 1
						),
						phase: None,

						truncated: false,
						activity: None,
						attachments: vec![],
						collaboration: None,
					},
				}
			})
			.collect();

		for item in &mut self.snapshot.as_mut().expect("fixture snapshot").work_items {
			if item.id == work {
				item.codex_thread_id = Some(thread.into());
			}
		}

		self.timeline.native = Timeline {
			binding: Some(Binding {
				work: work.into(),
				thread: thread.into(),
				account: "scroll-fixture".into(),
			}),
			requested: Some((work.into(), thread.into())),
			entries,
			..Default::default()
		};

		self.timeline.follow_paused.insert(work.into());
		self.timeline
			.scroll
			.entry(work.into())
			.or_default()
			.set_offset(gpui::point(gpui::px(0.), gpui::px(0.)));
		cx.notify();
	}

	pub(super) fn restore_prompt_presentation(
		&mut self,
		work: &str,
		thread: &str,
		history: AgentHistoryResult,
		timeline: AgentTimelineResult,
		cx: &mut Context<Self>,
	) -> Result<(), &'static str> {
		if self.selected.as_deref() != Some(work)
			|| !self.snapshot.as_ref().is_some_and(|snapshot| {
				snapshot
					.work_items
					.iter()
					.any(|item| item.id == work && item.codex_thread_id.as_deref() == Some(thread))
			}) {
			return Err("History source changed");
		}
		if !matches!(&history, AgentHistoryResult::Available { questions_recovering: false, .. }) {
			return Err("Question history recovery incomplete");
		}

		let AgentTimelineResult::Available { work_id, account_id, page } = timeline else {
			return Err("Could not load Codex history");
		};

		if work_id.as_str() != work || page.thread_id != thread {
			return Err("Codex history source changed");
		}

		let mut restored =
			Timeline { epoch: self.timeline.native.epoch.wrapping_add(1), ..Default::default() };

		if !restored.replace(
			Binding {
				work: work.into(),
				thread: thread.into(),
				account: account_id.as_str().into(),
			},
			page,
		) {
			return Err("Could not load history page");
		}

		restored.requested = Some((work.into(), thread.into()));

		self.cancel_native_scroll_anchor();

		self.timeline.native = restored;
		self.history_task = None;
		self.older_task = None;
		self.timeline.loading_older = false;
		self.timeline.older_retry_after = None;
		self.timeline.older_scroll_anchor = None;

		self.timeline.older_history.remove(work);

		self.output_stream = Default::default();
		self.history_requested_for = Some(work.into());
		self.timeline.read_at = Some(std::time::Instant::now());

		self.observe_question_notices(&history);
		self.prune_async_question_drafts(work, &history);
		self.timeline.cache.insert(work.into(), history.clone());

		self.history = Some((work.into(), history));
		self.timeline.navigation = None;

		self.timeline.follow_paused.remove(work);
		self.timeline.scroll.entry(work.into()).or_default().scroll_to_bottom();
		cx.notify();

		Ok(())
	}

	pub(super) fn history_viewport_fill_ready(&self) -> bool {
		if self.profile.is_none() || self.item_context_window_active() {
			return false;
		}

		if let Some(binding) = self.timeline.native.binding.as_ref() {
			return self.selected.as_ref() == Some(&binding.work)
				&& self.history_viewport_underfilled(&binding.work)
				&& self.timeline.native.older_cursor.is_some()
				&& self.timeline.native.notice.is_none()
				&& self.timeline.native.task.is_none()
				&& !self.native_pagination_settling()
				&& self.timeline.native.can_prefetch_older(std::time::Instant::now());
		}

		self.history_prefetch_needed()
			&& self.timeline.older_retry_after.is_none_or(|at| at <= std::time::Instant::now())
	}

	pub(super) fn prefetch_native_history(&mut self, cx: &mut Context<Self>) -> bool {
		if self.item_context_window_active() {
			return true;
		}

		let Some(binding) = self
			.timeline
			.native
			.binding
			.as_ref()
			.filter(|binding| self.selected.as_ref() == Some(&binding.work))
		else {
			return false;
		};
		let underfilled = self.history_viewport_underfilled(&binding.work)
			&& self.timeline.native.notice.is_none();
		let near_top = self.timeline.native.prefetch_requested
			&& self.timeline.follow_paused.contains(&binding.work)
			&& self.timeline.scroll.get(&binding.work).is_some_and(|scroll| {
				let height = f32::from(scroll.bounds().size.height);

				height > 0. && -f32::from(scroll.offset().y) <= (height * 0.6).clamp(240., 600.)
			});

		if (underfilled || near_top)
			&& self.timeline.native.older_cursor.is_some()
			&& self.timeline.native.task.is_none()
			&& !self.native_pagination_settling()
			&& self.timeline.native.can_prefetch_older(std::time::Instant::now())
		{
			let work = binding.work.clone();
			let thread = binding.thread.clone();

			self.load_native_timeline_page(&work, &thread, true, underfilled, cx);
		}

		true
	}

	pub(super) fn refresh_open_native_history(&mut self, cx: &mut Context<Self>) {
		if !self.read_connection_ready() {
			return;
		}

		let Some((work, thread)) =
			self.conversation_work().and_then(|work| Some((work.id, work.codex_thread_id?)))
		else {
			self.timeline.native.reset();

			return;
		};

		if !self.item_history_location_active() {
			self.activate_native_timeline(&work, &thread);

			let selected = self.conversation_work();
			let turn = selected.as_ref().and_then(|work| work.active_turn_id.as_deref());

			self.timeline.native.retry_after_turn_change(turn);

			if self.timeline.native.can_retry(std::time::Instant::now()) {
				self.load_native_timeline(&work, &thread, false, cx);
			}
		}

		// Local delivery evidence remains available when native history is unavailable.
		self.refresh_native_input_receipts(cx);
	}

	fn activate_native_timeline(&mut self, work: &str, thread: &str) {
		let target = (work.to_owned(), thread.to_owned());

		if self.timeline.native.requested.as_ref() == Some(&target) {
			return;
		}

		self.timeline.native.cancel_read();

		let epoch = self.timeline.native.epoch;
		let next = self.timeline.native_cache.remove(&target).unwrap_or_default();
		let previous = mem::replace(&mut self.timeline.native, next);

		if let Some(binding) = &previous.binding {
			self.timeline
				.native_cache
				.insert((binding.work.clone(), binding.thread.clone()), previous);
		}

		// Only a new conversation starts at the bottom. Reopening retains the
		// verified page and viewport while the ordinary refresh runs in the background.
		if self.timeline.native.binding.is_none() {
			self.timeline.native.viewport.request_latest();
		}

		self.timeline.native.epoch = epoch;
		self.timeline.native.requested = Some(target);
	}

	pub(super) fn invalidate_native_timeline(&mut self, snapshot: &AgentSnapshotDto) {
		if self.snapshot.as_ref().and_then(|old| old.runtime_source.as_ref())
			== snapshot.runtime_source.as_ref()
			&& let Some(binding) = self.timeline.native.binding.as_mut()
			&& snapshot.assistant.agent_id.as_deref() == Some(&binding.work)
			&& snapshot.assistant.previous_thread_ids.contains(&binding.thread)
			&& let Some(new) = snapshot
				.work_items
				.iter()
				.find(|w| w.id == binding.work)
				.and_then(|w| w.codex_thread_id.as_ref())
				.filter(|new| *new != &binding.thread)
		{
			for entry in &self.timeline.native.entries {
				self.timeline
					.native
					.source_threads
					.entry(entry.position)
					.or_insert_with(|| binding.thread.clone());
			}

			if let Some(cursor) = self.timeline.native.older_cursor.take() {
				let value = cursor
					.strip_prefix("assistant:")
					.and_then(|raw| serde_json::from_str::<Value>(raw).ok())
					.map(|mut value| {
						value[0] = serde_json::json!(new);

						value
					})
					.unwrap_or_else(|| serde_json::json!([new, binding.thread, cursor]));

				self.timeline.native.older_cursor = Some(format!("assistant:{value}"));

				self.timeline.native.seen_cursors.clear();
			}

			binding.thread = new.clone();
			self.timeline.native.requested = Some((binding.work.clone(), new.clone()));
			self.timeline.native.task = None;
			self.timeline.native.epoch = self.timeline.native.epoch.wrapping_add(1);
		}
		if self.snapshot.as_ref().and_then(|old| old.runtime_source.as_ref())
			!= snapshot.runtime_source.as_ref()
		{
			self.timeline.native.reset();
			self.timeline.native_cache.clear();
		}

		self.timeline.native_cache.retain(|(id, thread), _| {
			snapshot
				.work_items
				.iter()
				.any(|work| &work.id == id && work.codex_thread_id.as_ref() == Some(thread))
		});
	}

	pub(super) fn native_history_active(&self, work: &AgentWorkItemDto) -> bool {
		self.timeline.native.binding.as_ref().is_some_and(|binding| {
			binding.work == work.id && Some(&binding.thread) == work.codex_thread_id.as_ref()
		})
	}

	/// Native turn completion can arrive before the next work-state snapshot.
	pub(super) fn current_turn_completed(&self, work: &AgentWorkItemDto) -> bool {
		self.native_history_active(work)
			&& work.active_turn_id.as_ref().is_some_and(|turn| {
				self.timeline.native.entries.iter().rev().any(|entry| {
					matches!(&entry.content, AgentTimelineContent::TurnBoundary {
						turn_id, completed: true, ..
					} if turn_id == turn)
				})
			})
	}

	pub(super) fn response_in_progress(&self, work: &AgentWorkItemDto) -> bool {
		matches!(
			work.dispatch_state,
			super::AgentDispatchStateDto::Running | super::AgentDispatchStateDto::Dispatching
		) && !self.current_turn_completed(work)
	}

	pub(super) fn uncommitted_reply_turn(&self, work: &AgentWorkItemDto) -> Option<String> {
		if !self.native_history_active(work) {
			return None;
		}

		let reply = self.streamed_output(work)?.iter().rev().find(|message| {
			message.kind == AgentLiveMessageKind::AgentMessage && !message.text.trim().is_empty()
		})?;
		let saved = self.timeline.native.entries.iter().rev().any(|entry| {
			matches!(&entry.content, AgentTimelineContent::TurnBoundary { turn_id, completed: true, .. }
				if turn_id == &reply.turn_id)
		});

		(!saved).then(|| reply.turn_id.clone())
	}

	pub(super) fn final_footer_progress(&self, completed: &str) -> Option<Rc<Cell<f32>>> {
		self.timeline.native.entries.iter().rev().find_map(|entry| match &entry.content {
			AgentTimelineContent::Item { turn_id, item_id, kind, phase, .. }
				if turn_id == completed
					&& kind == "agentMessage"
					&& matches!(phase.as_deref(), None | Some("final_answer")) =>
				Some(self.timeline.native.completions.footer(turn_id, item_id).progress),
			_ => None,
		})
	}

	/// Present observed current-turn activity; saved process items do not imply live work.
	pub(super) fn working_presentation(&self, work: &AgentWorkItemDto) -> (State, Option<String>) {
		let native = self.native_history_active(work);
		let completed = native
			.then(|| {
				self.timeline.native.entries.iter().rev().find_map(|entry| {
					if let AgentTimelineContent::TurnBoundary {
						turn_id,
						completed: true,
						status,
						..
					} = &entry.content
					{
						Some((turn_id, status.as_deref()))
					} else {
						None
					}
				})
			})
			.flatten()
			.and_then(|(turn, status)| (status == Some("completed")).then(|| turn.clone()));

		if matches!(&self.request, Some(AgentRequestResult::Available{ work_id, .. }) if work_id == &work.id)
		{
			return (State::Attention, completed);
		}

		let Some(turn) = work.active_turn_id.as_deref() else {
			return (State::Working, completed);
		};

		if native
			&& let Some(action) = self.timeline.native.entries.iter().rev().find_map(|entry| {
				let AgentTimelineContent::Item {
					turn_id,
					activity: Some(activity),
					collaboration,
					..
				} = &entry.content
				else {
					return None;
				};

				if turn_id != turn || !matches!(activity.status.as_str(), "running" | "inProgress")
				{
					return None;
				}

				Some(match collaboration.as_ref().map(|call| call.tool.as_str()) {
					Some("wait") => State::Waiting,
					Some(
						"sendInput" | "subAgentActivity/interacted" | "spawnAgent" | "resumeAgent",
					) => State::Handoff,
					_ => match activity.kind.as_str() {
						"fileChange" => State::Writing,
						"webSearch" => State::Reading,
						"imageView" => State::Inspecting,
						"mcpToolCall" | "dynamicToolCall"
							if activity.read_only_hint == Some(true) =>
							State::Reading,
						_ => State::Working,
					},
				})
			}) {
			return (action, completed);
		}

		let saved = self
			.history
			.as_ref()
			.filter(|(owner, _)| owner == &work.id)
			.and_then(|(_, history)| {
				if let AgentHistoryResult::Available { live, .. } = history {
					Some(live.as_slice())
				} else {
					None
				}
			})
			.unwrap_or_default();
		let action = self.streamed_output(work).unwrap_or(saved).iter().rev().find(|message| {
			message.turn_id == turn && (!native || !self.timeline.native.entries.iter().any(|entry| {
				matches!(&entry.content, AgentTimelineContent::Item { turn_id, item_id, .. } if turn_id == turn && item_id == &message.item_id)
			}))
		}).map(|message| match message.kind {
			AgentLiveMessageKind::ReasoningSummary | AgentLiveMessageKind::Plan => State::Thinking,
			AgentLiveMessageKind::AgentMessage => State::Writing,
		}).unwrap_or(State::Working);

		(action, completed)
	}

	pub(super) fn native_history_loading(&self, work: &AgentWorkItemDto) -> bool {
		if self.native_history_active(work)
			|| self.timeline.native.failures > 0
			|| work.codex_thread_id.is_none()
		{
			return false;
		}

		match self.timeline.native.requested.as_ref() {
			None => self.profile.is_some(),
			Some((id, thread)) =>
				self.timeline.native.task.is_some()
					&& id == &work.id
					&& Some(thread) == work.codex_thread_id.as_ref(),
		}
	}

	pub(super) fn native_history_controls(
		&self,
		work: &AgentWorkItemDto,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let owner = work.id.clone();
		let thread = work.codex_thread_id.clone();
		let controls = gpui::div().flex().flex_col().gap_2().child(
			gpui::div().debug_selector(|| "native-latest-action".into()).child(
				self.workspace_action(
					"native-timeline-refresh".into(),
					"Refresh conversation".into(),
					move |s, cx| {
						if let Some(thread) = &thread {
							s.read_latest_native_history(&owner, thread, cx);
						}
					},
					cx,
				),
			),
		);

		controls.into_any_element()
	}

	pub(super) fn native_timeline_panel(
		&self,
		work: &AgentWorkItemDto,
		cx: &mut Context<Self>,
	) -> Option<AnyElement> {
		let mut panel = gpui::div().flex().flex_col().gap(gpui::px(ROW_GAP));
		// The history surface owns loading feedback and its handoff to content.
		let notice = self.timeline.native.notice.filter(|_| {
			self.timeline.native.requested.as_ref().is_some_and(|(id, thread)| {
				id == &work.id && Some(thread) == work.codex_thread_id.as_ref()
			})
		});

		if let Some(message) = notice {
			let feedback = if self.timeline.native.unsupported || message == SUMMARY_NOTICE {
				Feedback::neutral(message)
			} else {
				Feedback::warning(message)
			};

			panel = panel.children(ui_feedback::inline_feedback(
				"native-history-notice",
				"",
				&feedback,
			));
		}

		if self
			.timeline
			.native
			.binding
			.as_ref()
			.is_some_and(|b| b.work == work.id && Some(&b.thread) == work.codex_thread_id.as_ref())
		{
			if self.timeline.native.browsing_window {
				panel = panel.child(agent_surface::muted(
					"Earlier history window. Open Details to refresh.",
				));
			}
			if self.timeline.native.opening_session.is_some() {
				panel = panel.child(agent_surface::muted(
					"Voice conversation continues from the previous page.",
				));
			}

			let groups = self.timeline.native.history_groups();
			let mut voice = self.completed_voice_timeline(
				&work.id,
				&self.timeline.native.summary,
				&self.timeline.native.entries,
				&groups.voices,
				cx,
			);

			if !self.timeline.native.summary.is_empty() {
				panel = panel.child(self.native_summary_exchanges(work, &mut voice.rows, cx));
			}

			let (history, last_process) =
				self.append_native_history_rows(panel, work, &mut voice, &groups, cx);
			let previews = self.send_previews(&work.id);
			let last_process =
				last_process.filter(|_| voice.rows.is_empty() && previews.is_empty());

			panel = history
				.children(voice.rows.into_values().flatten())
				.children(previews)
				.children(self.native_live_rows(work, last_process));
		}
		if !self.native_history_active(work) && !self.native_history_loading(work) {
			// An absent source must not insert an empty row and an extra message gap.
			return notice.map(|_| panel.into_any_element());
		}

		Some(
			ui_loading::history(
				format!("native-history-{}", work.id),
				self.native_history_active(work),
				self.timeline.native.task.is_none()
					&& !self.native_pagination_settling()
					&& !self.history_viewport_fill_ready(),
				self.timeline.native.older_cursor.is_some(),
				self.timeline.scroll.get(&work.id).cloned().unwrap_or_default(),
				gpui::px(self.workspace_composer_clearance()),
				panel,
			)
			.with_arrival(self.timeline.native.arrival.clone())
			.into_any_element(),
		)
	}

	pub(super) fn native_pagination_feedback(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
		if self.item_context_window_active() {
			return None;
		}

		let binding = self
			.timeline
			.native
			.binding
			.as_ref()
			.filter(|binding| self.selected.as_ref() == Some(&binding.work))?;
		let feedback = if self.timeline.native.pagination == Pagination::Failed {
			let binding = binding.clone();

			self.workspace_action(
				"native-timeline-retry".into(),
				"Retry".into(),
				move |s, cx| s.load_native_timeline(&binding.work, &binding.thread, true, cx),
				cx,
			)
		} else {
			ui_loading::pagination(self.timeline.native.pagination == Pagination::Loading)
				.into_any_element()
		};

		Some(
			gpui::div()
				.id(SharedString::from(format!(
					"history-feedback-{}",
					self.conversation_page().unwrap_or_default()
				)))
				.absolute()
				.top(gpui::px(4.))
				.right(gpui::px(8.))
				.child(feedback)
				.into_any_element(),
		)
	}

	fn process_history_body(
		&self,
		work: &Rc<AgentWorkItemDto>,
		plan: &Rc<groups::RenderPlan>,
		group: &groups::Group,
		cx: &mut Context<Self>,
	) -> Div {
		let index = group.first_index;
		let entry = &self.timeline.native.entries[index];
		let find_hit = plan.find_preview(index);
		let header = self.turn_process_header(work, group, entry, cx);
		// Folded steers share the header's position on the history rail. Keep
		// their element IDs outside the animated control and body.
		let aliases = group
			.indices
			.iter()
			.filter(|&&i| !group.expanded && Some(i) != find_hit)
			.map(|&i| &self.timeline.native.entries[i])
			.filter(|entry| {
				matches!(&entry.content, AgentTimelineContent::Item { kind, .. }
					if matches!(kind.as_str(), "userMessage" | "agentInput"))
			})
			.fold(None, |aliases, entry| {
				let marker = aliases.unwrap_or_else(|| gpui::div().h_0().into_any_element());

				Some(self.anchored_native_history_entry(work, entry, marker))
			});
		let block =
			gpui::div().w_full().debug_selector(|| "turn-process-block".into()).children(aliases);
		let opening_extent = if group.expanded {
			self.timeline.native.completions.take_opening_extent(group)
		} else {
			None
		};

		if !group.expanded
			&& let Some(motion) = self.timeline.native.completions.get(group)
			&& (find_hit.is_some()
				|| !group.indices.iter().any(|index| {
					self.is_revealed_history_item(&self.timeline.native.entries[*index])
				})) {
			let indices: Vec<_> = group
				.indices
				.iter()
				.copied()
				.filter(|i| {
					motion.outgoing.contains_key(&self.timeline.native.entries[*i].position)
				})
				.collect();
			let body = self.process_history_content(
				work,
				&indices,
				&group.observations,
				entry,
				ProcessContent::Closing(&motion),
				cx,
			);
			let outgoing_header = motion.batch(entry.position).is_some();
			let body = gpui::div()
				.w_full()
				.when(motion.header_present && !outgoing_header, |body| {
					body.pt(gpui::px(PROCESS_STEP_GAP))
				})
				.child(body)
				.into_any_element();

			return block.child(Closing { motion, position: entry.position, header, body });
		}

		let preview =
			find_hit.and_then(|hit| self.folded_find_context(work, group, entry, hit, cx));
		let owner = cx.entity();
		let source_work = Rc::clone(work);
		let plan = Rc::clone(plan);
		let remaining_height = self.track_steps_reveal(entry);

		block.child(header).children(preview).child(
			ui_motion::disclosure_lazy(
				SharedString::from(format!(
					"turn-process-body-{}-{}-{}",
					work.id,
					group.turn,
					serde_json::json!(key(entry))
				)),
				group.expanded,
				move |cx| {
					owner.update(cx, |s, cx| {
						let group = plan.header(index).expect("process header in its render plan");

						s.process_history_content(
							&source_work,
							&group.indices,
							&group.observations,
							&s.timeline.native.entries[index],
							ProcessContent::Saved,
							cx,
						)
					})
				},
			)
			.open_from(opening_extent)
			.track_remaining_height(remaining_height),
		)
	}

	fn folded_find_context(
		&self,
		work: &AgentWorkItemDto,
		group: &groups::Group,
		header: &AgentTimelineEntry,
		index: usize,
		cx: &mut Context<Self>,
	) -> Option<Div> {
		let native = &self.timeline.native;
		let at = group.indices.iter().position(|&step| step == index)?;
		let hit = &native.entries[index];
		let excerpt = self.find_current_excerpt(hit, true)?;
		let start = at.saturating_sub(native.find.context_limit(true));
		let end =
			(at + 1).saturating_add(native.find.context_limit(false)).min(group.indices.len());
		let (position, kind, id) = key(hit);
		let hit_key = (position, kind, id.to_owned());
		let expand_control = |earlier, cx: &Context<Self>| {
			let (id, label) = if earlier {
				("find-expand-earlier-steps", "Show earlier steps")
			} else {
				("find-expand-later-steps", "Show later steps")
			};
			let hit = hit_key.clone();

			find::context_expand_control(id, earlier, label, cx, move |s, _, cx| {
				s.expand_folded_find_context(&hit, earlier, cx)
			})
		};
		let context_step = |index: &usize, cx: &mut Context<Self>| {
			let entry = &native.entries[*index];
			let position = entry.position;

			gpui::div().debug_selector(move || format!("find-context-step-{position}")).child(
				render::process_indent(self.native_timeline_content(work, entry, true, None, cx)),
			)
		};
		let row = gpui::div()
			.debug_selector(|| "conversation-find-folded-preview".into())
			.w_full()
			.min_w_0()
			.border_l_2()
			.border_color(ui_theme::rgb(ACCENT))
			.pl_2()
			.text_size(typography::text_size(12.))
			.line_height(typography::text_size(18.))
			.text_color(ui_theme::rgb(ACCENT))
			.child(excerpt)
			.into_any_element();
		let row = self.anchored_native_history_entry(work, hit, row);
		// The outer process header already owns this native anchor.
		let row =
			if key(hit) == key(header) { row } else { self.native_scroll_row(work, hit, row, cx) };
		let gap = gpui::px(PROCESS_STEP_GAP);
		let now = cx.background_executor().now();
		let earlier = native.find.context_reveal.rows(
			group.indices[start..at].iter().enumerate().map(|(i, index)| {
				(
					find::context_step_key(true, at - start - i),
					context_step(index, cx).into_any_element(),
				)
			}),
			gap,
			now,
		);
		let later = native.find.context_reveal.rows(
			group.indices[at + 1..end].iter().enumerate().map(|(i, index)| {
				(find::context_step_key(false, i + 1), context_step(index, cx).into_any_element())
			}),
			gap,
			now,
		);

		Some(
			gpui::div()
				.w_full()
				.min_w_0()
				.flex()
				.flex_col()
				.gap(gap)
				.key_context("ConversationFind")
				.on_action(cx.listener(|s, _: &CloseFind, _, cx| {
					s.close_conversation_find(cx);
					cx.stop_propagation();
				}))
				.children((start > 0).then(|| expand_control(true, cx)))
				.children(earlier)
				.child(row)
				.children(later)
				.children((end < group.indices.len()).then(|| expand_control(false, cx))),
		)
	}

	fn expand_folded_find_context(&mut self, hit: &Key, earlier: bool, cx: &mut Context<Self>) {
		let native = &mut self.timeline.native;

		if !native.find.open || native.find.current.as_ref() != Some(hit) {
			return;
		}

		if let Some(scroll) = self.selected.as_ref().and_then(|work| self.timeline.scroll.get(work))
		{
			native.viewport.preserve_find_context(hit, scroll);
		}

		self.timeline.wheel_scroll = None;

		native.find.expand_context(earlier, cx.background_executor().now());
		cx.notify();
	}

	fn process_history_content(
		&self,
		work: &AgentWorkItemDto,
		indices: &[usize],
		observations: &[AgentActivityDto],
		anchor: &AgentTimelineEntry,
		content: ProcessContent<'_>,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let windowed = matches!(content, ProcessContent::Saved)
			&& !self.item_context_matches_source()
			&& self.timeline.scroll.contains_key(&work.id);
		let saved = self.timeline.native.saved_positions && work.active_turn_id.is_none();
		let completion = match content {
			ProcessContent::Closing(motion) => Some(motion),
			ProcessContent::Saved | ProcessContent::Batch => None,
		};
		let archived = completion.is_none();
		// A saved subset cannot contain an adjacent wait run absent from the page.
		let waits = self.grouped_waits(indices, windowed, saved);
		let hidden: BTreeSet<_> =
			waits.values().flat_map(|group| group.indices.iter().skip(1)).collect();
		let mut observed = observations.iter().peekable();
		let mut rows = Vec::new();
		let mut offscreen = Vec::new();

		for i in indices.iter().filter(|i| !hidden.contains(i)) {
			let entry = &self.timeline.native.entries[*i];
			let timestamp = match &entry.content {
				AgentTimelineContent::Item { activity: Some(activity), .. } =>
					activity.native_timestamp_ms,
				_ => None,
			};

			while observed.peek().is_some_and(|activity| {
				timestamp
					.zip(activity.native_timestamp_ms)
					.is_some_and(|(next, current)| current < next)
			}) {
				if !offscreen.is_empty() {
					rows.push(self.native_history_spacer(
						work,
						mem::take(&mut offscreen),
						HistoryRows::Process,
					));
				}

				rows.push(self.observed_activity_content(
					work,
					observed.next().expect("peeked activity"),
					cx,
				));
			}

			let wait = waits.get(i);
			let revealed = self.is_revealed_history_item(entry);

			if windowed
				&& wait.is_none()
				&& !revealed
				&& let Some(height) = self.native_offscreen_height(work, entry, Some(anchor))
			{
				offscreen.push((entry, height, PROCESS_STEP_GAP));

				continue;
			}
			if !offscreen.is_empty() {
				rows.push(self.native_history_spacer(
					work,
					mem::take(&mut offscreen),
					HistoryRows::Process,
				));
			}

			rows.push(
				if let Some(batch) = completion.and_then(|motion| motion.batch(entry.position))
					&& self.timeline.native.entries.get(*i..*i + batch.count).is_some()
				{
					self.outgoing_tool_batch(work, *i, batch, entry.position == anchor.position, cx)
				} else if let Some(group) = wait {
					self.native_wait_group(work, group, anchor, archived, cx)
				} else {
					let body = self.native_timeline_content(
						work,
						entry,
						archived && !self.is_located_item(self.entry_thread(entry), &entry.content),
						None,
						cx,
					);

					if revealed {
						let body = self.anchored_native_history_entry(work, entry, body);

						self.native_scroll_row(work, entry, body, cx)
					} else if windowed {
						self.measured_process_row(work, entry, body)
					} else {
						self.anchored_native_history_entry(work, entry, body)
					}
				},
			);
		}

		if !offscreen.is_empty() {
			rows.push(self.native_history_spacer(work, offscreen, HistoryRows::Process));
		}

		rows.extend(observed.map(|activity| self.observed_activity_content(work, activity, cx)));

		let body = gpui::div()
			.w_full()
			.min_w_0()
			.flex()
			.flex_col()
			.gap(gpui::px(PROCESS_STEP_GAP))
			.children(rows);

		if archived { render::process_indent(body) } else { body.into_any_element() }
	}

	fn grouped_waits(
		&self,
		indices: &[usize],
		windowed: bool,
		saved: bool,
	) -> BTreeMap<usize, waits::Group> {
		let mut waits =
			if windowed && saved && self.timeline.native.history_groups().waits.is_empty() {
				BTreeMap::new()
			} else {
				waits::groups(&self.timeline.native.entries, indices)
			};

		waits.retain(|_, group| {
			!group
				.indices
				.iter()
				.any(|index| self.is_revealed_history_item(&self.timeline.native.entries[*index]))
		});

		waits
	}

	/// Native text items can exist before their first public text arrives.
	fn empty_native_text_row(&self, work: &AgentWorkItemDto, entry: &AgentTimelineEntry) -> bool {
		let AgentTimelineContent::Item {
			turn_id,
			item_id,
			kind,
			text,
			attachments,
			truncated: false,
			activity: None,
			..
		} = &entry.content
		else {
			return false;
		};

		if !matches!(kind.as_str(), "reasoning" | "agentMessage")
			|| !text.trim().is_empty()
			|| !attachments.is_empty()
		{
			return false;
		}

		let displayed = self.find_retained_text(turn_id, item_id).or_else(|| {
			self.native_item_draft(work, kind, turn_id, item_id)
				.map(|draft| (draft.text.as_str(), draft.truncated))
		});

		displayed.is_none_or(|(text, truncated)| text.trim().is_empty() && !truncated)
			&& (kind != "agentMessage" || self.async_question_item_text(work, item_id).is_none())
	}

	fn history_layout<'a>(
		&'a self,
		work: &AgentWorkItemDto,
		groups: &'a HistoryGroups,
	) -> HistoryLayout<'a> {
		let plan = self.response_render_plan(work.active_turn_id.as_deref());
		let notices = DeferredTurnNotices::new(
			&self.timeline.native.entries,
			&self.timeline.native.terminal_turns,
			work.active_turn_id.as_deref(),
		);
		let waits: BTreeMap<_, _> = groups
			.waits
			.iter()
			.filter(|(_, group)| {
				!group.indices.iter().any(|index| {
					self.is_revealed_history_item(&self.timeline.native.entries[*index])
				})
			})
			.map(|(&start, group)| (start, group))
			.collect();
		let wait_hidden: BTreeSet<_> =
			waits.values().flat_map(|group| group.indices.iter().skip(1).copied()).collect();
		let batches = self.native_tool_batches(&plan.collapsed);
		let batch_hidden: BTreeSet<_> =
			batches.iter().flat_map(|(start, batch)| start + 1..start + batch.count).collect();
		let folds = plan
			.collapsed
			.iter()
			.chain(&wait_hidden)
			.chain(waits.keys())
			.chain(&batch_hidden)
			.chain(batches.keys())
			.copied();
		let archived_plan = (self.timeline.native.saved_positions
			&& work.active_turn_id.is_none()
			&& batches.is_empty()
			&& self.timeline.native.completions.settled()
			&& self
				.archived_thread(&work.id)
				.is_some_and(|thread| work.codex_thread_id.as_deref() == Some(thread)))
		.then_some(&plan);
		let active_turn =
			work.active_turn_id.as_deref().filter(|_| !self.timeline.native.browsing_window);

		self.prepare_process_folds(&plan.groups, folds, &batches, archived_plan, active_turn);

		let mut voice_headers = BTreeMap::new();
		let mut voice_hidden = BTreeSet::new();

		for group in groups.voices.iter().filter(|group| {
			group.hidden()
				|| !group.indices.iter().any(|index| {
					self.is_revealed_history_item(&self.timeline.native.entries[*index])
				})
		}) {
			voice_headers.insert(group.indices[0], group);
			voice_hidden.extend(group.indices.iter().skip(1).copied());
		}

		HistoryLayout {
			work: Rc::new(work.clone()),
			plan,
			notices,
			waits,
			wait_hidden,
			batches,
			batch_hidden,
			voice_headers,
			voice_hidden,
		}
	}

	fn history_notice(
		&self,
		layout: &HistoryLayout<'_>,
		groups: &HistoryGroups,
		index: usize,
		previous: Option<usize>,
	) -> Option<Div> {
		let &DeferredTurnNotice { turn, notice, boundary } = layout.notices.before.get(&index)?;
		let metrics = boundary.and_then(|index| {
			let entry = &self.timeline.native.entries[index];

			TurnFooter::for_boundary(
				&entry.content,
				&groups.replied_turns,
				&groups.voice_tail_turns,
			)
			.filter(|footer| footer.metrics)
			.map(|_| entry)
		});

		Some(self.deferred_turn_footer(&layout.work, turn, notice, metrics).when(
			previous.is_some_and(|prior| {
				layout.follows_output(&self.timeline.native.entries, prior, turn)
			}),
			|row| row.mt(gpui::px(PROCESS_CONTENT_GAP - ROW_GAP)),
		))
	}

	fn history_row_gap(
		&self,
		layout: &HistoryLayout<'_>,
		index: usize,
		previous: Option<usize>,
		footer: Option<TurnFooter<'_>>,
	) -> f32 {
		let entry = &self.timeline.native.entries[index];

		// Only a rendered neighbour can request a compact gap.
		match previous {
			Some(prior)
				if footer.is_some_and(|footer| footer.notice.is_some())
					&& matches!(&entry.content, AgentTimelineContent::TurnBoundary { turn_id, .. }
						if layout.follows_output(&self.timeline.native.entries, prior, turn_id)) =>
				PROCESS_CONTENT_GAP,
			Some(prior) => match layout.plan.header(prior) {
				Some(group) if group.final_index == index => PROCESS_CONTENT_GAP,
				Some(_) => ROW_GAP,
				None =>
					self.native_row_gap(&layout.work, &self.timeline.native.entries[prior], entry),
			},
			None => ROW_GAP,
		}
	}

	fn process_history_row(
		&self,
		layout: &HistoryLayout<'_>,
		index: usize,
		group: &groups::Group,
		footer: Option<TurnFooter<'_>>,
		gap: f32,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let work = &layout.work;
		let entry = &self.timeline.native.entries[index];
		let empty_boundary =
			matches!(entry.content, AgentTimelineContent::TurnBoundary { .. }) && footer.is_none();
		let body = self.process_history_body(work, &layout.plan, group, cx);
		let body = if group.scheduled_followup {
			gpui::div()
				.flex()
				.flex_col()
				.gap(gpui::px(PROCESS_CONTENT_GAP))
				.child(self.scheduled_followup_marker(work, &group.turn, entry, cx))
				.child(body)
		} else {
			body
		};
		let body = if group.indices.contains(&index) || empty_boundary {
			if self.timeline.native.completions.get(group).is_none()
				&& self
					.timeline
					.native
					.arrivals
					.tool_batch(&self.timeline.native.entries[index..])
					.is_some()
			{
				return self.native_timeline_row_with_content(
					work,
					entry,
					body.into_any_element(),
					gap,
					cx,
				);
			}

			body.into_any_element()
		} else {
			let answer = self.native_timeline_content(work, entry, false, footer, cx);

			gpui::div()
				.w_full()
				.flex()
				.flex_col()
				.gap(gpui::px(PROCESS_CONTENT_GAP))
				.child(body)
				.child(answer)
				.into_any_element()
		};

		gpui::div()
			.mt(gpui::px(gap - ROW_GAP))
			.child(self.native_scroll_row(work, entry, body, cx))
			.into_any_element()
	}

	fn append_native_history_rows(
		&self,
		mut panel: Div,
		work: &AgentWorkItemDto,
		voice: &mut VoiceTimeline,
		groups: &HistoryGroups,
		cx: &mut Context<Self>,
	) -> (Div, Option<&str>) {
		let layout = self.history_layout(work, groups);
		let plan = &layout.plan;
		let mut hidden = Vec::new();
		let mut previous = None;
		let deferred_notice =
			|index, previous| self.history_notice(&layout, groups, index, previous);
		let flush_hidden = |hidden: &mut Vec<_>| {
			(!hidden.is_empty()).then(|| {
				self.native_history_spacer(work, mem::take(hidden), HistoryRows::Transcript)
			})
		};

		for (index, entry) in self.timeline.native.entries.iter().enumerate() {
			if let Some(notice) = deferred_notice(index, previous) {
				panel = panel.children(flush_hidden(&mut hidden));
				panel = panel.child(notice);
				previous = None;
			}
			if let Some(rows) = voice.rows.remove(&(self.timeline.native.summary.len() + index)) {
				panel = panel.children(flush_hidden(&mut hidden));
				previous = None;

				if matches!(&entry.content, AgentTimelineContent::Item { kind, text, attachments, .. }
					if kind == "userMessage" && attachments.is_empty() && self.covered_voice_handoff(&work.id, text))
				{
					let body = gpui::div().flex().flex_col().gap(gpui::px(ROW_GAP)).children(rows);
					let body =
						self.anchored_native_history_entry(work, entry, body.into_any_element());

					panel = panel.child(self.native_scroll_row(work, entry, body, cx));

					continue;
				}

				panel = panel.children(rows);
			}
			if let Some(group) = layout.voice_headers.get(&index) {
				let entry = &self.timeline.native.entries
					[group.anchor_index(&self.timeline.native.entries)];

				if group.hidden()
					|| voice.fallback_sessions.contains(&group.session)
					|| self.active_voice_owns_session(&work.id, &group.session)
				{
					continue;
				}

				panel = panel.children(flush_hidden(&mut hidden));

				let body = self.native_voice_group_body(work, group, entry, cx);

				panel = panel.child(self.native_scroll_row(work, entry, body, cx));
				previous = None;

				continue;
			}

			if layout.voice_hidden.contains(&index)
				|| self.empty_native_text_row(work, entry)
				|| matches!(
					&entry.content,
					AgentTimelineContent::TurnBoundary { completed: false, .. }
				) {
				continue;
			}

			let header = plan.header(index);
			let footer = layout.row_footer(index, entry, groups);

			if header.is_none() && layout.row_hidden(index, entry, footer) {
				continue;
			}

			let gap = self.history_row_gap(&layout, index, previous.replace(index), footer);

			if let Some(group) = header {
				panel = panel.children(flush_hidden(&mut hidden));
				panel =
					panel.child(self.process_history_row(&layout, index, group, footer, gap, cx));

				continue;
			}

			let group_body = self.history_group_body(&layout, work, index, entry, cx);

			if group_body.is_none()
				&& let Some(height) = self.native_offscreen_height(work, entry, None)
			{
				hidden.push((entry, height, gap));

				continue;
			}

			panel = panel.children(flush_hidden(&mut hidden));

			let body = group_body
				.unwrap_or_else(|| self.native_timeline_content(work, entry, false, footer, cx));

			panel = panel.child(self.native_timeline_row_with_content(work, entry, body, gap, cx));
		}

		let last_process = previous
			.filter(|&i| plan.header(i).is_none())
			.and_then(|i| groups::process_turn(&self.timeline.native.entries[i]));

		(
			panel
				.children(flush_hidden(&mut hidden))
				.children(deferred_notice(self.timeline.native.entries.len(), previous)),
			last_process,
		)
	}

	fn history_group_body(
		&self,
		layout: &HistoryLayout<'_>,
		work: &AgentWorkItemDto,
		index: usize,
		entry: &AgentTimelineEntry,
		cx: &mut Context<Self>,
	) -> Option<AnyElement> {
		if let Some(batch) = layout.batches.get(&index) {
			Some(self.tool_batch_body(work, index, *batch, cx))
		} else {
			layout
				.waits
				.get(&index)
				.map(|group| self.native_wait_group(work, group, entry, false, cx))
		}
	}

	fn response_render_plan(&self, active_turn: Option<&str>) -> Rc<groups::RenderPlan> {
		let native = &self.timeline.native;
		let suppressed_terminal_turn =
			active_turn.filter(|turn| native.terminal_turns.contains_key(*turn));
		let find_key = native.find.current.as_ref().filter(|_| native.find.open);
		let located = self.item_context_matches_source();
		let cacheable = native.saved_positions && !located;

		if cacheable
			&& let Some(cached) = native.response_render_plan.borrow().as_ref()
			&& cached.revision == native.revision
			&& cached.expanded_turns == native.expanded_turns
			&& cached.find_key.as_ref() == find_key
			&& cached.suppressed_terminal_turn.as_deref() == suppressed_terminal_turn
		{
			return Rc::clone(&cached.plan);
		}

		let mut terminal_turns = Cow::Borrowed(&native.terminal_turns);

		if let Some(turn) = suppressed_terminal_turn {
			terminal_turns.to_mut().remove(turn);
		}

		let mut groups = groups::with_observations(
			&native.entries,
			&native.expanded_turns,
			&native.observed_activities,
			&terminal_turns,
			&native.scheduled_followup_turns,
		);

		if located {
			for group in &mut groups {
				group.expanded |= group.indices.iter().any(|&index| {
					let entry = &native.entries[index];

					self.is_located_item(self.entry_thread(entry), &entry.content)
				});
			}
		}

		let preview = find_key.and_then(|_| {
			groups.iter().filter(|group| !group.expanded).find_map(|group| {
				group
					.indices
					.iter()
					.copied()
					.find(|&index| self.is_conversation_match(&native.entries[index]))
					.map(|index| (group.first_index, index))
			})
		});
		let plan = Rc::new(groups::RenderPlan::new(groups, preview));

		if cacheable {
			if native.response_render_plan.borrow().as_ref().is_some_and(|cached| {
				cached.find_key.as_ref() != find_key
					|| cached.suppressed_terminal_turn.as_deref() != suppressed_terminal_turn
			}) {
				native.viewport.clear_process_rows();
			}

			native.response_render_plan.replace(Some(CachedResponseRenderPlan {
				revision: native.revision,
				expanded_turns: native.expanded_turns.clone(),
				find_key: find_key.cloned(),
				suppressed_terminal_turn: suppressed_terminal_turn.map(str::to_owned),
				plan: Rc::clone(&plan),
			}));
		}

		plan
	}

	fn native_tool_batches(&self, folded: &BTreeSet<usize>) -> BTreeMap<usize, ToolBatch> {
		let native = &self.timeline.native;

		native
			.arrivals
			.tool_batches(&native.entries)
			.filter_map(|(start, mut batch)| {
				let indices = start..start + batch.count;

				if folded.range(indices.clone()).next().is_some() {
					return None;
				}

				batch.expanded |= native.entries[indices]
					.iter()
					.any(|entry| self.is_revealed_history_item(entry));

				Some((start, batch))
			})
			.collect()
	}

	fn native_voice_group_body(
		&self,
		work: &AgentWorkItemDto,
		group: &Conversation,
		entry: &AgentTimelineEntry,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let title = if group.failed { "Voice conversation (failed)" } else { "Voice conversation" };
		let identity = serde_json::json!([
			work.id,
			work.codex_thread_id,
			group.identity(&self.timeline.native.entries)
		])
		.to_string();
		let body = if group.text.trim().is_empty() {
			gpui::div()
				.id(SharedString::from(format!("voice-status-{identity}")))
				.role(Role::Status)
				.child(agent_surface::muted(group.empty_status()))
				.into_any_element()
		} else {
			let action = self.side_chat_response_action(&group.text, &identity, cx);

			VoiceBlock {
				action,
				key: identity,
				title: title.into(),
				text: group.text.clone(),
				presentation: self.voice_presentation(&work.id, &group.session),
				viewport: Some(self.voice_history_viewport(cx)),
			}
			.into_any_element()
		};

		self.anchored_native_history_entry(work, entry, body)
	}

	fn read_latest_native_history(&mut self, work: &str, thread: &str, cx: &mut Context<Self>) {
		self.reset_item_context();

		if self.selected.as_deref() != Some(work) || self.timeline.native.task.is_some() {
			return;
		}

		self.cancel_native_scroll_anchor();

		self.timeline.native.epoch = self.timeline.native.epoch.wrapping_add(1);

		self.timeline.native.recovered();
		self.timeline.native.viewport.request_latest();
		self.timeline.follow_paused.remove(work);

		self.timeline.navigation = None;

		self.set_voice_follow(true);
		self.load_native_timeline(work, thread, false, cx);
	}

	fn refresh_native_summary(
		&mut self,
		binding: Binding,
		items: Vec<AgentTimelineContent>,
	) -> bool {
		let jump = self.timeline.native.viewport.take_latest_request();

		if !jump
			&& self.timeline.native.binding.as_ref() == Some(&binding)
			&& self.timeline.native.summary == items
			&& self.timeline.native.notice == Some(SUMMARY_NOTICE)
		{
			self.timeline.native.retry_at =
				Some(std::time::Instant::now() + Duration::from_secs(30));

			return false;
		}

		let work = binding.work.clone();

		self.cancel_native_scroll_anchor();
		self.timeline.native.accept_summary(binding, items);

		if jump {
			self.timeline.scroll.entry(work).or_default().scroll_to_bottom();
		}

		true
	}

	fn refresh_native_history(&mut self, binding: Binding, page: AgentTimelinePage) -> bool {
		let jump = self.timeline.native.viewport.take_latest_request();
		let work = binding.work.clone();
		let accepted = if jump {
			self.timeline.native.replace(binding, page)
		} else {
			self.timeline.native.refresh(binding, page)
		};

		if accepted && jump {
			self.timeline.scroll.entry(work).or_default().scroll_to_bottom();
		}

		accepted
	}

	pub(super) fn load_native_timeline(
		&mut self,
		work: &str,
		thread: &str,
		older: bool,
		cx: &mut Context<Self>,
	) {
		self.load_native_timeline_page(work, thread, older, false, cx);
	}

	fn load_native_timeline_page(
		&mut self,
		work: &str,
		thread: &str,
		older: bool,
		fill_viewport: bool,
		cx: &mut Context<Self>,
	) {
		if self.item_context_window_active() {
			return;
		}
		if self.selected.as_deref() != Some(work) || self.timeline.native.task.is_some() {
			return;
		}

		let Some(profile) = self.profile.clone() else {
			return;
		};
		let cursor = if older { self.timeline.native.older_cursor.clone() } else { None };

		if older && cursor.is_none() {
			return;
		}

		let (Ok(work_id), Ok(thread_id)) = (EntityId::new(work), EntityId::new(thread)) else {
			return;
		};

		if older {
			self.timeline.native.pagination = Pagination::Loading;
			self.timeline.native.prefetch_requested = false;

			if !fill_viewport {
				self.timeline.follow_paused.insert(work.into());

				self.timeline.navigation = None;

				self.set_voice_follow(false);
			}
		}

		let (work, thread) = (work.to_owned(), thread.to_owned());
		let epoch = self.timeline.native.epoch;

		self.timeline.native.requested = Some((work.clone(), thread.clone()));
		self.timeline.native.requested_turn =
			self.conversation_work().and_then(|work| work.active_turn_id);

		if !older {
			// Native-only conversations return before the legacy history reader.
			// They must still advance the shared background refresh timestamp.
			self.timeline.read_at = Some(std::time::Instant::now());
		}

		let sent_cursor = cursor.clone();

		if fill_viewport {
			frame_trace::startup_milestone("history-viewport-fill-request");
		} else if older {
			frame_trace::startup_milestone("history-older-request");
		} else {
			crate::startup_once!("native-history-request");
		}

		let request = cx.background_executor().spawn(async move {
			let runtime = Builder::new_current_thread().enable_all().build().ok()?;
			let result = runtime
				.block_on(AgentClient::new(profile).timeline(
					work_id,
					thread_id,
					cursor.map(WireText::new).transpose().ok()?,
				))
				.ok();

			if !older {
				crate::startup_once!("native-history-response");
			}

			result
		});

		self.timeline.native.task = Some(cx.spawn(async move |surface, cx| {
			let result = request.await;

			if fill_viewport {
				frame_trace::startup_milestone("history-viewport-fill-received");
			} else if !older {
				crate::startup_once!("native-history-received");
			}

			let _ = surface.update(cx, |s, cx| {
				if s.timeline.native.epoch != epoch {
					return;
				}

				s.finish_native_timeline_read(
					result,
					(work, thread),
					sent_cursor,
					fill_viewport,
					cx,
				);
			});
		}));

		if older || self.conversation_work().is_some_and(|work| self.native_history_loading(&work))
		{
			cx.notify();
		}
	}

	fn finish_native_timeline_read(
		&mut self,
		result: Option<AgentTimelineResult>,
		target: (String, String),
		sent_cursor: Option<String>,
		fill_viewport: bool,
		cx: &mut Context<Self>,
	) {
		let (work, thread) = target;

		if self.selected.as_deref() != Some(&work) || !self.conversation_matches(&work, &thread) {
			return;
		}

		self.timeline.native.task = None;

		let saved = matches!(result, Some(AgentTimelineResult::Saved { .. }));
		let result = self.validate_timeline_response(result, &sent_cursor, &work, &thread);

		if let Some(AgentTimelineResult::Summary { work_id, account_id, thread_id, items }) =
			&result
			&& sent_cursor.is_none()
			&& work_id.as_str() == work
			&& thread_id == &thread
		{
			let changed = self.refresh_native_summary(
				Binding {
					work: work.clone(),
					thread: thread.clone(),
					account: account_id.as_str().into(),
				},
				items.clone(),
			);

			if changed {
				cx.notify();
			}

			self.resume_list_branch_review(false, cx);

			return;
		}

		let mut changed = true;

		if let Some(AgentTimelineResult::Available { account_id, page, .. }) = result {
			let binding =
				Binding { work: work.clone(), thread, account: account_id.as_str().into() };
			let latest = sent_cursor.is_none();

			changed = !latest || !self.timeline.native.matches_page(&binding, &page);

			let accepted = match sent_cursor {
				Some(cursor) => {
					let accepted = self.prepend_native_history(&binding, &cursor, page);

					if accepted
						&& fill_viewport
						&& !self.timeline.follow_paused.contains(&binding.work)
					{
						self.cancel_native_scroll_anchor();

						if let Some(scroll) = self.timeline.scroll.get(&binding.work) {
							scroll.scroll_to_bottom();
						}
					}

					accepted
				},
				None => self.refresh_native_history(binding, page),
			};

			if accepted {
				if !latest && !fill_viewport {
					frame_trace::startup_milestone("history-older-applied");
				}

				changed |= latest && self.acknowledge_open_handoff(&work);
				self.timeline.native.saved_positions = saved;
				changed |= self.retire_native_output();

				self.timeline.native.recovered();
				self.observe_prompt_completion(cx);
				self.resume_list_branch_review(true, cx);
			} else if self.timeline.native.pagination == Pagination::Loading {
				changed = true;

				self.timeline.native.failed(None, std::time::Instant::now());
				self.resume_list_branch_review(false, cx);
			} else {
				changed = true;
				self.timeline.native.safety_buffering_turn_id = None;
				self.timeline.native.notice =
					Some("History changed or display limit reached. Refresh history.");

				self.resume_list_branch_review(false, cx);
			}
		} else {
			self.timeline.native.failed(result, std::time::Instant::now());
			self.resume_list_branch_review(false, cx);
		}

		if changed {
			cx.notify();
		}
	}

	fn validate_timeline_response(
		&mut self,
		result: Option<AgentTimelineResult>,
		sent_cursor: &Option<String>,
		work: &String,
		thread: &String,
	) -> Option<AgentTimelineResult> {
		match result {
			Some(AgentTimelineResult::Saved {
				work_id,
				account_id,
				thread_id,
				items,
				observed_activities,
				scheduled_followup_turns,
				next_cursor,
			}) if work_id.as_str() == *work && thread_id == *thread => {
				let binding = Binding {
					work: work.clone(),
					thread: thread.clone(),
					account: account_id.as_str().into(),
				};

				self.timeline
					.native
					.saved_page(
						&binding,
						sent_cursor.as_deref(),
						items,
						next_cursor,
						observed_activities,
						scheduled_followup_turns,
					)
					.map(|page| AgentTimelineResult::Available { work_id, account_id, page })
			},
			other => other,
		}
	}
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct ItemKey(String, String);
impl ItemKey {
	pub(super) fn new(turn: &str, item: &str) -> Self {
		Self(turn.into(), item.into())
	}

	pub(super) fn for_entry(entry: &AgentTimelineEntry) -> Option<Self> {
		match &entry.content {
			AgentTimelineContent::Item { turn_id, item_id, .. } =>
				Some(Self::new(turn_id, item_id)),
			_ => None,
		}
	}
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Binding {
	pub work: String,
	pub thread: String,
	pub account: String,
}

#[derive(Default)]
pub(super) struct Timeline {
	find: Panel,
	response_render_plan: RefCell<Option<CachedResponseRenderPlan>>,
	history_groups: RefCell<Option<(u64, Rc<HistoryGroups>)>>,
	arrival: ContentArrival,
	preview: Preview,
	input_receipts: InputReceipts,
	pub task: Option<Task<()>>,
	pub epoch: u64,
	pub revision: u64,
	pub binding: Option<Binding>,
	pub entries: Vec<AgentTimelineEntry>,
	pub observed_activities: Vec<AgentActivityDto>,
	terminal_turns: BTreeMap<String, AgentTimelineTurnOutcome>,
	scheduled_followup_turns: BTreeSet<String>,
	schedule_markers: Markers,
	/// Stored-item pages use view-local layout keys, never native timeline ordinals.
	saved_positions: bool,
	pub safety_buffering_turn_id: Option<String>,
	pub weather: BTreeMap<String, Vec<WeatherForecast>>,
	pub source_threads: BTreeMap<u64, String>,
	summary: Vec<AgentTimelineContent>,
	summary_focus: RefCell<BTreeMap<String, FocusHandle>>,
	pub older_cursor: Option<String>,
	pub prefetch_requested: bool,
	pagination: Pagination,
	pub opening_session: Option<String>,
	requested: Option<(String, String)>,
	requested_turn: Option<String>,
	retry_at: Option<std::time::Instant>,
	failures: u32,
	unsupported: bool,
	browsing_window: bool,
	expanded_turns: BTreeSet<String>,
	viewport: Viewport,
	arrivals: Arrivals,
	completions: Completions,
	notice: Option<&'static str>,
	seen_cursors: BTreeSet<String>,
}
impl Timeline {
	fn history_groups(&self) -> Rc<HistoryGroups> {
		if self.saved_positions
			&& let Some((revision, groups)) = self.history_groups.borrow().as_ref()
			&& *revision == self.revision
		{
			return Rc::clone(groups);
		}

		let groups = Rc::new(HistoryGroups {
			voices: history::groups(&self.entries),
			waits: waits::groups(&self.entries, &(0..self.entries.len()).collect::<Vec<_>>()),
			replied_turns: self
				.entries
				.iter()
				.filter_map(|entry| match &entry.content {
					AgentTimelineContent::Item { turn_id, kind, .. } if kind == "agentMessage" =>
						Some(turn_id.clone()),
					_ => None,
				})
				.collect(),
			voice_tail_turns: history::tail_flush_turns(&self.entries)
				.into_iter()
				.map(str::to_owned)
				.collect(),
		});

		if self.saved_positions {
			self.history_groups.replace(Some((self.revision, Rc::clone(&groups))));
		}

		groups
	}

	fn located_entry(&self, request: &ItemContextRequest) -> Option<&AgentTimelineEntry> {
		let binding = self.binding.as_ref().filter(|b| b.work == request.work_id.as_str())?;

		self.entries.iter().find(|entry| {
			self.source_threads.get(&entry.position).unwrap_or(&binding.thread)
				== request.thread_id.as_str()
				&& matches!(&entry.content, AgentTimelineContent::Item { turn_id, item_id, .. }
					if turn_id == request.turn_id.as_str() && item_id == request.item_id.as_str())
		})
	}

	pub(super) fn history_processes(&self) -> Vec<HistoryProcess> {
		groups::responses_with_observations(
			&self.entries,
			&BTreeSet::new(),
			&self.observed_activities,
			&self.terminal_turns,
			&self.scheduled_followup_turns,
		)
		.into_iter()
		.filter_map(|group| {
			Some(HistoryProcess {
				input_index: group.input_index?,
				final_index: group.final_index,
				count: group.count,
			})
		})
		.collect()
	}

	pub(super) fn reveal_history_mark(&mut self, mark: &super::HistoryKey) {
		let super::HistoryKey::Native { thread, position, kind, id } = mark else { return };

		if self.binding.as_ref().is_none_or(|binding| binding.thread != *thread) {
			return;
		}

		let Some(index) =
			self.entries.iter().position(|entry| key(entry) == (*position, *kind, id.as_str()))
		else {
			return;
		};

		if let Some(group) = groups::with_observations(
			&self.entries,
			&self.expanded_turns,
			&[],
			&self.terminal_turns,
			&self.scheduled_followup_turns,
		)
		.into_iter()
		.find(|group| group.indices.contains(&index))
		{
			self.expanded_turns.insert(group.turn);
		}
	}

	pub(super) fn history_input_for_turn(&self, turn: &str) -> Option<&AgentTimelineEntry> {
		let input = |entry: &&AgentTimelineEntry| {
			matches!(&entry.content,
			AgentTimelineContent::Item { kind, .. } if matches!(kind.as_str(), "userMessage" | "agentInput"))
		};

		if let Some(entry) = self.entries.iter().rev().find(|entry| {
			input(entry)
				&& matches!(
			&entry.content, AgentTimelineContent::Item { turn_id, .. } if turn_id == turn)
		}) {
			return Some(entry);
		}

		let first = self.entries.iter().position(|entry| {
			matches!(&entry.content,
			AgentTimelineContent::Item { turn_id, .. } if turn_id == turn)
		})?;

		self.entries[..first].iter().rev().find(input)
	}

	fn saved_page(
		&self,
		binding: &Binding,
		cursor: Option<&str>,
		mut items: Vec<AgentTimelineContent>,
		next_cursor: Option<String>,
		observed_activities: Vec<AgentActivityDto>,
		scheduled_followup_turns: BTreeSet<String>,
	) -> Option<AgentTimelinePage> {
		let same = self.saved_positions && self.binding.as_ref() == Some(binding);

		if cursor.is_some() {
			if !same || self.older_cursor.as_deref() != cursor {
				return None;
			}

			items.retain(|item| {
				!self.entries.iter().any(|old| same_content_identity(item, &old.content))
			});
		}

		let first = if cursor.is_some() {
			self.entries.first()?.position.checked_sub(items.len() as u64)?
		} else if same {
			items
				.first()
				.and_then(|item| {
					self.entries.iter().find(|old| same_content_identity(item, &old.content))
				})
				.map(|entry| entry.position)
				.unwrap_or(1_u64 << 62)
		} else {
			1_u64 << 62
		};

		Some(AgentTimelinePage {
			thread_id: binding.thread.clone(),
			entries: items
				.into_iter()
				.enumerate()
				.map(|(offset, content)| AgentTimelineEntry {
					position: first + offset as u64,
					content,
				})
				.collect(),
			next_cursor,
			source_threads: Default::default(),
			weather: Default::default(),
			thread_token_total: None,
			thread_token_breakdown: None,
			thread_metrics: None,
			safety_buffering_turn_id: None,
			observed_activities,
			terminal_turns: Default::default(),
			scheduled_followup_turns,
			active_realtime_session_at_page_start: None,
		})
	}

	fn matches_page(&self, binding: &Binding, page: &AgentTimelinePage) -> bool {
		self.binding.as_ref() == Some(binding)
			&& page.thread_id == binding.thread
			&& self.entries == page.entries
			&& self.observed_activities == page.observed_activities
			&& page.scheduled_followup_turns.is_subset(&self.scheduled_followup_turns)
			&& page
				.terminal_turns
				.iter()
				.all(|(turn, outcome)| self.terminal_turns.get(turn) == Some(outcome))
			&& self.summary.is_empty()
			&& self.weather == page.weather
			&& self.safety_buffering_turn_id == page.safety_buffering_turn_id
			&& self.older_cursor == page.next_cursor
			&& self.opening_session == page.active_realtime_session_at_page_start
			&& self.notice.is_none()
			&& self.pagination == Pagination::Idle
			&& !self.viewport.latest_requested()
	}

	pub(super) fn cancel_read(&mut self) {
		self.task = None;

		self.input_receipts.cancel_read();

		self.epoch = self.epoch.wrapping_add(1);

		if self.pagination == Pagination::Loading {
			self.pagination = Pagination::Idle;
		}
	}

	pub(super) fn invalidate_read(&mut self) {
		self.cancel_read();

		self.pagination = Pagination::Idle;

		self.recovered();
	}

	pub(super) fn visible_items(&self) -> impl DoubleEndedIterator<Item = &AgentTimelineContent> {
		self.entries.iter().map(|entry| &entry.content).chain(self.summary.iter())
	}

	/// Exclude stitched history from a different native conversation.
	pub(super) fn thread_items<'a>(
		&'a self,
		thread: &str,
	) -> impl DoubleEndedIterator<Item = &'a AgentTimelineContent> {
		self.binding.as_ref().filter(|b| b.thread == thread).into_iter().flat_map(move |binding| {
			self.entries
				.iter()
				.filter(move |entry| {
					self.source_threads.get(&entry.position).is_none_or(|id| id == &binding.thread)
				})
				.map(|entry| &entry.content)
				.chain(self.summary.iter())
		})
	}

	pub(super) fn summary_only(&self) -> bool {
		!self.summary.is_empty()
	}

	pub(super) fn reset(&mut self) {
		*self = Self { epoch: self.epoch.wrapping_add(1), ..Default::default() };
	}

	fn can_retry(&self, now: std::time::Instant) -> bool {
		!self.browsing_window && self.retry_at.is_none_or(|at| now >= at)
	}

	fn can_prefetch_older(&self, now: std::time::Instant) -> bool {
		// An older display window can still page backward after its newest rows are trimmed.
		self.pagination == Pagination::Idle && self.retry_at.is_none_or(|at| now >= at)
	}

	fn retry_after_turn_change(&mut self, turn: Option<&str>) {
		// A fresh paginated native thread reports method-not-found until its first
		// turn creates history. Recheck after new execution evidence, not every poll.
		if self.unsupported && turn.is_some() && turn != self.requested_turn.as_deref() {
			self.recovered();
		}
	}

	fn recovered(&mut self) {
		self.retry_at = None;
		self.failures = 0;
		self.unsupported = false;
		self.notice = None;
	}

	fn failed(&mut self, result: Option<AgentTimelineResult>, now: std::time::Instant) {
		if self.pagination == Pagination::Loading {
			// Keep the verified page and cursor so the reader can retry in place.
			self.pagination = Pagination::Failed;

			return;
		}

		self.clear_page();

		self.unsupported = matches!(result, Some(AgentTimelineResult::Unsupported));
		self.failures = self.failures.saturating_add(1);

		// Native background migration can make a legacy thread readable without
		// another turn or process replacement. Recheck infrequently while selected.
		let delay = if self.unsupported {
			300
		} else {
			(5_u64 << self.failures.saturating_sub(1).min(3)).min(30)
		};

		self.retry_at = Some(now + Duration::from_secs(delay));
		self.notice = Some(if self.unsupported {
			"Earlier conversation history is unavailable."
		} else {
			"Could not load the full conversation. Retrying…"
		});
	}

	fn accept_summary(&mut self, binding: Binding, items: Vec<AgentTimelineContent>) {
		self.clear_page();

		self.binding = Some(binding);
		self.summary = items;

		self.recovered();

		self.retry_at = Some(std::time::Instant::now() + Duration::from_secs(30));
		self.notice = Some(SUMMARY_NOTICE);
	}

	fn clear_page(&mut self) {
		self.saved_positions = false;
		*self.history_groups.get_mut() = None;

		self.summary_focus.borrow_mut().clear();
		self.find.invalidate_targets();

		self.revision = self.revision.wrapping_add(1);

		self.preview.clear();

		self.viewport = Default::default();
		self.arrivals = Default::default();
		self.completions = Default::default();
		self.binding = None;

		self.entries.clear();
		self.observed_activities.clear();
		self.terminal_turns.clear();
		self.scheduled_followup_turns.clear();

		self.schedule_markers = Default::default();

		self.weather.clear();
		self.source_threads.clear();

		self.safety_buffering_turn_id = None;

		self.summary.clear();

		self.older_cursor = None;
		self.pagination = Pagination::Idle;
		self.opening_session = None;

		self.seen_cursors.clear();

		self.browsing_window = false;
	}

	fn refresh(&mut self, binding: Binding, page: AgentTimelinePage) -> bool {
		if page.thread_id != binding.thread || !valid_entries(&page.entries) {
			return false;
		}

		let overlap = page
			.entries
			.first()
			.and_then(|first| self.entries.iter().position(|old| key(old) == key(first)));

		if self.binding.as_ref() == Some(&binding)
			&& let Some(start) = overlap
			&& self.entries[start..]
				.iter()
				.zip(&page.entries)
				.all(|(old, new)| key(old) == key(new))
			&& page.entries.len() >= self.entries.len() - start
			&& bounded(self.entries[..start].iter().chain(&page.entries))
		{
			self.arrivals.observe(&page.entries, !ui_motion::reduced());

			self.safety_buffering_turn_id = page.safety_buffering_turn_id;

			self.weather.extend(page.weather);
			self.source_threads.extend(page.source_threads);

			if self.entries[start..] != page.entries
				|| !self.observed_activities.is_empty()
				|| !page.observed_activities.is_empty()
				|| !page.scheduled_followup_turns.is_subset(&self.scheduled_followup_turns)
				|| page
					.terminal_turns
					.iter()
					.any(|(turn, outcome)| self.terminal_turns.get(turn) != Some(outcome))
			{
				self.viewport.clear_process_rows();
			}

			self.merge_observed(page.observed_activities, &page.entries);
			self.find.invalidate_targets();
			self.entries.splice(start.., page.entries);
			self.merge_turn_metadata(page.terminal_turns, page.scheduled_followup_turns);

			*self.response_render_plan.get_mut() = None;
			*self.history_groups.get_mut() = None;

			return true;
		}

		// Without overlap the middle is unknown. Restart at the native page boundary;
		// retaining old rows here would hide an unobserved gap behind a false adjacency.
		self.replace(binding, page)
	}

	pub(super) fn replace(&mut self, binding: Binding, page: AgentTimelinePage) -> bool {
		if page.thread_id != binding.thread
			|| !valid_entries(&page.entries)
			|| !bounded(&page.entries)
		{
			return false;
		}

		let changed = self.binding.as_ref() != Some(&binding)
			|| self.entries != page.entries
			|| self.observed_activities != page.observed_activities
			|| !page.scheduled_followup_turns.is_subset(&self.scheduled_followup_turns)
			|| page
				.terminal_turns
				.iter()
				.any(|(turn, outcome)| self.terminal_turns.get(turn) != Some(outcome))
			|| self.weather != page.weather
			|| !self.summary.is_empty();

		self.summary.clear();

		if changed {
			self.viewport = Default::default();
			self.revision = self.revision.wrapping_add(1);
		}
		if self.binding.as_ref() != Some(&binding) {
			self.expanded_turns.clear();
			self.preview.clear();
			self.terminal_turns.clear();
			self.scheduled_followup_turns.clear();

			self.schedule_markers = Default::default();
		}

		// An explicit read or a gap replaces the viewport, not an appended live row.
		self.arrivals = Default::default();

		self.completions.replace_history(self.binding.as_ref() == Some(&binding));
		self.arrivals.observe(&page.entries, false);

		self.binding = Some(binding);
		self.safety_buffering_turn_id = page.safety_buffering_turn_id;
		self.weather = page.weather;
		self.source_threads = page.source_threads;
		self.entries = page.entries;

		self.find.invalidate_targets();

		self.observed_activities = page.observed_activities;

		self.merge_turn_metadata(page.terminal_turns, page.scheduled_followup_turns);

		self.older_cursor = page.next_cursor;
		self.pagination = Pagination::Idle;
		self.opening_session = page.active_realtime_session_at_page_start;

		self.seen_cursors.clear();

		self.browsing_window = false;

		true
	}

	pub(super) fn prepend(
		&mut self,
		binding: &Binding,
		cursor: &str,
		page: AgentTimelinePage,
	) -> bool {
		if self.binding.as_ref().is_some_and(|current| {
			current.work == binding.work
				&& current.thread == binding.thread
				&& current.account != binding.account
		}) {
			self.clear_page();

			return false;
		}

		let mut budget = TimelineBudget::default();

		if self.binding.as_ref() != Some(binding)
			|| page.thread_id != binding.thread
			|| self.older_cursor.as_deref() != Some(cursor)
			|| self.seen_cursors.contains(cursor)
			|| page.next_cursor.as_deref() == Some(cursor)
			|| page.next_cursor.as_ref().is_some_and(|next| self.seen_cursors.contains(next))
			|| !valid_entries(&page.entries)
			|| !page.entries.iter().all(|entry| budget.admit(entry))
			|| (page.entries.is_empty() && page.next_cursor.is_some())
			|| page
				.entries
				.last()
				.zip(self.entries.first())
				.is_some_and(|(older, newer)| key(older) >= key(newer))
		{
			return false;
		}

		self.seen_cursors.insert(cursor.into());

		if !page.entries.is_empty() {
			self.opening_session = page.active_realtime_session_at_page_start;
		}

		self.weather.extend(page.weather);
		self.source_threads.extend(page.source_threads);
		self.merge_observed(page.observed_activities, &page.entries);

		let retained = self.entries.iter().take_while(|entry| budget.admit(entry)).count();

		if retained < self.entries.len() {
			self.entries.truncate(retained);

			self.browsing_window = true;
		}

		self.entries.splice(0..0, page.entries);
		self.merge_turn_metadata(page.terminal_turns, page.scheduled_followup_turns);
		self.find.invalidate_targets();

		self.revision = self.revision.wrapping_add(1);
		self.older_cursor = page.next_cursor;
		self.pagination = Pagination::Idle;

		self.viewport.retain(&self.entries);

		true
	}

	fn merge_turn_metadata(
		&mut self,
		terminal: BTreeMap<String, AgentTimelineTurnOutcome>,
		scheduled: BTreeSet<String>,
	) {
		self.terminal_turns.extend(terminal);
		self.scheduled_followup_turns.extend(scheduled);

		if self.terminal_turns.is_empty() && self.scheduled_followup_turns.is_empty() {
			return;
		}

		let retained: BTreeSet<_> = self
			.entries
			.iter()
			.filter_map(|entry| match &entry.content {
				AgentTimelineContent::Item { turn_id, .. }
				| AgentTimelineContent::TurnBoundary { turn_id, .. } => Some(turn_id.as_str()),
				_ => None,
			})
			.collect();

		self.terminal_turns.retain(|turn, _| retained.contains(turn.as_str()));
		self.scheduled_followup_turns.retain(|turn| retained.contains(turn.as_str()));
	}

	fn merge_observed(&mut self, incoming: Vec<AgentActivityDto>, page: &[AgentTimelineEntry]) {
		self.observed_activities.retain(|activity| {
			!page.iter().any(|entry| match &entry.content {
				AgentTimelineContent::Item { turn_id, .. }
				| AgentTimelineContent::TurnBoundary { turn_id, .. } => turn_id == &activity.turn_id,
				_ => false,
			})
		});

		for activity in incoming {
			self.observed_activities
				.retain(|old| old.turn_id != activity.turn_id || old.item_id != activity.item_id);
			self.observed_activities.push(activity);
		}

		self.observed_activities.sort_by_key(|activity| activity.native_timestamp_ms);
	}
}

pub(super) struct HistoryProcess {
	pub input_index: usize,
	pub final_index: usize,
	pub count: usize,
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct TurnNotice<'a> {
	pub(super) kind: TurnNoticeKind,
	pub(super) reason: Option<&'a AgentTimelineError>,
}
impl<'a> TurnNotice<'a> {
	fn new(status: Option<&str>, error: Option<&'a AgentTimelineError>) -> Option<Self> {
		let reason = error.filter(|error| !error.message.trim().is_empty());
		let kind = TurnNoticeKind::from_status(status)
			.or_else(|| reason.map(|_| TurnNoticeKind::Failed))?;

		Some(Self { kind, reason })
	}
}

#[derive(Clone, Copy)]
struct TurnFooter<'a> {
	metrics: bool,
	notice: Option<TurnNotice<'a>>,
}
impl<'a> TurnFooter<'a> {
	fn for_boundary(
		content: &'a AgentTimelineContent,
		replied_turns: &BTreeSet<String>,
		voice_tail_turns: &BTreeSet<String>,
	) -> Option<Self> {
		let AgentTimelineContent::TurnBoundary {
			completed: true,
			turn_id,
			status,
			error,
			duration_ms,
			timing,
			usage,
			..
		} = content
		else {
			return None;
		};
		let outcome = TurnNoticeKind::from_status(status.as_deref());
		let metrics = !replied_turns.contains(turn_id)
			&& (!voice_tail_turns.contains(turn_id.as_str())
				|| outcome.is_some()
				|| error.is_some())
			&& (outcome.is_none() || duration_ms.is_some() || usage.is_some() || timing.is_some());
		let notice = TurnNotice::new(status.as_deref(), error.as_ref());

		(metrics || notice.is_some()).then_some(Self { metrics, notice })
	}
}

struct DeferredTurnNotice<'a> {
	turn: &'a str,
	notice: TurnNotice<'a>,
	boundary: Option<usize>,
}

struct DeferredTurnNotices<'a> {
	before: BTreeMap<usize, DeferredTurnNotice<'a>>,
	physical: BTreeSet<usize>,
}
impl<'a> DeferredTurnNotices<'a> {
	fn new(
		entries: &'a [AgentTimelineEntry],
		outcomes: &'a BTreeMap<String, AgentTimelineTurnOutcome>,
		active_turn: Option<&str>,
	) -> Self {
		let mut last_items = BTreeMap::new();
		let mut boundaries = BTreeMap::new();

		for (index, entry) in entries.iter().enumerate() {
			match &entry.content {
				AgentTimelineContent::Item { turn_id, .. } => {
					last_items.insert(turn_id, index);
				},
				AgentTimelineContent::TurnBoundary {
					turn_id,
					completed: true,
					status,
					error,
					..
				} => {
					boundaries.insert(
						turn_id,
						(index, TurnNotice::new(status.as_deref(), error.as_ref())),
					);
				},
				_ => {},
			}
		}

		let mut before = BTreeMap::new();
		let mut physical = BTreeSet::new();

		for (turn, last) in last_items {
			let supplemental = outcomes
				.get(turn)
				.filter(|_| active_turn != Some(turn.as_str()))
				.and_then(|outcome| TurnNotice::new(Some(&outcome.status), outcome.error.as_ref()));

			if let Some(&(boundary, native)) = boundaries.get(turn) {
				let notice = native
					.map(|notice| TurnNotice {
						reason: notice.reason.or(supplemental.and_then(|notice| notice.reason)),
						..notice
					})
					.or(supplemental);

				if let Some(notice) = notice
					&& (boundary < last || native != Some(notice))
				{
					physical.insert(boundary);
					before.insert(
						last.max(boundary) + 1,
						DeferredTurnNotice { turn, notice, boundary: Some(boundary) },
					);
				}
			} else if let Some(notice) = supplemental {
				before.insert(last + 1, DeferredTurnNotice { turn, notice, boundary: None });
			}
		}

		Self { before, physical }
	}
}

struct CachedResponseRenderPlan {
	revision: u64,
	expanded_turns: BTreeSet<String>,
	find_key: Option<Key>,
	suppressed_terminal_turn: Option<String>,
	plan: Rc<groups::RenderPlan>,
}

struct HistoryGroups {
	voices: Vec<Conversation>,
	waits: BTreeMap<usize, waits::Group>,
	replied_turns: BTreeSet<String>,
	voice_tail_turns: BTreeSet<String>,
}

struct HistoryLayout<'a> {
	work: Rc<AgentWorkItemDto>,
	plan: Rc<groups::RenderPlan>,
	notices: DeferredTurnNotices<'a>,
	waits: BTreeMap<usize, &'a waits::Group>,
	wait_hidden: BTreeSet<usize>,
	batches: BTreeMap<usize, ToolBatch>,
	batch_hidden: BTreeSet<usize>,
	voice_headers: BTreeMap<usize, &'a Conversation>,
	voice_hidden: BTreeSet<usize>,
}
impl HistoryLayout<'_> {
	fn row_footer<'a>(
		&self,
		index: usize,
		entry: &'a AgentTimelineEntry,
		groups: &HistoryGroups,
	) -> Option<TurnFooter<'a>> {
		if self.notices.physical.contains(&index) {
			None
		} else {
			TurnFooter::for_boundary(
				&entry.content,
				&groups.replied_turns,
				&groups.voice_tail_turns,
			)
		}
	}

	fn row_hidden(
		&self,
		index: usize,
		entry: &AgentTimelineEntry,
		footer: Option<TurnFooter<'_>>,
	) -> bool {
		let empty_boundary =
			matches!(entry.content, AgentTimelineContent::TurnBoundary { .. }) && footer.is_none();

		empty_boundary
			|| self.plan.collapsed.contains(&index)
			|| self.wait_hidden.contains(&index)
			|| self.batch_hidden.contains(&index)
	}

	fn follows_output(&self, entries: &[AgentTimelineEntry], prior: usize, turn: &str) -> bool {
		follows_turn_output(&entries[prior], self.plan.header(prior), turn)
	}
}

#[derive(Default)]
struct TimelineBudget {
	entries: usize,
	bytes: usize,
}
impl TimelineBudget {
	fn admit(&mut self, entry: &AgentTimelineEntry) -> bool {
		if self.entries == 1_000 {
			return false;
		}

		let Ok(encoded) = serde_json::to_vec(entry) else { return false };

		if self.bytes + encoded.len() > 2 * 1_024 * 1_024 {
			return false;
		}

		self.entries += 1;
		self.bytes += encoded.len();

		true
	}
}

pub(super) fn key(entry: &AgentTimelineEntry) -> (u64, u8, &str) {
	let (kind, id) = match &entry.content {
		AgentTimelineContent::TurnBoundary { turn_id, completed: false, .. } => (0, turn_id),
		AgentTimelineContent::Item { item_id, .. } => (1, item_id),
		AgentTimelineContent::Speech { item_id, .. }
		| AgentTimelineContent::VoiceBoundary { item_id, .. }
		| AgentTimelineContent::Promotion { item_id, .. } => (2, item_id),
		AgentTimelineContent::TurnBoundary { turn_id, completed: true, .. } => (3, turn_id),
	};

	(entry.position, kind, id)
}

fn follows_turn_output(
	entry: &AgentTimelineEntry,
	group: Option<&groups::Group>,
	turn: &str,
) -> bool {
	group.is_some_and(|group| group.turns.contains(turn))
		|| match &entry.content {
			AgentTimelineContent::Item { turn_id, kind, .. } =>
				turn_id == turn && !matches!(kind.as_str(), "userMessage" | "agentInput"),
			AgentTimelineContent::TurnBoundary { turn_id, .. } => turn_id == turn,
			_ => false,
		}
}

fn same_content_identity(a: &AgentTimelineContent, b: &AgentTimelineContent) -> bool {
	match (a, b) {
		(
			AgentTimelineContent::Item { turn_id: at, item_id: ai, .. },
			AgentTimelineContent::Item { turn_id: bt, item_id: bi, .. },
		) => at == bt && ai == bi,
		(
			AgentTimelineContent::TurnBoundary { turn_id: at, completed: ac, .. },
			AgentTimelineContent::TurnBoundary { turn_id: bt, completed: bc, .. },
		) => at == bt && ac == bc,
		_ => false,
	}
}

fn bounded<'a>(entries: impl IntoIterator<Item = &'a AgentTimelineEntry>) -> bool {
	let mut budget = TimelineBudget::default();

	entries.into_iter().all(|entry| budget.admit(entry))
}

fn valid_entries(entries: &[AgentTimelineEntry]) -> bool {
	entries.windows(2).all(|pair| key(&pair[0]) < key(&pair[1]))
}

#[cfg(test)]
mod tests {

	use std::{future, rc::Rc, thread};

	use futures_util::{SinkExt as _, StreamExt as _};
	use gpui::AppContext as _;
	use tokio_tungstenite::tungstenite::Message;

	use crate::{
		shell::agent_surface::native_timeline::{
			AgentHistoryResult, AgentSnapshotResult, AgentSurface, AgentTimelineContent,
			AgentTimelineEntry, AgentTimelinePage, Binding, EntityId, Pagination, Timeline,
			wire_test_support,
		},
		ui_cloudlet::State,
	};
	use decodex_protocol::{
		AgentTimelineResult, CURRENT_VERSION, ClientMessage, QueryPayload, QueryResultEnvelope,
		QueryResultPayload, ServerId, ServerMessage,
	};

	#[gpui::test]
	fn loading_activity_ignores_completed_items_old_turns_and_other_conversations(
		cx: &mut gpui::TestAppContext,
	) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);

			s.request = None;

			let mut work = s.snapshot.as_ref().expect("fixture").work_items[0].clone();

			work.codex_thread_id = Some("current-thread".into());
			work.active_turn_id = Some("current-turn".into());
			s.timeline.native.binding = Some(Binding { work: work.id.clone(), thread: "current-thread".into(), account: "account".into() });

			for (turn, status, kind, expected) in [
				("old-turn", "running", "webSearch", State::Working),
				("current-turn", "completed", "webSearch", State::Working),
				("current-turn", "running", "webSearch", State::Reading),
				("current-turn", "running", "fileChange", State::Writing),
				("current-turn", "running", "imageView", State::Inspecting),
			] {
				let activity = serde_json::from_value(serde_json::json!({"turn_id":turn,"item_id":"activity","kind":kind,"status":status,"label":"Activity","detail":""})).expect("activity fixture");

				s.timeline.native.entries = vec![AgentTimelineEntry { position: 1, content: AgentTimelineContent::Item {
					turn_id: turn.into(), item_id: "activity".into(), kind: kind.into(), phase: None, text: String::new(), truncated: false, activity: Some(activity), collaboration: None, attachments: vec![],
				} }];

				assert_eq!(s.working_presentation(&work).0, expected);
			}

			s.timeline.native.binding.as_mut().expect("binding").thread = "other-thread".into();

			assert_eq!(s.working_presentation(&work).0, State::Working);
		});
	}

	#[gpui::test]
	fn confirmed_native_history_is_readable_while_execution_recovery_is_pending(
		cx: &mut gpui::TestAppContext,
	) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);

			let snapshot = s.snapshot.as_mut().unwrap();

			snapshot.connection_initializing = true;
			snapshot.runtime_source = None;

			let work = snapshot
				.work_items
				.iter_mut()
				.find(|work| Some(&work.id) == s.selected.as_ref())
				.unwrap();

			work.codex_thread_id = Some("selected-native-history".into());

			let work = work.id.clone();

			s.composer.update(cx, |input, cx| input.set_content("Keep my draft", cx));
			s.load_history(cx);

			assert!(s.workspace_connecting());
			assert!(s.timeline.native.requested.is_none());

			s.snapshot.as_mut().unwrap().runtime_source =
				Some(EntityId::new("confirmed-source").unwrap());

			s.load_history(cx);

			assert!(!s.workspace_connecting());
			assert!(s.read_connection_ready());
			assert_eq!(s.timeline.native.requested, Some((work, "selected-native-history".into())));
			assert!(!s.command_connection_ready());

			s.submit(cx);

			assert!(!s.sending);
			assert!(s.submission.command.is_none());
			assert_eq!(s.composer.read(cx).content(), "Keep my draft");

			cx.notify();
		});

		visual.update(|window, cx| window.draw(cx).clear(cx));

		assert!(visual.debug_bounds("workspace-connecting").is_none());
		assert!(visual.debug_bounds("workspace-transcript").is_some());
	}

	#[gpui::test]
	fn pending_native_read_does_not_flash_local_records(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		visual.simulate_resize(gpui::size(gpui::px(1_400.), gpui::px(1_400.)));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);

			let work = s
				.snapshot
				.as_mut()
				.unwrap()
				.work_items
				.iter_mut()
				.find(|w| Some(&w.id) == s.selected.as_ref())
				.unwrap();

			work.codex_thread_id = Some("thread".into());
			s.timeline.native.requested = Some((work.id.clone(), "thread".into()));
			s.timeline.native.task = Some(cx.spawn(async |_, _| future::pending::<()>().await));

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("saved-local-history").is_none());

		thread::sleep(std::time::Duration::from_millis(390));

		// Deliver the requested animation frame, as the native window does.
		visual.update(crate::ui_frame::draw_frame);

		for (width, height) in [(1_400., 1_400.), (760., 500.)] {
			visual.simulate_resize(gpui::size(gpui::px(width), gpui::px(height)));
			visual.update(crate::ui_frame::draw_frame);

			let viewport = visual.debug_bounds("workspace-transcript").unwrap();
			let composer = visual.debug_bounds("floating-composer").unwrap();
			let loader = visual.debug_bounds("loading-feedback-Loading conversation").unwrap();
			let expected = gpui::point(composer.center().x, (viewport.top() + composer.top()) / 2.);

			assert!(
				(loader.center().x - expected.x).abs() < gpui::px(1.)
					&& (loader.center().y - expected.y).abs() < gpui::px(1.),
				"loader {loader:?}, expected {expected:?}"
			);
		}

		assert!(visual.debug_bounds("saved-local-history").is_none());

		// Workspace connection feedback takes precedence over history loading.
		surface.update(visual, |s, cx| {
			s.snapshot.as_mut().unwrap().connection_initializing = true;

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("loading-feedback-Loading conversation").is_none());
		assert!(visual.debug_bounds("loading-feedback-Opening workspace").is_some());

		surface.update(visual, |s, cx| {
			s.snapshot.as_mut().unwrap().connection_initializing = false;

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("loading-feedback-Loading conversation").is_some());
		assert!(visual.debug_bounds("loading-feedback-Opening workspace").is_none());

		// A failed native read never reveals a second local transcript.
		surface.update(visual, |s, cx| {
			s.timeline.native.task = None;

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("loading-feedback-Loading conversation").is_none());
		assert!(visual.debug_bounds("saved-local-history").is_none());

		// Retrying also keeps the canonical source instead of a local transcript.
		surface.update(visual, |s, cx| {
			s.timeline.native.failed(None, std::time::Instant::now());

			s.timeline.native.task = Some(cx.spawn(async |_, _| future::pending::<()>().await));

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("saved-local-history").is_none());
	}

	#[gpui::test]
	fn readable_native_first_page_fills_the_viewport_without_scroll(cx: &mut gpui::TestAppContext) {
		let (_root, profile, server) = wire_test_support::fixture(|_| async {});
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		visual.simulate_resize(gpui::size(gpui::px(1_400.), gpui::px(900.)));

		let owner = surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);

			s.workspace.graph_visible = false;

			let owner = s.selected.clone().unwrap();

			for work in &mut s.snapshot.as_mut().unwrap().work_items {
				if work.id == owner {
					work.codex_thread_id = Some("thread".into());
				}
			}

			let latest = AgentTimelineEntry {
				position: 10,
				content: AgentTimelineContent::Item {
					turn_id: "turn".into(),
					item_id: "reply".into(),
					kind: "agentMessage".into(),
					phase: Some("final_answer".into()),
					text: "The most recent reply fits on one line.".into(),
					truncated: false,
					activity: None,
					attachments: Vec::new(),
					collaboration: None,
				},
			};

			assert!(s.timeline.native.replace(
				Binding { work: owner.clone(), ..binding() },
				page(vec![latest], Some("older"), None),
			));

			owner
		});

		visual.update(crate::ui_frame::draw_current_frame);

		surface.update(visual, |s, _| {
			s.profile = Some(profile);

			assert!(!s.timeline.follow_paused.contains(&owner));
			assert!(s.history_viewport_underfilled(&owner));
			assert!(s.history_viewport_fill_ready());
		});

		server.join().unwrap();
	}

	#[gpui::test]
	fn earlier_history_stays_quiet_and_retries_the_failed_cursor(cx: &mut gpui::TestAppContext) {
		let (_root, profile, server) = wire_test_support::fixture(serve_older_cursor);
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		visual.simulate_resize(gpui::size(gpui::px(1_400.), gpui::px(700.)));

		let binding = surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);

			s.workspace.graph_visible = false;
			s.profile = None;

			let work = s
				.snapshot
				.as_mut()
				.unwrap()
				.work_items
				.iter_mut()
				.find(|work| Some(&work.id) == s.selected.as_ref())
				.unwrap();

			work.codex_thread_id = Some("thread".into());

			let binding = Binding {
				work: work.id.clone(),
				thread: "thread".into(),
				account: "account".into(),
			};

			assert!(
				s.timeline
					.native
					.replace(binding.clone(), page(vec![boundary(10, true)], Some("older"), None))
			);

			cx.notify();

			binding
		});

		visual.update(crate::ui_frame::draw_frame);

		assert!(visual.debug_bounds("native-timeline-older").is_none());

		surface.update(visual, |s, cx| {
			s.profile = Some(profile);
			s.timeline.native.prefetch_requested = true;

			s.timeline.follow_paused.insert(binding.work.clone());
			s.timeline.scroll[&binding.work].set_offset(gpui::point(gpui::px(0.), gpui::px(0.)));

			// The same automatic path must work while browsing beyond the retained window.
			s.timeline.native.browsing_window = true;

			assert!(s.prefetch_native_history(cx));
			assert_eq!(s.timeline.native.pagination, Pagination::Loading);
		});

		visual.update(crate::ui_frame::draw_frame);

		assert!(visual.debug_bounds("loading-feedback-Loading earlier history").is_none());

		for delay in [300, 16] {
			thread::sleep(std::time::Duration::from_millis(delay));

			visual.update(crate::ui_frame::draw_frame);
		}

		assert!(visual.debug_bounds("loading-feedback-Loading earlier history").is_some());

		visual.run_until_parked();
		visual.update(crate::ui_frame::draw_frame);

		surface.update(visual, |s, cx| {
			assert_eq!(s.timeline.native.entries, vec![boundary(10, true)]);
			assert_eq!(s.timeline.native.binding.as_ref(), Some(&binding));
			assert_eq!(s.timeline.native.older_cursor.as_deref(), Some("older"));
			assert_eq!(s.timeline.native.pagination, Pagination::Failed);
			assert!(s.timeline.native.notice.is_none());
			assert!(!s.history_viewport_fill_ready());

			s.timeline.native.prefetch_requested = true;

			s.prefetch_native_history(cx);

			assert!(s.timeline.native.task.is_none(), "failure waits for an explicit retry");
		});

		assert!(visual.debug_bounds("loading-feedback-Loading earlier history").is_none());

		let retry = visual.debug_bounds("native-timeline-retry").unwrap();

		visual.simulate_click(retry.center(), Default::default());
		visual.run_until_parked();
		visual.update(crate::ui_frame::draw_frame);

		assert_eq!(server.join().unwrap(), vec!["older", "older"]);

		surface.read_with(visual, |s, _| {
			assert_eq!(s.timeline.native.entries, vec![boundary(9, false), boundary(10, true)]);
			assert_eq!(s.timeline.native.pagination, Pagination::Idle);
			assert!(s.timeline.native.older_cursor.is_none());
		});

		assert!(visual.debug_bounds("loading-feedback-Loading earlier history").is_none());
		assert!(visual.debug_bounds("native-timeline-retry").is_none());
	}

	#[gpui::test]
	fn summary_turns_keep_steering_order_with_right_inputs_and_full_width_answers(
		cx: &mut gpui::TestAppContext,
	) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		visual.simulate_resize(gpui::size(gpui::px(1_400.), gpui::px(1_400.)));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);

			s.workspace.graph_visible = false;

			let work = s
				.snapshot
				.as_mut()
				.unwrap()
				.work_items
				.iter_mut()
				.find(|work| Some(&work.id) == s.selected.as_ref())
				.unwrap();

			work.codex_thread_id = Some("thread".into());

			let binding = Binding {
				work: work.id.clone(),
				thread: "thread".into(),
				account: "account".into(),
			};

			s.timeline.native.requested = Some((work.id.clone(), "thread".into()));

			let entries = [
				("one", "request", "userMessage", "First request"),
				("one", "steering", "userMessage", "Keep the first request"),
				("one", "answer", "agentMessage", "First answer"),
				("two", "next", "agentInput", "Check the invoice"),
				("two", "answer", "agentMessage", "Second answer"),
			]
			.into_iter()
			.map(|(turn, item, kind, text)| AgentTimelineContent::Item {
				turn_id: turn.into(),
				item_id: item.into(),
				kind: kind.into(),
				text: text.into(),
				phase: None,

				truncated: false,
				activity: None,
				attachments: vec![],
				collaboration: None,
			})
			.collect();

			s.timeline.native.accept_summary(binding, entries);
			cx.notify();
		});

		for width in [1_400., 1_800.] {
			visual.simulate_resize(gpui::size(gpui::px(width), gpui::px(1_400.)));
			visual.update(crate::ui_frame::draw_frame);

			let first = visual.debug_bounds("native-summary-exchange-one-request").unwrap();
			let next = visual.debug_bounds("native-summary-exchange-two-next").unwrap();
			let column = visual.debug_bounds("conversation-content").unwrap();
			let inset = gpui::px(crate::ui_theme::CONVERSATION_INSET);

			assert!(visual.debug_bounds("conversation-history-rail").is_none());
			assert!((first.left() - column.left() - inset).abs() <= gpui::px(1.));
			assert!((column.right() - first.right() - inset).abs() <= gpui::px(1.));

			let gap = gpui::px(crate::ui_theme::MESSAGE_GAP);

			assert!((next.top() - first.bottom() - gap).abs() <= gpui::px(1.));

			let request_row = visual.debug_bounds("native-summary-content-one-request").unwrap();
			let steering_row = visual.debug_bounds("native-summary-content-one-steering").unwrap();
			let answer_row = visual.debug_bounds("native-summary-content-one-answer").unwrap();

			assert_eq!(request_row.top(), first.top(), "input must not add a second gap");
			assert!((steering_row.top() - request_row.bottom() - gap).abs() <= gpui::px(1.));
			assert!((answer_row.top() - steering_row.bottom() - gap).abs() <= gpui::px(1.));

			let request =
				visual.debug_bounds(r#"["summary","agent","thread","one","request"]-0"#).unwrap();
			let steering =
				visual.debug_bounds(r#"["summary","agent","thread","one","steering"]-0"#).unwrap();
			let answer =
				visual.debug_bounds(r#"["summary","agent","thread","one","answer"]-0"#).unwrap();
			let task =
				visual.debug_bounds(r#"["summary","agent","thread","two","next"]-0"#).unwrap();
			let reply =
				visual.debug_bounds(r#"["summary","agent","thread","two","answer"]-0"#).unwrap();

			assert!(task.bottom() < reply.top());
			assert!(task.left() > reply.left() + gpui::px(50.));
			assert!(request.top() < steering.top() && steering.top() < answer.top());
			assert!(request.left() > answer.left() + gpui::px(50.));

			let inset = gpui::px(crate::ui_theme::USER_MESSAGE_INSET);

			assert!((first.right() - request.right() - inset).abs() <= gpui::px(1.));
			assert!((first.right() - steering.right() - inset).abs() <= gpui::px(1.));
			assert!((f32::from(first.left() - answer.left())).abs() <= 1.);
			assert!((f32::from(first.size.width - answer.size.width)).abs() <= 1.);
		}

		surface.read_with(visual, |s, _| assert_eq!(s.timeline.native.summary.len(), 5));
	}

	#[gpui::test]
	fn summary_recovery_renders_notice_and_copies_only_message_text(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		visual.simulate_resize(gpui::size(gpui::px(1_400.), gpui::px(1_400.)));

		let mut copy_key = String::new();

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);

			s.workspace.graph_visible = false;

			let work = s
				.snapshot
				.as_mut()
				.expect("snapshot")
				.work_items
				.iter_mut()
				.find(|w| Some(&w.id) == s.selected.as_ref())
				.expect("work");

			work.codex_thread_id = Some("thread".into());

			let binding = Binding {
				work: work.id.clone(),
				thread: "thread".into(),
				account: "account".into(),
			};

			copy_key = format!(
				"copy-{}",
				serde_json::json!(["summary", work.id, work.codex_thread_id, "turn", "answer"])
			);
			s.timeline.native.requested = Some((work.id.clone(), "thread".into()));

			s.timeline.native.accept_summary(
				binding,
				vec![AgentTimelineContent::Item {
					collaboration: None,
					phase: None,
					turn_id: "turn".into(),
					item_id: "answer".into(),
					kind: "agentMessage".into(),
					text: "Recovered **reply**".into(),
					truncated: false,

					activity: None,
					attachments: vec![],
				}],
			);
			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("native-summary-message").is_some());
		assert!(visual.debug_bounds("native-history-notice").is_some());

		let button =
			visual.debug_bounds(Box::leak(copy_key.into_boxed_str())).expect("summary copy action");

		visual.simulate_click(button.center(), gpui::Modifiers::default());
		visual.update(|_, cx| {
			assert_eq!(
				cx.read_from_clipboard().and_then(|v| v.text()),
				Some("Recovered **reply**".into())
			)
		});
		surface.update(visual, |s, cx| {
			s.timeline.native.reset();
			cx.notify();
		});
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("native-summary-message").is_none());
	}

	#[test]
	fn summary_recovery_never_reuses_timeline_positions_or_cursors() {
		let binding =
			Binding { work: "work".into(), thread: "thread".into(), account: "account".into() };
		let item = AgentTimelineContent::Item {
			collaboration: None,
			phase: None,
			turn_id: "turn".into(),
			item_id: "answer".into(),
			kind: "agentMessage".into(),
			text: "Recovered".into(),
			truncated: false,

			activity: None,
			attachments: vec![],
		};
		let mut state = Timeline::default();

		state.entries.push(AgentTimelineEntry { position: 42, content: item.clone() });

		state.older_cursor = Some("old".into());
		state.opening_session = Some("voice".into());

		state.accept_summary(binding.clone(), vec![item.clone()]);

		assert!(state.entries.is_empty());
		assert!(state.older_cursor.is_none() && state.opening_session.is_none());
		assert_eq!(state.summary, vec![item.clone()]);
		assert!(state.notice.expect("summary notice").contains("Intermediate activity"));
		assert!(state.refresh(
			binding,
			AgentTimelinePage {
				terminal_turns: Default::default(),
				scheduled_followup_turns: Default::default(),
				source_threads: Default::default(),
				thread_id: "thread".into(),
				entries: vec![AgentTimelineEntry { position: 77, content: item }],
				next_cursor: Some("real-cursor".into()),
				weather: Default::default(),
				thread_token_total: None,
				thread_token_breakdown: None,
				thread_metrics: None,
				safety_buffering_turn_id: None,
				observed_activities: Vec::new(),
				active_realtime_session_at_page_start: None
			}
		));

		state.recovered();

		assert!(state.summary.is_empty() && state.notice.is_none());
		assert_eq!(state.entries[0].position, 77);
		assert_eq!(state.older_cursor.as_deref(), Some("real-cursor"));

		state.reset();

		assert!(state.summary.is_empty() && state.binding.is_none());
	}

	#[gpui::test]
	fn repeated_summary_preserves_layout_until_content_or_navigation_changes(
		cx: &mut gpui::TestAppContext,
	) {
		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, _| {
			let item = AgentTimelineContent::Item {
				turn_id: "turn".into(),
				item_id: "answer".into(),
				kind: "agentMessage".into(),
				text: "A quiet reading plan".into(),
				phase: None,

				truncated: false,
				activity: None,
				attachments: vec![],
				collaboration: None,
			};
			let mut items = vec![item];

			assert!(s.refresh_native_summary(binding(), items.clone()));

			let revision = s.timeline.native.revision;

			for _ in 0..4 {
				assert!(!s.refresh_native_summary(binding(), items.clone()));
			}

			assert_eq!(
				s.timeline.native.revision, revision,
				"identical polls must not discard measured rows or scroll anchors"
			);

			if let AgentTimelineContent::Item { text, .. } = &mut items[0] {
				text.push_str(" updated");
			}

			assert!(s.refresh_native_summary(binding(), items.clone()));
			assert_ne!(s.timeline.native.revision, revision);

			s.timeline.native.viewport.request_latest();

			assert!(
				s.refresh_native_summary(binding(), items.clone()),
				"explicit navigation must still repaint"
			);

			s.timeline.native.notice = Some("Retrying native history");

			assert!(s.refresh_native_summary(binding(), items), "recovery must still repaint");
		});
	}

	#[gpui::test]
	fn prompt_handback_replaces_old_history_only_with_fresh_bound_pages(
		cx: &mut gpui::TestAppContext,
	) {
		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, cx| {
			s.visual_workspace_fixture(cx);

			let work = s.selected.clone().unwrap();

			s.snapshot
				.as_mut()
				.unwrap()
				.work_items
				.iter_mut()
				.find(|item| item.id == work)
				.unwrap()
				.codex_thread_id = Some("thread".into());

			let history = AgentHistoryResult::Available {
				questions: vec![],
				expired_question_ids: Vec::new(),
				missing_folder: None,
				questions_truncated: false,
				questions_recovering: false,
				misalignment: None,
				usage: None,
				entries: vec![],
				has_more: false,
				next_before: None,
				live: vec![],
			};

			s.history = Some((work.clone(), history.clone()));

			s.timeline.older_history.insert(work.clone(), (vec![], Some(99)));

			let binding =
				Binding { work: work.clone(), thread: "thread".into(), account: "account".into() };

			s.timeline
				.native
				.replace(binding, page(vec![boundary(9, false)], Some("old-cursor"), None));

			let epoch = s.timeline.native.epoch;
			let timeline = AgentTimelineResult::Available {
				work_id: EntityId::new(&work).unwrap(),
				account_id: EntityId::new("account").unwrap(),
				page: page(vec![boundary(1, true)], None, None),
			};

			assert!(
				s.restore_prompt_presentation(
					&work,
					"thread",
					AgentHistoryResult::Unavailable,
					timeline.clone(),
					cx
				)
				.is_err()
			);
			assert_eq!(s.timeline.native.entries[0].position, 9);
			assert!(s.timeline.older_history.contains_key(&work));

			let mut incomplete = history.clone();

			if let AgentHistoryResult::Available { questions_recovering, .. } = &mut incomplete {
				*questions_recovering = true;
			}

			assert!(
				s.restore_prompt_presentation(&work, "thread", incomplete, timeline.clone(), cx)
					.is_err()
			);

			let mut crossed = timeline.clone();

			if let AgentTimelineResult::Available { page, .. } = &mut crossed {
				page.thread_id = "foreign".into();
			}

			assert!(
				s.restore_prompt_presentation(&work, "thread", history.clone(), crossed, cx)
					.is_err()
			);

			s.restore_prompt_presentation(&work, "thread", history, timeline, cx).unwrap();

			assert_ne!(s.timeline.native.epoch, epoch);
			assert_eq!(s.timeline.native.entries, vec![boundary(1, true)]);
			assert!(s.timeline.native.older_cursor.is_none());
			assert!(!s.timeline.older_history.contains_key(&work));
			assert!(s.timeline.cache.contains_key(&work));
		});
	}

	fn binding() -> Binding {
		Binding { work: "work".into(), thread: "thread".into(), account: "account".into() }
	}

	#[test]
	fn native_refresh_replaces_an_unreported_operation_and_updates_its_result() {
		let activity = |status: &str| {
			serde_json::from_value(serde_json::json!({
				"turn_id":"turn", "item_id":"command", "kind":"commandExecution",
				"status":status, "label":"File read", "detail":""
			}))
			.unwrap()
		};
		let command = |status: &str| AgentTimelineEntry {
			position: 2,
			content: AgentTimelineContent::Item {
				turn_id: "turn".into(),
				item_id: "command".into(),
				kind: "commandExecution".into(),
				phase: None,
				text: String::new(),
				truncated: false,
				activity: Some(activity(status)),
				attachments: vec![],
				collaboration: None,
			},
		};
		let mut state = Timeline::default();
		let mut pending = page(vec![boundary(1, true)], None, None);

		pending.observed_activities.push(activity("unreported"));

		assert!(state.replace(binding(), pending));

		for status in ["completed", "failed"] {
			assert!(
				state
					.refresh(binding(), page(vec![boundary(1, true), command(status)], None, None))
			);
			assert!(state.observed_activities.is_empty());
			assert_eq!(state.entries.len(), 2);
			assert!(matches!(&state.entries[1].content,
				AgentTimelineContent::Item { activity: Some(item), .. } if item.status == status));
		}
	}

	#[test]
	fn stored_item_pages_keep_display_order_and_deduplicate_turn_boundaries() {
		let binding = binding();
		let item = |id: &str| AgentTimelineContent::Item {
			turn_id: "turn".into(),
			item_id: id.into(),
			kind: "agentMessage".into(),
			phase: Some("final_answer".into()),
			text: id.into(),
			truncated: false,
			attachments: vec![],
			activity: None,
			collaboration: None,
		};
		let terminal = boundary(0, true).content;
		let mut timeline = Timeline::default();
		let page = timeline
			.saved_page(
				&binding,
				None,
				vec![item("answer"), terminal.clone()],
				Some("saved:older".into()),
				vec![],
				Default::default(),
			)
			.unwrap();

		assert!(timeline.replace(binding.clone(), page));

		timeline.saved_positions = true;

		let anchor = timeline.entries[0].position;
		let older = timeline
			.saved_page(
				&binding,
				Some("saved:older"),
				vec![item("before"), terminal],
				None,
				vec![],
				["turn".into()].into(),
			)
			.unwrap();

		assert_eq!(older.entries.len(), 1, "the same native completion is shown once");
		assert!(timeline.prepend(&binding, "saved:older", older));
		assert!(timeline.scheduled_followup_turns.contains("turn"));
		assert_eq!(timeline.entries[1].position, anchor, "prepending keeps existing view anchors");
		assert!(super::valid_entries(&timeline.entries));
		assert!(
			timeline
				.saved_page(&binding, Some("wrong"), vec![], None, vec![], Default::default())
				.is_none()
		);
	}

	#[gpui::test]
	fn assistant_refresh_keeps_draft_history_position_and_exact_native_origins(
		cx: &mut gpui::TestAppContext,
	) {
		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, cx| {
			s.visual_workspace_fixture(cx);

			let work = s
				.snapshot
				.as_mut()
				.unwrap()
				.work_items
				.iter_mut()
				.find(|w| w.id == "agent")
				.unwrap();

			work.codex_thread_id = Some("old".into());

			s.composer.update(cx, |input, cx| input.set_content("Keep my unsent correction", cx));
			s.activate_native_timeline("agent", "old");

			let mut original = page(vec![boundary(1, true)], None, None);

			original.thread_id = "old".into();
			original.next_cursor = Some("opaque-older".into());

			s.timeline.native.replace(
				Binding { work: "agent".into(), thread: "old".into(), account: "account".into() },
				original,
			);
			s.timeline.follow_paused.insert("agent".into());

			let mut next = s.snapshot.clone().unwrap();

			next.assistant.agent_id = Some("agent".into());
			next.assistant.previous_thread_ids = vec!["old".into()];
			next.work_items.iter_mut().find(|w| w.id == "agent").unwrap().codex_thread_id =
				Some("new".into());

			s.invalidate_native_timeline(&next);

			s.snapshot = Some(next);

			s.activate_native_timeline("agent", "new");

			assert_eq!(s.timeline.native.entries, vec![boundary(1, true)]);
			assert_eq!(s.timeline.native.source_threads.get(&1).map(String::as_str), Some("old"));

			let continued: serde_json::Value = serde_json::from_str(
				s.timeline
					.native
					.older_cursor
					.as_deref()
					.unwrap()
					.strip_prefix("assistant:")
					.unwrap(),
			)
			.unwrap();

			assert_eq!(continued, serde_json::json!(["new", "old", "opaque-older"]));
			assert!(s.timeline.follow_paused.contains("agent"));
			assert_eq!(s.composer.read(cx).content(), "Keep my unsent correction");

			let mut latest = page(vec![boundary(1, true), boundary(2, true)], None, None);

			latest.thread_id = "new".into();

			latest.source_threads.insert(1, "old".into());
			latest.source_threads.insert(2, "new".into());

			assert!(s.timeline.native.refresh(
				Binding { work: "agent".into(), thread: "new".into(), account: "account".into() },
				latest
			));
			assert_eq!(s.timeline.native.entries.len(), 2);
			assert_eq!(s.timeline.native.source_threads.get(&2).map(String::as_str), Some("new"));
		});
	}

	#[gpui::test]
	fn returning_to_an_open_conversation_keeps_verified_native_history(
		cx: &mut gpui::TestAppContext,
	) {
		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, cx| {
			s.visual_workspace_fixture(cx);

			for work in &mut s.snapshot.as_mut().unwrap().work_items {
				work.codex_thread_id = Some(format!("thread-{}", work.id));
			}

			s.activate_native_timeline("agent", "thread-agent");

			let mut first = page(vec![boundary(1, true)], Some("older"), None);

			first.thread_id = "thread-agent".into();

			assert!(s.timeline.native.replace(
				Binding {
					work: "agent".into(),
					thread: "thread-agent".into(),
					account: "account".into(),
				},
				first,
			));

			let revision = s.timeline.native.revision;
			let epoch = s.timeline.native.epoch;

			s.timeline.native.task = Some(cx.spawn(async |_, _| future::pending::<()>().await));

			s.open_page("release", cx);

			assert!(s.timeline.native.binding.is_none());
			assert!(
				s.timeline.native_cache[&("agent".into(), "thread-agent".into())].task.is_none()
			);

			s.open_page("agent", cx);

			assert_eq!(s.timeline.native.entries, vec![boundary(1, true)]);
			assert_eq!(s.timeline.native.older_cursor.as_deref(), Some("older"));
			assert_eq!(s.timeline.native.revision, revision);
			assert!(s.timeline.native.epoch > epoch);
			assert!(!s.native_history_loading(&s.conversation_work().unwrap()));

			// Rebinding and changing the runtime cannot reveal another source's cache.
			s.open_page("release", cx);

			let mut snapshot = s.snapshot.clone().unwrap();

			snapshot.work_items[0].codex_thread_id = Some("replacement".into());

			s.apply_result(Ok(AgentSnapshotResult::Available(snapshot.clone())));

			assert!(s.timeline.native_cache.is_empty());

			s.open_page("agent", cx);

			assert!(s.timeline.native.entries.is_empty());

			s.timeline
				.native_cache
				.insert(("agent".into(), "replacement".into()), Timeline::default());

			snapshot.runtime_source = Some(EntityId::new("another-runtime").unwrap());

			s.apply_result(Ok(AgentSnapshotResult::Available(snapshot)));

			assert!(s.timeline.native_cache.is_empty());
		});
	}

	fn boundary(position: u64, completed: bool) -> AgentTimelineEntry {
		AgentTimelineEntry {
			position,
			content: AgentTimelineContent::TurnBoundary {
				started_at_micros: None,
				turn_id: "turn".into(),
				completed,
				status: None,
				duration_ms: None,
				usage: None,
				timing: None,
				usage_summary: None,
				error: None,
			},
		}
	}

	fn page(
		entries: Vec<AgentTimelineEntry>,
		next: Option<&str>,
		session: Option<&str>,
	) -> AgentTimelinePage {
		AgentTimelinePage {
			terminal_turns: Default::default(),
			scheduled_followup_turns: Default::default(),
			source_threads: Default::default(),
			thread_id: "thread".into(),
			entries,
			next_cursor: next.map(str::to_owned),
			weather: Default::default(),
			thread_token_total: None,
			thread_token_breakdown: None,
			thread_metrics: None,
			safety_buffering_turn_id: None,
			observed_activities: Vec::new(),
			active_realtime_session_at_page_start: session.map(str::to_owned),
		}
	}

	#[gpui::test]
	fn response_render_plan_survives_wheel_redraw_and_tracks_reveals(
		cx: &mut gpui::TestAppContext,
	) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		visual.simulate_resize(gpui::size(gpui::px(1_400.), gpui::px(300.)));

		let mut entries = Vec::new();

		for turn in 0..10 {
			let turn_id = format!("turn-{turn}");

			append_response_entries(&mut entries, turn, &turn_id);

			let mut terminal = boundary(turn * 4 + 3, true);

			if let AgentTimelineContent::TurnBoundary { turn_id: id, status, .. } =
				&mut terminal.content
			{
				*id = turn_id;
				*status = Some("completed".into());
			}

			entries.push(terminal);
		}

		let binding = Binding { work: "agent".into(), ..binding() };

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);

			s.workspace.graph_visible = false;
			s.snapshot
				.as_mut()
				.unwrap()
				.work_items
				.iter_mut()
				.find(|work| work.id == binding.work)
				.unwrap()
				.codex_thread_id = Some(binding.thread.clone());

			assert!(s.timeline.native.replace(binding.clone(), page(entries.clone(), None, None),));

			s.timeline.native.saved_positions = true;

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		let closed = surface.update(visual, |s, _| {
			assert!(s.timeline.native.response_render_plan.borrow().is_some());

			let plan = s.response_render_plan(None);

			assert_eq!(plan.groups.len(), 10);
			assert!(!plan.groups[0].expanded);

			plan
		});
		let history_groups = surface.read_with(visual, |s, _| s.timeline.native.history_groups());

		for find_open in [false, true] {
			let plan = surface.update(visual, |s, cx| {
				s.timeline.native.find.open = find_open;
				s.timeline.native.find.current = find_open.then(|| (1, 1, "item-1".into()));

				let plan = s.response_render_plan(None);

				assert!(!plan.groups[0].expanded);
				assert_eq!(plan.find_preview(1), find_open.then_some(1));
				assert_eq!(Rc::ptr_eq(&closed, &plan), !find_open);

				let scroll = s.timeline.scroll["agent"].clone();

				scroll.set_offset(gpui::point(gpui::px(0.), gpui::px(-40.)));
				s.scroll_history(
					&gpui::ScrollEvent {
						delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(10.))),
						..Default::default()
					},
					None,
					cx,
				);

				assert_eq!(scroll.offset().y, gpui::px(-30.));

				plan
			});

			visual.update(crate::ui_frame::draw_current_frame);
			surface.update(visual, |s, _| {
				assert!(Rc::ptr_eq(&plan, &s.response_render_plan(None)));
				assert!(Rc::ptr_eq(&history_groups, &s.timeline.native.history_groups()));
			});
		}

		surface.update(visual, |s, _| {
			let plan = s.response_render_plan(None);
			let revision = s.timeline.native.revision;

			if let AgentTimelineContent::TurnBoundary { status, .. } = &mut entries[3].content {
				*status = Some("failed".into());
			}

			assert!(s.timeline.native.refresh(binding, page(entries, None, None)));
			assert_eq!(s.timeline.native.revision, revision);
			assert!(!Rc::ptr_eq(&history_groups, &s.timeline.native.history_groups()));

			let refreshed = s.response_render_plan(None);

			assert!(!Rc::ptr_eq(&plan, &refreshed));
			assert_eq!(refreshed.groups[0].final_index, 3);
		});
	}

	fn append_response_entries(entries: &mut Vec<AgentTimelineEntry>, turn: u64, turn_id: &str) {
		for (step, kind) in ["userMessage", "reasoning", "agentMessage"].into_iter().enumerate() {
			let position = turn * 4 + step as u64;

			entries.push(AgentTimelineEntry {
				position,
				content: AgentTimelineContent::Item {
					turn_id: turn_id.to_owned(),
					item_id: format!("item-{position}"),
					kind: kind.into(),
					phase: (kind == "agentMessage").then(|| "final_answer".into()),
					text: format!("Timeline item {position}"),
					truncated: false,
					activity: None,
					attachments: vec![],
					collaboration: None,
				},
			});
		}
	}

	#[test]
	fn safety_buffering_refresh_clears_without_changing_transcript_layout() {
		let mut state = Timeline::default();
		let mut current = page(vec![boundary(1, false)], Some("older"), None);

		current.safety_buffering_turn_id = Some("turn".into());

		assert!(state.replace(binding(), current.clone()));

		let revision = state.revision;

		assert_eq!(state.safety_buffering_turn_id.as_deref(), Some("turn"));

		current.safety_buffering_turn_id = None;

		assert!(state.refresh(binding(), current.clone()));
		assert!(state.safety_buffering_turn_id.is_none());
		assert_eq!(state.revision, revision);

		current.safety_buffering_turn_id = Some("turn".into());

		assert!(state.refresh(binding(), current));

		state.failed(None, std::time::Instant::now());

		assert!(state.safety_buffering_turn_id.is_none());
	}

	#[test]
	fn unchanged_refresh_keeps_layout_revision_but_same_length_edits_invalidate_it() {
		let mut state = Timeline::default();

		assert!(state.replace(binding(), page(vec![boundary(1, false)], None, None)));

		let revision = state.revision;

		assert!(state.replace(binding(), page(vec![boundary(1, false)], None, None)));
		assert_eq!(state.revision, revision);
		assert!(state.replace(binding(), page(vec![boundary(1, true)], None, None)));
		assert_ne!(state.revision, revision);
	}

	#[test]
	fn identical_pages_stay_quiet_but_completion_buffering_and_recovery_repaint() {
		let mut state = Timeline::default();
		let mut current = page(vec![boundary(1, false)], None, None);

		assert!(state.replace(binding(), current.clone()));
		assert!(state.matches_page(&binding(), &current));

		current.entries = vec![boundary(1, true)];

		assert!(!state.matches_page(&binding(), &current));
		assert!(state.refresh(binding(), current.clone()));
		assert!(state.matches_page(&binding(), &current));

		current.safety_buffering_turn_id = Some("turn".into());

		assert!(!state.matches_page(&binding(), &current));
		assert!(state.refresh(binding(), current.clone()));

		state.notice = Some("Retrying native history");

		assert!(!state.matches_page(&binding(), &current));

		state.recovered();
		state.viewport.request_latest();

		assert!(!state.matches_page(&binding(), &current));
	}

	#[test]
	fn failed_reads_retry_without_retaining_unverified_rows_or_hammering_legacy_threads() {
		let now = std::time::Instant::now();
		let mut state =
			Timeline { requested: Some(("work".into(), "thread".into())), ..Default::default() };

		assert!(state.replace(binding(), page(vec![boundary(1, false)], None, None)));

		state.failed(None, now);

		assert!(state.entries.is_empty() && state.binding.is_none());
		assert_eq!(state.requested, Some(("work".into(), "thread".into())));
		assert!(!state.can_retry(now + std::time::Duration::from_secs(4)));
		assert!(state.can_retry(now + std::time::Duration::from_secs(5)));

		state.failed(None, now);

		assert!(!state.can_retry(now + std::time::Duration::from_secs(9)));
		assert!(state.can_retry(now + std::time::Duration::from_secs(10)));

		state.failed(Some(AgentTimelineResult::Unsupported), now);

		assert!(!state.can_retry(now + std::time::Duration::from_secs(60)));
		assert!(!state.can_retry(now + std::time::Duration::from_secs(299)));
		assert!(state.can_retry(now + std::time::Duration::from_secs(300)));

		state.recovered();

		assert!(state.can_retry(now));
		assert!(state.notice.is_none());

		state.reset();

		assert!(state.requested.is_none());
		assert_eq!(state.epoch, 1);
	}

	#[test]
	fn cold_native_history_retries_on_new_turn_without_polling_unsupported_history() {
		let now = std::time::Instant::now();
		let mut state = Timeline::default();

		state.failed(Some(AgentTimelineResult::Unsupported), now);
		state.retry_after_turn_change(None);

		assert!(!state.can_retry(now + std::time::Duration::from_secs(299)));

		state.retry_after_turn_change(Some("first-turn"));

		assert!(state.can_retry(now));

		// A legacy thread can still refuse the retry. Do not keep polling it for
		// the same acknowledged turn, including after terminal status changes.
		state.requested_turn = Some("first-turn".into());

		state.failed(Some(AgentTimelineResult::Unsupported), now);
		state.retry_after_turn_change(Some("first-turn"));

		assert!(!state.can_retry(now + std::time::Duration::from_secs(299)));

		// New execution while the earlier read was pending must also rearm it.
		state.retry_after_turn_change(Some("second-turn"));

		assert!(state.can_retry(now));
		assert!(state.replace(binding(), page(vec![boundary(1, true)], None, None)));
		assert_eq!(state.entries.len(), 1);
	}

	#[test]
	fn older_pages_keep_native_boundary_order_without_fake_local_ids() {
		let mut state = Timeline::default();

		assert!(
			state.replace(binding(), page(vec![boundary(5, true)], Some("older"), Some("voice")))
		);
		assert!(state.prepend(&binding(), "older", page(vec![boundary(5, false)], None, None)));
		assert_eq!(state.entries.len(), 2);
		assert_eq!(state.opening_session, None);
		assert_eq!(state.older_cursor, None);
		assert!(!state.prepend(&binding(), "older", page(vec![boundary(5, false)], None, None)));
	}

	#[test]
	fn stale_account_thread_cursor_and_overlapping_pages_do_not_mutate_history() {
		let mut state = Timeline::default();

		assert!(
			state.replace(binding(), page(vec![boundary(10, true)], Some("older"), Some("voice")))
		);

		for field in ["thread", "work"] {
			let mut stale = binding();

			match field {
				"thread" => stale.thread = "other".into(),
				_ => stale.work = "other".into(),
			}

			assert!(!state.prepend(&stale, "older", page(vec![boundary(9, false)], None, None)));
		}

		assert!(!state.prepend(&binding(), "older", page(vec![boundary(10, true)], None, None)));
		assert!(!state.prepend(
			&binding(),
			"older",
			page(vec![boundary(9, false)], Some("older"), None)
		));
		assert_eq!(state.entries, vec![boundary(10, true)]);
		assert_eq!(state.opening_session.as_deref(), Some("voice"));

		let mut other_account = binding();

		other_account.account = "other".into();

		assert!(!state.prepend(
			&other_account,
			"older",
			page(vec![boundary(9, false)], None, None)
		));
		assert!(state.entries.is_empty() && state.binding.is_none());
	}

	#[test]
	fn refresh_preserves_loaded_prefix_only_when_native_pages_overlap() {
		let mut state = Timeline::default();

		assert!(state.replace(
			binding(),
			page(vec![boundary(5, false), boundary(6, true)], Some("old"), Some("session"))
		));
		assert!(state.refresh(
			binding(),
			page(vec![boundary(6, true), boundary(7, false)], Some("new"), None)
		));
		assert_eq!(state.entries.len(), 3);
		assert_eq!(state.older_cursor.as_deref(), Some("old"));
		assert_eq!(state.opening_session.as_deref(), Some("session"));
		assert!(state.refresh(binding(), page(vec![boundary(20, true)], Some("gap"), None)));
		assert_eq!(state.entries, vec![boundary(20, true)]);
		assert_eq!(state.older_cursor.as_deref(), Some("gap"));

		let mut other = binding();

		other.account = "other".into();

		assert!(
			state.refresh(other, page(vec![boundary(20, true), boundary(21, false)], None, None))
		);
		assert_eq!(state.binding.as_ref().unwrap().account, "other");
		assert_eq!(state.entries.len(), 2);
	}

	#[test]
	fn cache_limit_moves_to_an_earlier_window_without_losing_continuation() {
		let mut state = Timeline::default();

		assert!(state.replace(
			binding(),
			page((1..=1_000).map(|n| boundary(n, false)).collect(), Some("old"), None)
		));
		assert!(state.prepend(&binding(), "old", page(vec![boundary(0, false)], None, None)));
		assert_eq!(state.entries.len(), 1_000);
		assert_eq!(state.entries.first(), Some(&boundary(0, false)));
		assert_eq!(state.entries.last(), Some(&boundary(999, false)));
		assert_eq!(state.older_cursor, None);
		assert!(state.browsing_window);
		assert!(!state.can_retry(std::time::Instant::now()));
		assert!(state.can_prefetch_older(std::time::Instant::now()));

		state.reset();

		assert!(state.can_retry(std::time::Instant::now()));
	}

	#[test]
	fn older_messages_keep_the_longest_prefix_within_the_encoded_byte_limit() {
		let message = |position| AgentTimelineEntry {
			position,
			content: AgentTimelineContent::Item {
				turn_id: format!("turn-{position}"),
				item_id: format!("message-{position}"),
				kind: "agentMessage".into(),
				phase: None,
				text: "\\".repeat(16_384),
				truncated: false,
				activity: None,
				collaboration: None,
				attachments: vec![],
			},
		};
		let mut state = Timeline::default();

		assert!(state.replace(binding(), page((8..70).map(message).collect(), Some("old"), None)));
		assert!(state.prepend(
			&binding(),
			"old",
			page((0..8).map(message).collect(), Some("earlier"), None)
		));
		// Each escaped message occupies just over 32 KiB on the wire. Only 63 fit.
		assert_eq!(
			state.entries.iter().map(|entry| entry.position).collect::<Vec<_>>(),
			(0..63).collect::<Vec<_>>()
		);
		assert!(state.browsing_window);
		assert_eq!(state.older_cursor.as_deref(), Some("earlier"));
	}

	#[test]
	fn revoked_page_clears_identity_cursor_and_records_without_reusing_request_epoch() {
		let mut state = Timeline { epoch: 5, ..Default::default() };

		assert!(
			state.replace(binding(), page(vec![boundary(1, false)], Some("old"), Some("voice")))
		);

		state.clear_page();

		assert!(
			state.binding.is_none()
				&& state.entries.is_empty()
				&& state.older_cursor.is_none()
				&& state.opening_session.is_none()
		);
		assert_eq!(state.epoch, 5);
	}

	async fn serve_older_cursor(listener: tokio::net::UnixListener) -> Vec<String> {
		let mut cursors = Vec::new();

		while cursors.len() < 2 {
			let mut socket = wire_test_support::accept(&listener).await;
			let Message::Text(text) = socket.next().await.unwrap().unwrap() else {
				panic!("text query")
			};
			let ClientMessage::Query(query) = serde_json::from_str::<ClientMessage>(&text).unwrap()
			else {
				panic!("query")
			};
			let QueryPayload::GetAgentTimeline { work_id, thread_id, cursor } = query.payload
			else {
				socket.close(None).await.unwrap();

				continue;
			};

			assert_eq!(thread_id.as_str(), "thread");

			cursors.push(cursor.unwrap().as_str().to_owned());

			let result = if cursors.len() == 1 {
				AgentTimelineResult::Unavailable
			} else {
				AgentTimelineResult::Available {
					work_id,
					account_id: EntityId::new("account").unwrap(),
					page: page(vec![boundary(9, false)], None, None),
				}
			};
			let message = ServerMessage::QueryResult(QueryResultEnvelope {
				version: CURRENT_VERSION,
				server_id: ServerId::new(wire_test_support::SERVER).unwrap(),
				query_id: query.query_id,
				payload: QueryResultPayload::AgentTimeline(result),
			});

			socket
				.send(Message::Text(serde_json::to_string(&message).unwrap().into()))
				.await
				.unwrap();
		}

		cursors
	}
}
#[cfg(test)]
#[path = "agent_conversation_review.rs"]
mod conversation_review;
