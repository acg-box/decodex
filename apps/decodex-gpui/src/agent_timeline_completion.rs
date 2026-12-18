//! Retain the displayed process until its completion transition has finished.
use std::{
	cell::{Cell, RefCell, RefMut},
	collections::{BTreeMap, BTreeSet},
	rc::Rc,
	time::{Duration, Instant},
};

use gpui::{
	AnyElement, App, IntoElement, Pixels, RenderOnce, Size, Window,
	prelude::{FluentBuilder as _, InteractiveElement as _, ParentElement as _, Styled as _},
};

use crate::{
	frame_trace,
	shell::agent_surface::{
		native_timeline::{
			AgentTimelineContent, AgentTimelineEntry, ItemKey,
			groups::{Group, HEADER_HEIGHT},
			motion::ToolBatch,
		},
		response_metrics::FooterPresentation,
	},
	ui_motion,
	ui_theme::PROCESS_STEP_GAP,
};

const DURATION: Duration = Duration::from_millis(280);

#[derive(Default)]
pub(super) struct Completions(RefCell<Presented>);
impl Completions {
	pub(super) fn settled(&self) -> bool {
		let state = self.0.borrow();

		state.live.is_empty() && state.closing.is_empty()
	}

	pub(super) fn prepare(
		&self,
		entries: &[AgentTimelineEntry],
		groups: &[Group],
		batches: &BTreeMap<usize, ToolBatch>,
		active_turn: Option<&str>,
		row_height: impl Fn(&AgentTimelineEntry) -> Option<f32>,
	) {
		let mut state = self.0.borrow_mut();

		state.closing.retain(|turn, motion| {
			groups
				.iter()
				.any(|group| &group.turn == turn && (!motion.finished.get() || group.expanded))
		});

		let ended_turns: BTreeSet<_> = entries
			.iter()
			.filter_map(|entry| match &entry.content {
				AgentTimelineContent::TurnBoundary { turn_id, completed: true, .. } =>
					Some(turn_id.as_str()),
				_ => None,
			})
			.chain(groups.iter().flat_map(|group| group.turns.iter().map(String::as_str)))
			.collect();
		let reduced = ui_motion::reduced();

		for group in groups {
			if group.expanded || reduced {
				continue;
			}

			let anchor = &entries[group.first_index];
			let replaces_batch =
				ItemKey::for_entry(anchor).and_then(|key| state.rows.get(&key).copied().flatten());
			let header_present = state.headers.contains(&group.turn) || replaces_batch.is_some();
			let outgoing = group
				.indices
				.iter()
				.filter_map(|i| {
					let entry = &entries[*i];

					if *i == group.first_index
						&& replaces_batch.is_some_and(|batch| !batch.expanded)
					{
						// The completed process takes over the visible batch caption in place.
						return None;
					}

					let key = ItemKey::for_entry(entry)?;
					let batch = state
						.rows
						.get(&key)
						.copied()
						.or_else(|| state.live.contains(&key).then_some(None))?;

					Some((entry.position, batch))
				})
				.collect::<BTreeMap<_, _>>();

			if !outgoing.is_empty() {
				let ready = if let AgentTimelineContent::Item { turn_id, item_id, kind, .. } =
					&entries[group.final_index].content
					&& kind == "agentMessage"
				{
					let key = ItemKey::new(turn_id, item_id);

					state.outputs.entry(key).or_default().ready.clone()
				} else {
					Rc::new(Cell::new(true))
				};
				let height = group
					.indices
					.iter()
					.map(|i| &entries[*i])
					.filter(|entry| outgoing.contains_key(&entry.position))
					.enumerate()
					.try_fold(0., |height, (i, entry)| {
						let extent = row_height(entry)?;
						let keeps_header =
							entry.position == anchor.position && replaces_batch.is_some();
						let extra = if keeps_header {
							-HEADER_HEIGHT
						} else if i > 0 || header_present {
							PROCESS_STEP_GAP
						} else {
							0.
						};

						Some(height + (extent + extra).max(0.))
					});

				state.closing.insert(
					group.turn.clone(),
					Rc::new(Completion::new(outgoing, header_present, ready, height)),
				);
			}
		}

		// History can omit a terminal boundary. Stage only rows known to be live,
		// and retain their identity if the execution state updates before the page.
		update_timeline_rows(entries, groups, batches, active_turn, state, ended_turns);
	}

	pub(super) fn present_live(&self, turn: &str, item: &str) {
		self.0.borrow_mut().live.insert(ItemKey::new(turn, item));
	}

	pub(super) fn replace_history(&mut self, same_source: bool) {
		// A refreshed page can replace its window without replacing the conversation.
		// Preserve what was displayed, including rows already promoted from the stream.
		if !same_source {
			*self = Self::default();
		}
	}

	pub(super) fn get(&self, group: &Group) -> Option<Rc<Completion>> {
		self.0.borrow().closing.get(&group.turn).cloned()
	}

	pub(super) fn take_opening_extent(&self, group: &Group) -> Option<Size<Pixels>> {
		self.0.borrow_mut().closing.remove(&group.turn)?.opening_extent.get()
	}

	pub(super) fn output(&self, turn: &str, item: &str) -> Rc<Cell<bool>> {
		self.footer(turn, item).ready
	}

	pub(super) fn footer(&self, turn: &str, item: &str) -> FooterPresentation {
		self.0.borrow_mut().outputs.entry(ItemKey::new(turn, item)).or_default().clone()
	}
}

pub(super) struct Completion {
	/// Displayed source rows. A batch replaces its member rows with one disclosure.
	pub outgoing: BTreeMap<u64, Option<ToolBatch>>,
	pub header_present: bool,
	ready: Rc<Cell<bool>>,
	started: Cell<Option<Instant>>,
	height: Cell<Option<f32>>,
	height_limit: Option<f32>,
	finished: Cell<bool>,
	opening_extent: Cell<Option<Size<Pixels>>>,
}
impl Completion {
	fn new(
		outgoing: BTreeMap<u64, Option<ToolBatch>>,
		header_present: bool,
		ready: Rc<Cell<bool>>,
		height_limit: Option<f32>,
	) -> Self {
		Self {
			outgoing,
			header_present,
			ready,
			started: Cell::new(None),
			height: Cell::new(None),
			height_limit,
			finished: Cell::new(false),
			opening_extent: Cell::new(None),
		}
	}

	pub(super) fn batch(&self, position: u64) -> Option<ToolBatch> {
		self.outgoing.get(&position).copied().flatten()
	}

	fn progress(&self, now: Instant, reduced: bool) -> f32 {
		if self.height.get().is_some() && self.ready.get() && self.started.get().is_none() {
			self.started.set(Some(now));
		}

		let t = if reduced || self.finished.get() {
			1.
		} else {
			self.started.get().map_or(0., |at| {
				(now.saturating_duration_since(at).as_secs_f32() / DURATION.as_secs_f32()).min(1.)
			})
		};

		self.finished.set(t == 1.);

		t * t * (3. - 2. * t)
	}
}

#[derive(IntoElement)]
pub(super) struct Closing {
	pub motion: Rc<Completion>,
	pub position: u64,
	pub header: AnyElement,
	pub body: AnyElement,
}
impl RenderOnce for Closing {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let progress = self.motion.progress(cx.background_executor().now(), ui_motion::reduced());
		let height = self.motion.height.get().or(self.motion.height_limit);

		frame_trace::row_arrival(self.position, "fold", progress, height.unwrap_or(0.));
		// Retire the outgoing tree on the next frame, before a new pointer gesture.
		ui_motion::request_frame(window, cx);

		let header_progress = if self.motion.header_present { 1. } else { progress };
		let closing = Rc::clone(&self.motion);

		gpui::div()
			.w_full()
			.min_w_0()
			.flex()
			.flex_col()
			.on_children_prepainted(move |bounds, _, _| {
				if let (Some(first), Some(last)) = (bounds.first(), bounds.last()) {
					let height = last.bottom() - first.top() - gpui::px(HEADER_HEIGHT);

					closing
						.opening_extent
						.set(Some(gpui::size(first.size.width, height.max(gpui::px(0.)))));
				}
			})
			.child(
				gpui::div()
					.w_full()
					.h(gpui::px(HEADER_HEIGHT * header_progress))
					.flex_none()
					.overflow_hidden()
					.opacity(header_progress)
					.child(self.header),
			)
			.when(progress < 1., |block| {
				block.child(
					gpui::div()
						.w_full()
						.min_w_0()
						.flex_none()
						.overflow_hidden()
						.debug_selector(|| "turn-process-finishing".into())
						.when_some(height, |body, h| body.h(gpui::px(h * (1. - progress))))
						.opacity(1. - progress)
						.child(
							gpui::div()
								.w_full()
								.min_w_0()
								.flex_none()
								.on_children_prepainted(move |bounds, window, cx| {
									if let Some(bounds) = bounds.first() {
										let measured = f32::from(bounds.size.height);

										self.motion.height.set(Some(
											self.motion
												.height_limit
												.map_or(measured, |limit| limit.min(measured)),
										));

										if self.motion.started.get().is_none() {
											ui_motion::request_frame(window, cx);
										}
									}
								})
								.child(self.body),
						),
				)
			})
	}
}

#[derive(Default)]
struct Presented {
	rows: BTreeMap<ItemKey, Option<ToolBatch>>,
	live: BTreeSet<ItemKey>,
	headers: BTreeSet<String>,
	closing: BTreeMap<String, Rc<Completion>>,
	outputs: BTreeMap<ItemKey, FooterPresentation>,
}

fn update_timeline_rows(
	entries: &[AgentTimelineEntry],
	groups: &[Group],
	batches: &BTreeMap<usize, ToolBatch>,
	active_turn: Option<&str>,
	mut state: RefMut<'_, Presented>,
	ended_turns: BTreeSet<&str>,
) {
	state.rows = entries
		.iter()
		.enumerate()
		.filter_map(|(i, entry)| {
			let AgentTimelineContent::Item { turn_id, .. } = &entry.content else {
				return None;
			};

			if ended_turns.contains(turn_id.as_str()) {
				return None;
			}

			let key = ItemKey::for_entry(entry)?;

			if active_turn != Some(turn_id.as_str())
				&& !state.rows.contains_key(&key)
				&& !state.live.contains(&key)
			{
				return None;
			}

			let inside_batch = batches
				.range(..i)
				.next_back()
				.is_some_and(|(start, batch)| i < start + batch.count);

			(!inside_batch).then(|| (key, batches.get(&i).copied()))
		})
		.collect();
	state.headers = groups.iter().map(|g| g.turn.clone()).collect();

	for entry in entries {
		if let Some(key) = ItemKey::for_entry(entry) {
			state.live.remove(&key);
		}
	}

	state.live.retain(|ItemKey(turn, _)| !ended_turns.contains(turn.as_str()));
}

#[cfg(test)]
mod tests {
	use crate::shell::agent_surface::native_timeline::{
		AgentTimelineContent, AgentTimelineEntry,
		completion::{BTreeSet, Cell, Completion, Completions, DURATION, Duration, Instant, Rc},
		groups,
	};

	#[test]
	fn older_history_does_not_restart_a_failed_turns_completion() {
		let item = |position: u64, turn: &str, kind: &str| AgentTimelineEntry {
			position,
			content: AgentTimelineContent::Item {
				turn_id: turn.into(),
				item_id: position.to_string(),
				kind: kind.into(),
				phase: None,
				text: "Activity".into(),
				truncated: false,
				attachments: Vec::new(),
				activity: None,
				collaboration: None,
			},
		};
		let end = |position, turn: &str, status: &str| AgentTimelineEntry {
			position,
			content: AgentTimelineContent::TurnBoundary {
				started_at_micros: None,
				turn_id: turn.into(),
				completed: true,
				status: Some(status.into()),
				duration_ms: None,
				timing: None,
				usage_summary: None,
				usage: None,
				error: None,
			},
		};
		let recent = [
			item(3, "failed", "userMessage"),
			item(4, "failed", "reasoning"),
			end(5, "failed", "failed"),
			item(6, "live", "reasoning"),
		];
		let state = Completions::default();
		let before = groups::groups(&recent, &BTreeSet::new());

		assert_eq!(before[0].input_index, Some(0));

		state.prepare(&recent, &before, &Default::default(), Some("live"), |_| None);

		let mut joined = vec![item(1, "failed", "userMessage"), item(2, "failed", "reasoning")];

		joined.extend(recent);
		joined.push(end(7, "live", "completed"));

		let after = groups::groups(&joined, &BTreeSet::new());

		assert!(after[0].indices.iter().any(|&i| joined[i].position == 3));

		state.prepare(&joined, &after, &Default::default(), None, |_| None);

		assert!(state.get(&after[0]).is_none(), "regrouped failed history must stay folded");

		let live = state.get(&after[1]).expect("a live turn still closes when it completes");

		assert!(live.outgoing.keys().copied().eq([6]));
	}

	#[test]
	fn terminal_process_closes_without_waiting_for_a_missing_final_answer() {
		for status in ["failed", "interrupted"] {
			let entries = vec![
				AgentTimelineEntry {
					position: 1,
					content: AgentTimelineContent::Item {
						turn_id: "turn".into(),
						item_id: "reasoning".into(),
						kind: "reasoning".into(),
						phase: None,
						text: "Checking the result".into(),
						truncated: false,
						attachments: Vec::new(),
						activity: None,
						collaboration: None,
					},
				},
				AgentTimelineEntry {
					position: 2,
					content: AgentTimelineContent::TurnBoundary {
						started_at_micros: None,
						turn_id: "turn".into(),
						completed: true,
						status: Some(status.into()),
						duration_ms: None,
						timing: None,
						usage_summary: None,
						usage: None,
						error: None,
					},
				},
			];
			let groups = groups::groups(&entries, &BTreeSet::new());
			let state = Completions::default();

			state.present_live("turn", "reasoning");
			state.prepare(&entries, &groups, &Default::default(), None, |_| None);

			let motion = state.get(&groups[0]).expect("displayed process closes");

			motion.height.set(Some(120.));

			let now = Instant::now();

			assert_eq!(motion.progress(now, false), 0.);
			assert_eq!(motion.progress(now + DURATION, false), 1., "{status}");
		}
	}

	#[test]
	fn completion_waits_for_the_displayed_answer_and_finishes_without_a_replay() {
		let now = Instant::now();
		let ready = Rc::new(Cell::new(false));
		let motion = Completion::new([(1, None), (2, None)].into(), false, ready.clone(), None);

		motion.height.set(Some(120.));

		assert_eq!(motion.progress(now, false), 0.);
		assert_eq!(motion.progress(now + Duration::from_secs(1), false), 0.);

		ready.set(true);

		assert_eq!(motion.progress(now + Duration::from_secs(1), false), 0.);

		let middle = motion.progress(now + Duration::from_secs(1) + DURATION / 2, false);

		assert!((middle - 0.5).abs() < f32::EPSILON);
		assert_eq!(motion.progress(now + Duration::from_secs(1) + DURATION, false), 1.);
		assert_eq!(motion.progress(now + Duration::from_secs(2), false), 1.);
	}

	#[test]
	fn background_completion_settles_immediately_and_does_not_restart() {
		let motion = Completion::new([(1, None)].into(), false, Rc::new(Cell::new(false)), None);

		assert_eq!(motion.progress(Instant::now(), true), 1.);
		assert_eq!(motion.progress(Instant::now(), false), 1.);
	}
}
