//! Preserve a visible native row after pagination, independently of user-message rail marks.
use std::{
	cell::{Cell, RefCell},
	collections::{BTreeMap, BTreeSet},
	mem,
	panic::Location,
	rc::{Rc, Weak},
	time::Duration,
};

use gpui::{
	AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId,
	InteractiveElement, IntoElement, LayoutId, ParentElement, Pixels, ScrollHandle, Styled, Window,
};

use crate::{
	frame_trace,
	shell::agent_surface::{
		activity::{HistoryKey, JUMP_LATEST_DISTANCE},
		native_timeline::{
			self, AgentSurface, AgentTimelineEntry, AgentTimelinePage, AgentWorkItemDto, Binding,
			Context,
			find::Key,
			groups::{Group, RenderPlan},
			motion::ToolBatch,
		},
	},
	ui_layout, ui_motion,
	ui_theme::{MESSAGE_GAP, PROCESS_STEP_GAP},
};

pub(super) const ROW_GAP: f32 = MESSAGE_GAP;

#[derive(Clone, Copy)]
pub(super) enum HistoryRows {
	Transcript,
	Process,
}
impl HistoryRows {
	fn gap(self) -> f32 {
		match self {
			Self::Transcript => ROW_GAP,
			Self::Process => PROCESS_STEP_GAP,
		}
	}
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum RowKey {
	Native(u64, u8, String),
	Item(String, String),
}

#[derive(Clone, Copy)]
enum PrependWheel {
	AwaitingLayout { direct: Pixels, smooth: Pixels },
	LaidOut { smooth: Pixels },
}

enum LayoutRole {
	Viewport { bottom_gap: Option<f32>, saved_row_top: Option<f32> },
	SavedRow,
	Content,
	Row(RowKey),
}

impl AgentSurface {
	#[cfg(test)]
	pub(in super::super) fn track_saved_row(&self, key: HistoryKey) -> Rc<RefCell<Vec<Pixels>>> {
		let samples = Rc::new(RefCell::new(Vec::new()));

		self.timeline.native.viewport.0.borrow_mut().saved_row_probe = Some((key, samples.clone()));

		samples
	}

	#[cfg(test)]
	pub(in super::super) fn saved_row_probe(
		&self,
		key: &HistoryKey,
	) -> Option<Rc<RefCell<Vec<Pixels>>>> {
		self.timeline
			.native
			.viewport
			.0
			.borrow()
			.saved_row_probe
			.as_ref()
			.filter(|(active, _)| active == key)
			.map(|(_, samples)| samples.clone())
	}

	pub(in super::super) fn anchored_native_viewport(
		&mut self,
		child: AnyElement,
		scroll: ScrollHandle,
	) -> AnyElement {
		let navigation_gap = self.history_navigation_bottom_gap();
		let saved = self.timeline.older_scroll_anchor.take().filter(|anchor| {
			self.selected.as_ref() == Some(&anchor.work) && self.timeline.navigation.is_none()
		});
		// Preserve the saved row before painting. If it was removed, restore the
		// distance from the bottom against the new content height instead.
		let saved_row_top = saved.as_ref().and_then(|anchor| {
			anchor
				.message
				.as_ref()
				.map(|(_, position)| position + anchor.offset)
				.filter(|top| top.is_finite())
		});
		let bottom_gap =
			navigation_gap.or_else(|| saved.map(|anchor| anchor.maximum + anchor.offset));

		PaginationLayout {
			child,
			geometry: self.timeline.native.viewport.0.clone(),
			scroll,
			role: LayoutRole::Viewport { bottom_gap, saved_row_top },
		}
		.into_any_element()
	}

	pub(in super::super) fn saved_pagination_row(&self, child: AnyElement) -> AnyElement {
		PaginationLayout {
			child,
			geometry: self.timeline.native.viewport.0.clone(),
			scroll: self.timeline.scroll_for(self.selected.as_deref()),
			role: LayoutRole::SavedRow,
		}
		.into_any_element()
	}

	pub(in super::super) fn anchored_native_content(&self, child: AnyElement) -> AnyElement {
		PaginationLayout {
			child,
			geometry: self.timeline.native.viewport.0.clone(),
			scroll: self.timeline.scroll_for(self.selected.as_deref()),
			role: LayoutRole::Content,
		}
		.into_any_element()
	}

	pub(super) fn native_pagination_settling(&self) -> bool {
		self.timeline.native.viewport.0.borrow().is_settling()
	}

	pub(in super::super) fn opening_steps_from_latest(&self) -> bool {
		self.timeline.native.viewport.0.borrow().opening_steps_from_latest()
	}

	pub(in super::super) fn prepare_history_layout(&self, window: &Window) {
		let width = self
			.selected
			.as_ref()
			.and_then(|work| self.timeline.scroll.get(work))
			.map_or(0., |scroll| f32::from(scroll.bounds().size.width));

		self.timeline.native.viewport.prepare_layout(Layout {
			window_width: f32::from(window.viewport_size().width),
			left_width: self.workspace.sidebar_width,
			right_width: self.workspace.agent_panel_width,
			transcript_width: width,
			left_visible: self.workspace.sidebar_visible,
			right_visible: self.workspace.agent_tree_visible,
			graph_expanded: self.workspace.graph_expanded,
		});
	}

	pub(in super::super) fn anchor_process_toggle(
		&mut self,
		work: &str,
		entry: &AgentTimelineEntry,
	) {
		self.anchor_disclosure_toggle(work, entry, None);
	}

	pub(super) fn anchor_steps_toggle(
		&mut self,
		work: &str,
		entry: &AgentTimelineEntry,
		opening: bool,
	) {
		self.anchor_disclosure_toggle(work, entry, Some(opening));
	}

	fn anchor_disclosure_toggle(
		&mut self,
		work: &str,
		entry: &AgentTimelineEntry,
		steps_opening: Option<bool>,
	) {
		ui_motion::begin_interaction();

		self.timeline.latest_follow_work = None;

		self.timeline.follow_paused.insert(work.into());

		self.timeline.navigation = None;

		let key = row_key(entry);
		let clearance = self.workspace_composer_clearance();
		let mut state = self.timeline.native.viewport.0.borrow_mut();

		state.retained_rows.clear();

		state.prepend_wheel = None;
		state.pending = None;
		state.process_motion_until = Some(std::time::Instant::now() + Duration::from_millis(240));

		let warm_top =
			state.warm_steps.as_ref().filter(|(owner, _)| owner == &key).map(|(_, top)| *top);

		if let (Some(&(top, height)), Some(scroll)) =
			(state.rows.get(&key), self.timeline.scroll.get(work))
		{
			let viewport_top = top + f32::from(scroll.offset().y);
			let composer_reveal = (clearance > 0.
				&& (scroll.max_offset().y + scroll.offset().y).abs() < gpui::px(1.))
			.then_some(ComposerReveal { clearance, starting_height: height });
			let steps = steps_opening.map(|opening| StepsReveal {
				opening,
				from_latest: scroll.max_offset().y + scroll.offset().y
					<= gpui::px(JUMP_LATEST_DISTANCE),
				header_top: top,
				cached_top: if opening { warm_top.unwrap_or(top) } else { top },
				remaining_height: Rc::default(),
			});

			if steps.is_some() {
				state.rows.retain(|row, (start, height)| row != &key && *start + *height <= top);
			} else {
				state.rows.clear();
			}

			state.revision += 1;
			state.pending = Some(Anchor {
				key,
				viewport_top,
				steps,
				composer_reveal,
				revision: state.revision,
				scheduled: false,
			});
		} else {
			state.rows.clear();
		}

		if steps_opening.is_none() || (steps_opening == Some(true) && warm_top.is_none()) {
			state.clear_process_rows();
		}

		self.timeline.wheel_scroll = None;
	}

	pub(super) fn track_steps_reveal(
		&self,
		entry: &AgentTimelineEntry,
	) -> Option<Rc<Cell<Option<Pixels>>>> {
		let state = self.timeline.native.viewport.0.borrow();
		let anchor = state.pending.as_ref().filter(|anchor| anchor.key == row_key(entry))?;

		Some(anchor.steps.as_ref()?.remaining_height.clone())
	}

	pub(super) fn prepare_process_folds(
		&self,
		groups: &[Group],
		hidden: impl Iterator<Item = usize>,
		batches: &BTreeMap<usize, ToolBatch>,
		archived_plan: Option<&Rc<RenderPlan>>,
		active_turn: Option<&str>,
	) {
		let mut state = self.timeline.native.viewport.0.borrow_mut();
		let archived_plan = archived_plan.map(Rc::downgrade);

		if state
			.prepared_archive_plan
			.as_ref()
			.zip(archived_plan.as_ref())
			.is_some_and(|(previous, current)| Weak::ptr_eq(previous, current))
		{
			return;
		}

		state.prepared_archive_plan = archived_plan;
		#[cfg(test)]
		{
			state.process_fold_preparations += 1;
		}

		self.timeline.native.completions.prepare(
			&self.timeline.native.entries,
			groups,
			batches,
			active_turn,
			|entry| state.rows.get(&row_key(entry)).map(|(_, height)| *height),
		);

		let folded = hidden
			.chain(groups.iter().map(|group| group.first_index))
			.map(|i| row_key(&self.timeline.native.entries[i]))
			.collect();

		if let Some(RowKey::Native(first, ..)) =
			state.folded.symmetric_difference(&folded).next().cloned()
		{
			// Earlier rows keep their measured size and position. Only the
			// changed header and following rows can move when a turn folds.
			state
				.rows
				.retain(|key, _| matches!(key, RowKey::Native(position, ..) if *position < first));
			state.clear_process_rows();

			state.folded = folded;
		}
	}

	pub(in super::super) fn cancel_native_scroll_anchor(&self) {
		self.timeline.native.viewport.0.borrow_mut().cancel_scroll_anchor();
	}

	/// A wheel event can arrive after a page is inserted but before layout can
	/// place the old rows. Keep that anchor and apply the gesture in the new space.
	pub(in super::super) fn prepare_native_history_wheel(
		&self,
		delta: Pixels,
		smooth: bool,
	) -> Option<Pixels> {
		let mut state = self.timeline.native.viewport.0.borrow_mut();

		state.latest_requested = false;

		if let Some(PrependWheel::AwaitingLayout { direct, smooth: pending }) =
			&mut state.prepend_wheel
		{
			if smooth {
				*pending += delta;
			} else {
				*direct += delta;
				*pending = gpui::px(0.);
			}

			return None;
		}

		let applied = match state.prepend_wheel.take() {
			Some(PrependWheel::LaidOut { smooth: pending }) if smooth => delta + pending,
			_ => delta,
		};

		state.cancel_scroll_anchor();

		Some(applied)
	}

	pub(in super::super) fn take_laid_out_wheel_delta(&self) -> Option<Pixels> {
		let mut state = self.timeline.native.viewport.0.borrow_mut();
		let Some(PrependWheel::LaidOut { smooth }) = state.prepend_wheel else { return None };

		state.prepend_wheel = None;

		Some(smooth)
	}

	pub(in super::super) fn prepend_native_history(
		&mut self,
		binding: &Binding,
		cursor: &str,
		page: AgentTimelinePage,
	) -> bool {
		if self.timeline.native.binding.as_ref() == Some(binding)
			&& self.timeline.navigation.is_none()
			&& let Some(scroll) = self.timeline.scroll.get(&binding.work)
		{
			self.timeline
				.native
				.viewport
				.capture(scroll.offset().y.into(), scroll.bounds().size.height.into());
		} else {
			self.cancel_native_scroll_anchor();
		}

		let accepted = self.timeline.native.prepend(binding, cursor, page);

		if accepted {
			// The saved viewport anchor now owns the offset in the new layout.
			self.timeline.wheel_scroll = None;

			let mut state = self.timeline.native.viewport.0.borrow_mut();

			if !state.retained_rows.is_empty() {
				state.prepend_wheel = Some(PrependWheel::AwaitingLayout {
					direct: gpui::px(0.),
					smooth: gpui::px(0.),
				});
			}
		}
		if !accepted {
			self.cancel_native_scroll_anchor();
		}

		accepted
	}

	/// One layout node for consecutive offscreen rows, retaining their exact anchors.
	pub(super) fn native_history_spacer(
		&self,
		work: &AgentWorkItemDto,
		rows: Vec<(&AgentTimelineEntry, f32, f32)>,
		region: HistoryRows,
	) -> AnyElement {
		let scroll = self.timeline.scroll[&work.id].clone();
		let geometry = self.timeline.native.viewport.0.clone();
		let mut height = 0.;
		let first_gap = rows[0].2;
		let rows: Vec<_> = rows
			.into_iter()
			.enumerate()
			.map(|(index, (entry, row_height, gap))| {
				if index > 0 {
					height += gap;
				}

				let offset = height;

				height += row_height;

				let mark = self
					.timeline
					.marks
					.get(&HistoryKey::native(
						work.codex_thread_id.as_deref().unwrap_or_default(),
						entry,
					))
					.map(|mark| mark.position.clone());

				(row_key(entry), offset, row_height, mark)
			})
			.collect();

		gpui::div()
			.w_full()
			.flex_none()
			.mt(gpui::px(first_gap - region.gap()))
			.debug_selector(move || {
				match region {
					HistoryRows::Transcript => "native-history-spacer",
					HistoryRows::Process => "native-process-spacer",
				}
				.into()
			})
			.child(gpui::div().h(gpui::px(height)))
			.on_children_prepainted(move |bounds, _, _| {
				let Some(bounds) = bounds.first() else { return };
				let top = f32::from(bounds.origin.y - scroll.bounds().origin.y - scroll.offset().y);
				let mut geometry = geometry.borrow_mut();
				let positions = match region {
					HistoryRows::Transcript => &mut geometry.rows,
					HistoryRows::Process => &mut geometry.process_rows,
				};

				for (key, offset, height, mark) in &rows {
					measure_spacer_row(positions, key, (top + offset, *height), mark.as_deref());
				}
			})
			.into_any_element()
	}

	pub(super) fn measured_process_row(
		&self,
		work: &AgentWorkItemDto,
		entry: &AgentTimelineEntry,
		row: AnyElement,
	) -> AnyElement {
		let scroll = self.timeline.scroll[&work.id].clone();
		let geometry = self.timeline.native.viewport.0.clone();
		let selection = geometry.clone();
		let visibility = geometry.clone();
		let key = row_key(entry);
		let selected_key = key.clone();
		let visible_key = key.clone();
		let position = entry.position;
		let visible = ui_layout::visible(row, move |_, _| {
			visibility.borrow().pinned.as_ref() == Some(&visible_key)
		});
		let row = self.anchored_native_history_entry(work, entry, visible.into_any_element());

		gpui::div()
			.debug_selector(move || format!("native-process-row-{position}"))
			.w_full()
			.min_w_0()
			.flex_none()
			.child(row)
			.capture_any_mouse_down(move |_, _, _| {
				selection.borrow_mut().pinned = Some(selected_key.clone());
			})
			.on_children_prepainted(move |bounds, _, _| {
				let Some(bounds) = bounds.first() else { return };
				let top = f32::from(bounds.origin.y - scroll.bounds().origin.y - scroll.offset().y);

				geometry
					.borrow_mut()
					.process_rows
					.insert(key.clone(), (top, bounds.size.height.into()));
			})
			.into_any_element()
	}

	pub(super) fn native_scroll_row(
		&self,
		work: &AgentWorkItemDto,
		entry: &AgentTimelineEntry,
		row: AnyElement,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let arrival = self.timeline.native.arrivals.active(entry).then_some(entry.position);

		self.history_scroll_row(work, row_key(entry), arrival, row, cx)
	}

	pub(in super::super) fn item_history_scroll_row(
		&self,
		work: &AgentWorkItemDto,
		turn: &str,
		item: &str,
		row: AnyElement,
		cx: &mut Context<Self>,
	) -> AnyElement {
		self.history_scroll_row(work, RowKey::Item(turn.into(), item.into()), None, row, cx)
	}

	pub(in super::super) fn focus_item_history(&mut self, turn: &str, item: &str) {
		self.clear_item_history_viewport();
		self.timeline.native.viewport.focus(RowKey::Item(turn.into(), item.into()));
	}

	pub(in super::super) fn preserve_item_history_viewport(&mut self, work: &str) {
		if let Some(scroll) = self.timeline.scroll.get(work) {
			self.timeline
				.native
				.viewport
				.capture(scroll.offset().y.into(), scroll.bounds().size.height.into());

			self.timeline.wheel_scroll = None;
		}
	}

	pub(in super::super) fn clear_item_history_viewport(&mut self) {
		self.timeline.native.viewport = Viewport::default();
		self.timeline.marks_revision = None;
	}

	fn history_scroll_row(
		&self,
		work: &AgentWorkItemDto,
		key: RowKey,
		arrival: Option<u64>,
		row: AnyElement,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let Some(scroll) = self.timeline.scroll.get(&work.id).cloned() else {
			return row;
		};
		let geometry = self.timeline.native.viewport.0.clone();
		let surface = cx.entity().downgrade();
		let owner = work.id.clone();
		let selection = geometry.clone();
		let selected_key = key.clone();
		let row = PaginationLayout {
			child: row,
			geometry: geometry.clone(),
			scroll: scroll.clone(),
			role: LayoutRole::Row(key.clone()),
		};

		gpui::div()
			.w_full()
			.min_w_0()
			.flex_none()
			.child(row)
			.capture_any_mouse_down(move |_, _, _| {
				// Keep the interacted row alive so scrolling cannot discard text selection.
				selection.borrow_mut().pinned = Some(selected_key.clone());
			})
			.on_children_prepainted(move |bounds, _, cx| {
				let Some(bounds) = bounds.first() else {
					return;
				};

				if let Some(position) = arrival {
					frame_trace::row_layout(
						position,
						bounds.size.height.into(),
						scroll.offset().y.into(),
					);
				}

				#[cfg(test)]
				geometry
					.borrow_mut()
					.painted_rows
					.entry(key.clone())
					.or_default()
					.push(f32::from(bounds.origin.y - scroll.bounds().origin.y));

				let top = f32::from(bounds.origin.y - scroll.bounds().origin.y - scroll.offset().y);
				let Some(revision) =
					geometry.borrow_mut().measure(key.clone(), top, bounds.size.height.into())
				else {
					return;
				};
				let (geometry, surface, scroll, owner) =
					(geometry.clone(), surface.clone(), scroll.clone(), owner.clone());

				cx.defer(move |cx| {
					let _ = surface.update(cx, |s, cx| {
						if !Rc::ptr_eq(&geometry, &s.timeline.native.viewport.0)
							|| s.selected.as_ref() != Some(&owner)
						{
							return;
						}

						let (offset, opened_steps) = {
							let mut geometry = geometry.borrow_mut();
							let opening = geometry.opening_steps_from_latest();
							let offset = geometry.finish(revision, scroll.max_offset().y.into());

							(offset, opening && !geometry.opening_steps_from_latest())
						};

						if let Some(offset) = offset
							&& (f32::from(scroll.offset().y) - offset).abs() > 0.1
						{
							scroll.set_offset(gpui::point(scroll.offset().x, gpui::px(offset)));
							cx.notify();
						} else if opened_steps {
							cx.notify();
						}
					});
				});
			})
			.into_any_element()
	}
}

#[derive(Default)]
pub(super) struct Viewport(Rc<RefCell<Geometry>>);
impl Viewport {
	pub(super) fn find(&self, key: (u64, u8, String)) {
		self.focus(RowKey::Native(key.0, key.1, key.2));
	}

	pub(super) fn clear_find(&self, key: &Key, scroll: Option<&ScrollHandle>) {
		let key = RowKey::Native(key.0, key.1, key.2.clone());
		let mut state = self.0.borrow_mut();

		if state.process_motion_until.is_none()
			&& state.pending.as_ref().is_some_and(|anchor| anchor.key == key)
		{
			state.pending = None;
		}
		if state.pinned.as_ref() == Some(&key) {
			state.pinned = None;
		}

		if let Some(scroll) = scroll
			&& !state.is_settling()
			&& state.process_motion_until.is_none()
			&& !state.latest_requested
			&& let Some(&(top, _)) = state.rows.get(&key)
		{
			let offset = f32::from(scroll.offset().y);
			let height = f32::from(scroll.bounds().size.height);

			if top + offset < height {
				state.capture_visible(offset, height, |row, y| {
					(row != &key).then_some((y < top + offset, (y - top - offset).abs()))
				});
			}
		}
	}

	pub(super) fn preserve_find_context(&self, key: &Key, scroll: &ScrollHandle) {
		let key = RowKey::Native(key.0, key.1, key.2.clone());
		let mut state = self.0.borrow_mut();

		if state.is_settling() || state.process_motion_until.is_some() {
			return;
		}

		let offset = f32::from(scroll.offset().y);
		let height = f32::from(scroll.bounds().size.height);

		state.capture_visible(offset, height, |row, top| Some((row != &key, top)));
	}

	fn focus(&self, key: RowKey) {
		let mut state = self.0.borrow_mut();

		state.revision = state.revision.wrapping_add(1);
		state.process_motion_until = None;
		state.latest_requested = false;

		state.retained_rows.clear();

		state.prepend_wheel = None;
		state.pinned = Some(key.clone());
		state.pending = Some(Anchor {
			key,
			viewport_top: 56.,
			steps: None,
			composer_reveal: None,
			revision: state.revision,
			scheduled: false,
		});
	}

	fn prepare_layout(&self, layout: Layout) {
		let mut state = self.0.borrow_mut();

		if state.layout != Some(layout) {
			state.rows.clear();
			state.clear_process_rows();

			state.layout = Some(layout);
		}
	}

	/// Preserve measured space outside a bounded overscan buffer.
	/// Never estimate heights or cull while a pagination anchor is pending.
	pub(super) fn offscreen_height(
		&self,
		entry: &AgentTimelineEntry,
		offset: f32,
		height: f32,
		region: HistoryRows,
	) -> Option<f32> {
		let state = self.0.borrow();
		let key = row_key(entry);

		if state.pinned.as_ref() == Some(&key) || height <= 0. {
			return None;
		}

		let rows = match region {
			HistoryRows::Transcript => &state.rows,
			HistoryRows::Process => &state.process_rows,
		};
		let (top, row_height) = *rows.get(&key)?;
		let y = top + offset;
		let overscan = (height * 0.25).clamp(80., 160.);

		if state.is_settling() {
			let steps = state.pending.as_ref()?.steps.as_ref()?;

			// The preceding rows keep their geometry. Leave a full viewport
			// above the header available in case closing clamps the scroll offset.
			return (matches!(region, HistoryRows::Transcript)
				&& state.retained_rows.is_empty()
				&& top + row_height < (-offset).min(steps.header_top - height) - overscan)
				.then_some(row_height);
		}

		(y + row_height < -overscan || y > height + overscan).then_some(row_height)
	}

	pub(super) fn offscreen_process_height(
		&self,
		group: &AgentTimelineEntry,
		entry: &AgentTimelineEntry,
		offset: f32,
		height: f32,
	) -> Option<f32> {
		let state = self.0.borrow();
		let Some(anchor) = &state.pending else {
			return self.offscreen_height(entry, offset, height, HistoryRows::Process);
		};
		let key = row_key(entry);

		if anchor.key != row_key(group)
			|| !state.retained_rows.is_empty()
			|| state.pinned.as_ref() == Some(&key)
			|| height <= 0.
		{
			return None;
		}

		let steps = anchor.steps.as_ref()?;
		let group = state.rows.get(&anchor.key);
		let group_top = group.map_or(steps.cached_top, |row| row.0);
		let (top, row_height) = *state.process_rows.get(&key)?;
		// The composer can reveal Steps toward the top. An earlier group
		// stays at its current anchor, or moves down as closing clamps scroll.
		let current_header = group.map_or(anchor.viewport_top, |row| row.0 + offset);
		let mut earliest_header = anchor.viewport_top.min(current_header);

		if anchor.composer_reveal.is_some() {
			earliest_header = earliest_header.min(0.);
		}

		let overscan = (height * 0.25).clamp(80., 160.);
		let clearance = anchor.composer_reveal.as_ref().map_or(0., |reveal| reveal.clearance);

		(top - group_top + earliest_header > height - clearance + overscan).then_some(row_height)
	}

	pub(super) fn request_latest(&self) {
		self.0.borrow_mut().latest_requested = true;
	}

	pub(super) fn take_latest_request(&self) -> bool {
		mem::take(&mut self.0.borrow_mut().latest_requested)
	}

	pub(super) fn latest_requested(&self) -> bool {
		self.0.borrow().latest_requested
	}

	pub(super) fn retain(&self, entries: &[AgentTimelineEntry]) {
		let keys = entries.iter().map(row_key).collect::<BTreeSet<_>>();
		let mut state = self.0.borrow_mut();

		state.rows.retain(|key, _| keys.contains(key));
		state.clear_process_rows();
		state.retained_rows.retain(|key, _| keys.contains(key));

		if state.pending.as_ref().is_some_and(|anchor| !keys.contains(&anchor.key)) {
			state.pending = None;
			state.process_motion_until = None;
		}
	}

	pub(super) fn clear_process_rows(&self) {
		self.0.borrow_mut().clear_process_rows();
	}

	fn capture(&self, offset: f32, height: f32) {
		let mut state = self.0.borrow_mut();

		state.revision = state.revision.wrapping_add(1);
		state.pending = None;
		state.process_motion_until = None;
		state.prepend_wheel = None;

		// A previous page can change which item owns a folded process header.
		// Keep the other visible rows eligible until the new layout is known.
		state.capture_visible(offset, height, |_, top| Some((false, top)));
	}
}

#[derive(Default)]
struct Geometry {
	#[cfg(test)]
	saved_row_probe: Option<(HistoryKey, Rc<RefCell<Vec<Pixels>>>)>,
	#[cfg(test)]
	painted_rows: BTreeMap<RowKey, Vec<f32>>,
	#[cfg(test)]
	process_fold_preparations: usize,
	pending_layout: Option<LayoutId>,
	retained_layout: Option<(RetainedRow, LayoutId)>,
	saved_row_layout: Option<LayoutId>,
	content_layout: Option<LayoutId>,
	rows: BTreeMap<RowKey, (f32, f32)>,
	// The process header and its first child can share a native item.
	process_rows: BTreeMap<RowKey, (f32, f32)>,
	warm_steps: Option<(RowKey, f32)>,
	folded: BTreeSet<RowKey>,
	prepared_archive_plan: Option<Weak<RenderPlan>>,
	layout: Option<Layout>,
	pinned: Option<RowKey>,
	pending: Option<Anchor>,
	retained_rows: BTreeMap<RowKey, RetainedRow>,
	prepend_wheel: Option<PrependWheel>,
	process_motion_until: Option<std::time::Instant>,
	revision: u64,
	latest_requested: bool,
}
impl Geometry {
	fn clear_process_rows(&mut self) {
		self.process_rows.clear();

		self.warm_steps = None;
	}

	fn cancel_scroll_anchor(&mut self) {
		self.pending = None;

		self.retained_rows.clear();

		self.prepend_wheel = None;
		self.process_motion_until = None;
		self.latest_requested = false;
	}

	fn is_settling(&self) -> bool {
		self.pending.is_some() || !self.retained_rows.is_empty()
	}

	fn opening_steps_from_latest(&self) -> bool {
		self.pending
			.as_ref()
			.and_then(|anchor| anchor.steps.as_ref())
			.is_some_and(|steps| steps.opening && steps.from_latest)
	}

	fn capture_visible(
		&mut self,
		offset: f32,
		height: f32,
		priority: impl Fn(&RowKey, f32) -> Option<(bool, f32)>,
	) {
		self.retained_rows = self
			.rows
			.iter()
			.filter_map(|(key, (top, row_height))| {
				let top = *top + offset;

				if height <= 0. || top >= height || top + *row_height <= 0. {
					return None;
				}

				Some((key.clone(), RetainedRow { top, priority: priority(key, top)? }))
			})
			.collect();
	}

	fn register_layout(&mut self, key: &RowKey, layout: LayoutId) {
		if self.pending.as_ref().is_some_and(|anchor| &anchor.key == key) {
			self.pending_layout = Some(layout);
		}

		if let Some(&row) = self.retained_rows.get(key)
			&& self.retained_layout.is_none_or(|(first, _)| row.priority < first.priority)
		{
			self.retained_layout = Some((row, layout));
		}
	}

	fn measure(&mut self, key: RowKey, top: f32, height: f32) -> Option<u64> {
		self.rows.insert(key.clone(), (top, height));

		let pending = self.pending.as_mut()?;

		if pending.key != key || pending.scheduled {
			return None;
		}
		if pending
			.steps
			.as_ref()
			.is_some_and(|steps| steps.opening || steps.remaining_height.get().is_some())
		{
			self.warm_steps = Some((key, top));
		}

		pending.scheduled = true;

		Some(pending.revision)
	}

	fn finish(&mut self, revision: u64, maximum: f32) -> Option<f32> {
		if self.pending.as_ref()?.revision != revision {
			return None;
		}

		let pending = self.pending.take()?;
		let (top, _) = self.rows.get(&pending.key)?;
		let offset = pending
			.composer_reveal
			.is_none()
			.then(|| (pending.viewport_top - *top).clamp(-maximum.max(0.0), 0.0));
		let moving = pending.reveal_height().map_or_else(
			|| self.process_motion_until.is_some_and(|until| std::time::Instant::now() < until),
			|height| height.get().is_some(),
		);

		if moving {
			self.pending = Some(Anchor { scheduled: false, ..pending });
		} else {
			self.process_motion_until = None;
		}

		offset
	}
}

#[derive(Clone, Copy, PartialEq)]
struct Layout {
	window_width: f32,
	left_width: f32,
	right_width: f32,
	transcript_width: f32,
	left_visible: bool,
	right_visible: bool,
	graph_expanded: bool,
}

struct Anchor {
	key: RowKey,
	viewport_top: f32,
	steps: Option<StepsReveal>,
	composer_reveal: Option<ComposerReveal>,
	revision: u64,
	scheduled: bool,
}
impl Anchor {
	fn reveal_height(&self) -> Option<&Cell<Option<Pixels>>> {
		self.steps.as_ref().map(|steps| steps.remaining_height.as_ref())
	}
}

struct StepsReveal {
	opening: bool,
	from_latest: bool,
	header_top: f32,
	cached_top: f32,
	remaining_height: Rc<Cell<Option<Pixels>>>,
}

struct ComposerReveal {
	clearance: f32,
	starting_height: f32,
}
impl ComposerReveal {
	fn viewport_top(&self, start: f32, height: f32, viewport_height: f32, remaining: f32) -> f32 {
		let target = start.min((viewport_height - self.clearance - height - remaining).max(0.));

		if remaining <= 0. {
			return target;
		}

		// Fit the settled row above the composer. A very tall row must not
		// consume the whole scroll distance on its first animated frame.
		let revealed = (height - self.starting_height).max(0.);

		start + (target - start) * revealed / (revealed + remaining)
	}
}

#[derive(Clone, Copy)]
struct RetainedRow {
	top: f32,
	priority: (bool, f32),
}

/// Resolve scrolling against the new layout before GPUI paints or registers hitboxes.
struct PaginationLayout {
	child: AnyElement,
	geometry: Rc<RefCell<Geometry>>,
	scroll: ScrollHandle,
	role: LayoutRole,
}
impl Element for PaginationLayout {
	type PrepaintState = ();
	type RequestLayoutState = ();

	fn id(&self) -> Option<ElementId> {
		None
	}

	fn source_location(&self) -> Option<&'static Location<'static>> {
		None
	}

	fn request_layout(
		&mut self,
		_: Option<&GlobalElementId>,
		_: Option<&InspectorElementId>,
		window: &mut Window,
		cx: &mut App,
	) -> (LayoutId, ()) {
		if matches!(self.role, LayoutRole::Viewport { .. }) {
			let mut geometry = self.geometry.borrow_mut();

			geometry.pending_layout = None;
			geometry.retained_layout = None;
			geometry.saved_row_layout = None;
			geometry.content_layout = None;

			if let Some(height) = geometry.pending.as_ref().and_then(Anchor::reveal_height) {
				height.set(None);
			}
		}

		let layout = self.child.request_layout(window, cx);
		let mut geometry = self.geometry.borrow_mut();

		match &self.role {
			LayoutRole::Content => geometry.content_layout = Some(layout),
			LayoutRole::SavedRow => geometry.saved_row_layout = Some(layout),
			LayoutRole::Row(key) => geometry.register_layout(key, layout),
			LayoutRole::Viewport { .. } => {},
		}

		(layout, ())
	}

	fn prepaint(
		&mut self,
		_: Option<&GlobalElementId>,
		_: Option<&InspectorElementId>,
		bounds: Bounds<Pixels>,
		_: &mut (),
		window: &mut Window,
		cx: &mut App,
	) {
		if let LayoutRole::Viewport { bottom_gap, saved_row_top } = self.role {
			let mut geometry = self.geometry.borrow_mut();

			geometry.retained_rows.clear();

			let direct = if let Some(PrependWheel::AwaitingLayout { direct, smooth }) =
				geometry.prepend_wheel
			{
				geometry.prepend_wheel =
					(smooth != gpui::px(0.)).then_some(PrependWheel::LaidOut { smooth });

				if geometry.prepend_wheel.is_some() {
					window.request_animation_frame();
				}

				direct
			} else {
				gpui::px(0.)
			};
			let anchor =
				geometry.retained_layout.take().map(|(row, layout)| (row.top, layout)).or_else(
					|| {
						let layout = geometry.pending_layout.take()?;
						let anchor = geometry.pending.as_ref()?;

						if let Some(reveal) = &anchor.composer_reveal {
							let height = f32::from(window.layout_bounds(layout).size.height);
							let remaining = anchor
								.steps
								.as_ref()
								.filter(|steps| steps.opening)
								.and_then(|steps| steps.remaining_height.get())
								.map_or(0., f32::from);
							let top = reveal.viewport_top(
								anchor.viewport_top,
								height,
								bounds.size.height.into(),
								remaining,
							);

							Some((top, layout))
						} else if geometry.process_motion_until.is_none() {
							Some((geometry.pending.take()?.viewport_top, layout))
						} else {
							None
						}
					},
				);

			if let Some((viewport_top, layout)) = anchor {
				let top = f32::from(window.layout_bounds(layout).origin.y - bounds.origin.y);

				// The scroll container clamps against its new content size in its own prepaint.
				self.scroll.set_offset(gpui::point(
					self.scroll.offset().x,
					gpui::px(viewport_top - top) + direct,
				));
			} else if direct != gpui::px(0.) {
				let offset = self.scroll.offset();

				self.scroll.set_offset(gpui::point(offset.x, offset.y + direct));
			}
			if let Some(top) = saved_row_top
				&& let Some(layout) = geometry.saved_row_layout
			{
				let row_top = window.layout_bounds(layout).origin.y - bounds.origin.y;

				self.scroll
					.set_offset(gpui::point(self.scroll.offset().x, gpui::px(top) - row_top));
			} else if let Some(gap) = bottom_gap
				&& let Some(layout) = geometry.content_layout
			{
				let height = window.layout_bounds(layout).size.height;
				let maximum = (height - bounds.size.height).max(gpui::px(0.));

				// Ease only the reader's distance from the bottom. Content growth,
				// including a disclosure, follows this frame's layout without lag.
				self.scroll.set_offset(gpui::point(
					self.scroll.offset().x,
					-(maximum - gpui::px(gap)).max(gpui::px(0.)),
				));
			}
		}

		self.child.prepaint(window, cx);

		if matches!(self.role, LayoutRole::Viewport { .. }) {
			frame_trace::transcript_layout(
				self.scroll.max_offset().y.into(),
				self.scroll.offset().y.into(),
			);
		}
	}

	fn paint(
		&mut self,
		_: Option<&GlobalElementId>,
		_: Option<&InspectorElementId>,
		_: Bounds<Pixels>,
		_: &mut (),
		_: &mut (),
		window: &mut Window,
		cx: &mut App,
	) {
		self.child.paint(window, cx);
	}
}

fn measure_spacer_row(
	positions: &mut BTreeMap<RowKey, (f32, f32)>,
	key: &RowKey,
	measurement: (f32, f32),
	mark: Option<&Cell<f32>>,
) {
	match positions.get_mut(key) {
		Some(previous) if *previous != measurement => *previous = measurement,
		Some(_) => {},
		None => {
			positions.insert(key.clone(), measurement);
		},
	}

	if let Some(mark) = mark
		&& mark.get() != measurement.0
	{
		mark.set(measurement.0);
	}
}

fn row_key(entry: &AgentTimelineEntry) -> RowKey {
	let (position, kind, id) = native_timeline::key(entry);

	RowKey::Native(position, kind, id.into())
}

#[cfg(test)]
mod tests {
	use std::{future, iter, thread, time::Duration};

	use crate::{
		shell::agent_surface::native_timeline::{
			Pagination,
			scroll::{
				self, AgentSurface, AgentTimelineEntry, AgentTimelinePage, Anchor, Binding,
				Geometry, HistoryRows, Layout, Viewport,
			},
		},
		ui_frame,
	};
	use decodex_protocol::AgentTimelineContent;

	#[test]
	fn disclosure_anchor_tracks_each_layout_until_motion_finishes() {
		let key = scroll::row_key(&row(1));
		let mut geometry = Geometry {
			pending: Some(Anchor {
				key: key.clone(),
				viewport_top: 100.,
				steps: None,
				composer_reveal: None,
				revision: 1,
				scheduled: false,
			}),
			process_motion_until: Some(
				std::time::Instant::now() + std::time::Duration::from_secs(1),
			),
			..Default::default()
		};

		assert_eq!(geometry.measure(key.clone(), 300., 20.), Some(1));
		assert_eq!(geometry.finish(1, 1_000.), Some(-200.));
		assert_eq!(geometry.measure(key.clone(), 420., 20.), Some(1));
		assert_eq!(geometry.finish(1, 1_000.), Some(-320.));

		geometry.process_motion_until = Some(std::time::Instant::now());

		assert_eq!(geometry.measure(key, 500., 20.), Some(1));
		assert_eq!(geometry.finish(1, 1_000.), Some(-400.));
		assert!(geometry.pending.is_none());
	}

	fn row(position: u64) -> AgentTimelineEntry {
		AgentTimelineEntry {
			position,
			content: decodex_protocol::AgentTimelineContent::Item {
				collaboration: None,
				phase: None,

				turn_id: "turn".into(),
				item_id: format!("item-{position}"),
				kind: "agentMessage".into(),
				text: "Assistant content without a user-message anchor.\n\n".repeat(15),
				truncated: false,
				activity: None,
				attachments: vec![],
			},
		}
	}

	#[test]
	fn spacer_rows_keep_current_geometry_and_rail_mark_when_moved() {
		let mut geometry = Geometry::default();
		let key = scroll::row_key(&row(1));
		let mark = std::cell::Cell::new(0.);

		scroll::measure_spacer_row(&mut geometry.rows, &key, (300., 30.), Some(&mark));

		assert_eq!(geometry.rows[&key], (300., 30.));
		assert_eq!(mark.get(), 300.);

		// A freshly created mark can need its position even when layout is unchanged.
		let mark = std::cell::Cell::new(0.);

		scroll::measure_spacer_row(&mut geometry.rows, &key, (300., 30.), Some(&mark));

		assert_eq!(mark.get(), 300.);

		scroll::measure_spacer_row(&mut geometry.rows, &key, (390., 36.), Some(&mark));

		geometry.capture_visible(-350., 100., |_, top| Some((false, top)));

		assert_eq!(geometry.rows[&key], (390., 36.));
		assert_eq!(geometry.retained_rows[&key].top, 40.);
		assert_eq!(mark.get(), 390.);
	}

	#[test]
	fn measured_rows_keep_space_and_selection_with_a_viewport_buffer() {
		let viewport = Viewport::default();
		let entry = row(1);

		viewport.0.borrow_mut().measure(scroll::row_key(&entry), 5_000., 700.);

		assert_eq!(
			viewport.offscreen_height(&entry, 0., 900., HistoryRows::Transcript),
			Some(700.)
		);
		assert_eq!(viewport.offscreen_height(&entry, -4_000., 900., HistoryRows::Transcript), None);
		assert_eq!(viewport.offscreen_height(&entry, -5_800., 900., HistoryRows::Transcript), None);
		assert_eq!(
			viewport.offscreen_height(&entry, -7_000., 900., HistoryRows::Transcript),
			Some(700.)
		);

		viewport.0.borrow_mut().pinned = Some(scroll::row_key(&entry));

		assert_eq!(viewport.offscreen_height(&entry, 0., 900., HistoryRows::Transcript), None);
	}

	#[gpui::test]
	fn a_new_process_fold_keeps_older_history_virtualized(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |s, _| {
			let entries = vec![row(1), row(10), row(11), row(12)];

			s.timeline.native.entries = entries.clone();

			let group = super::super::groups::Group {
				input_index: None,
				turn: "turn".into(),
				turns: ["turn".into()].into(),
				indices: vec![2],
				expanded: false,
				first_index: 1,
				final_index: 1,
				count: 1,
				scheduled_followup: false,
				observations: vec![],
			};

			// The final reply can precede its last process item. Its header is
			// therefore the first affected row, not the first hidden item.
			for entry in &entries {
				s.timeline.native.viewport.0.borrow_mut().measure(
					scroll::row_key(entry),
					5_000.,
					700.,
				);
			}

			s.prepare_process_folds(&[group], [2].into_iter(), &Default::default(), None, None);

			let viewport = &s.timeline.native.viewport;

			assert_eq!(
				viewport.offscreen_height(&entries[0], 0., 900., HistoryRows::Transcript),
				Some(700.),
				"a new fold must not remount previously measured older replies"
			);

			for entry in &entries[1..] {
				assert_eq!(
					viewport.offscreen_height(entry, 0., 900., HistoryRows::Transcript),
					None
				);

				viewport.0.borrow_mut().measure(scroll::row_key(entry), 5_000., 700.);
			}

			s.prepare_process_folds(&[], iter::empty(), &Default::default(), None, None);

			assert_eq!(
				s.timeline.native.viewport.offscreen_height(
					&entries[0],
					0.,
					900.,
					HistoryRows::Transcript
				),
				Some(700.)
			);

			for entry in &entries[1..] {
				assert_eq!(
					s.timeline.native.viewport.offscreen_height(
						entry,
						0.,
						900.,
						HistoryRows::Transcript
					),
					None
				);
			}
		});
	}

	#[test]
	fn layout_changes_invalidate_measured_heights() {
		let viewport = Viewport::default();
		let mut layout = Layout {
			window_width: 1_400.,
			left_width: 240.,
			right_width: 240.,
			transcript_width: 900.,
			left_visible: true,
			right_visible: true,
			graph_expanded: false,
		};

		viewport.prepare_layout(layout);

		let entry = row(1);

		viewport.0.borrow_mut().measure(scroll::row_key(&entry), 5_000., 700.);
		viewport.prepare_layout(layout);

		assert_eq!(
			viewport.offscreen_height(&entry, 0., 900., HistoryRows::Transcript),
			Some(700.)
		);

		layout.left_width = 300.;

		viewport.prepare_layout(layout);

		assert_eq!(viewport.offscreen_height(&entry, 0., 900., HistoryRows::Transcript), None);
	}

	fn initialize_latest_history(
		s: &mut AgentSurface,
		cx: &mut gpui::Context<AgentSurface>,
	) -> Binding {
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

		let binding =
			Binding { work: work.id.clone(), thread: "thread".into(), account: "account".into() };

		assert!(s.timeline.native.replace(
			binding.clone(),
			AgentTimelinePage {
				terminal_turns: Default::default(),
				scheduled_followup_turns: Default::default(),
				source_threads: Default::default(),
				thread_id: "thread".into(),
				entries: vec![row(10)],
				next_cursor: None,
				weather: Default::default(),
				thread_token_total: None,
				thread_token_breakdown: None,
				thread_metrics: None,
				safety_buffering_turn_id: None,
				observed_activities: Vec::new(),
				active_realtime_session_at_page_start: None,
			}
		));

		cx.notify();

		binding
	}

	#[gpui::test]
	fn latest_short_step_opens_above_the_composer(cx: &mut gpui::TestAppContext) {
		for initially_scrollable in [true, false] {
			assert_latest_short_step_opens_above_the_composer(cx, initially_scrollable);
		}
	}

	fn assert_latest_short_step_opens_above_the_composer(
		cx: &mut gpui::TestAppContext,
		initially_scrollable: bool,
	) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		visual.simulate_resize(gpui::size(gpui::px(1_400.), gpui::px(500.)));

		let binding = surface.update(visual, |s, cx| initialize_latest_steps(s, cx, 1));

		visual.update(ui_frame::draw_frame);
		visual.executor().advance_clock(Duration::from_millis(300));
		visual.update(ui_frame::draw_frame);

		let scroll = surface.read_with(visual, |s, _| s.timeline.scroll[&binding.work].clone());

		assert!(scroll.max_offset().y > gpui::px(100.));

		if !initially_scrollable {
			// Fit the collapsed history before the user reveals additional content.
			visual.simulate_resize(gpui::size(
				gpui::px(1_400.),
				gpui::px(501.) + scroll.max_offset().y,
			));
			visual.update(ui_frame::draw_frame);

			assert_eq!(scroll.max_offset().y, gpui::px(0.));
		}

		scroll.scroll_to_bottom();
		visual.update(ui_frame::draw_frame);

		assert!((scroll.offset().y + scroll.max_offset().y).abs() < gpui::px(1.));

		let composer = visual.debug_bounds("floating-composer").unwrap();
		let header = visual.debug_bounds("turn-process-toggle").unwrap();
		let block = visual.debug_bounds("turn-process-block").unwrap();

		assert!(
			header.bottom() <= composer.top() + gpui::px(1.),
			"collapsed header {:?} should be above composer {:?}",
			header,
			composer,
		);
		assert!(visual.debug_bounds("archived-process-content").is_none());

		visual.simulate_click(header.center(), Default::default());
		visual.update(ui_frame::draw_current_frame);

		assert_eq!(
			visual.debug_bounds("turn-process-block").unwrap(),
			block,
			"opening must not move the process before its first animated frame",
		);

		for delay in [65, 180] {
			visual.executor().advance_clock(Duration::from_millis(delay));
			visual.update(ui_frame::draw_frame);

			let visible = visual.debug_bounds("turn-process-block").unwrap();

			assert!(visible.size.height > block.size.height, "{delay}: {block:?} -> {visible:?}");
			assert!(
				visible.bottom() <= composer.top() + gpui::px(1.),
				"{delay}: expanded Step ends at {:?} behind composer starting at {:?}",
				visible.bottom(),
				composer.top(),
			);
		}
	}

	fn initialize_latest_steps(
		surface: &mut AgentSurface,
		cx: &mut gpui::Context<AgentSurface>,
		steps: u64,
	) -> Binding {
		let binding = initialize_latest_history(surface, cx);
		let mut prompt = row(0);

		if let AgentTimelineContent::Item { kind, .. } = &mut prompt.content {
			*kind = "userMessage".into();
		}

		let mut entries = vec![prompt];

		entries.extend((1..=steps).map(|position| {
			let mut step = row(position);

			if let AgentTimelineContent::Item { kind, text, .. } = &mut step.content {
				*kind = "reasoning".into();
				*text = "Checked the result.\n\nReviewed the files.\n\nRead the logs.\n\nFinished."
					.into();
			}

			step
		}));

		entries.push(AgentTimelineEntry {
			position: steps + 1,
			content: AgentTimelineContent::TurnBoundary {
				turn_id: "turn".into(),
				completed: true,
				status: Some("interrupted".into()),
				started_at_micros: None,
				duration_ms: None,
				timing: None,
				usage: None,
				usage_summary: None,
				error: None,
			},
		});

		assert!(surface.timeline.native.replace(binding.clone(), scroll_page(entries, None)));

		surface.timeline.follow_paused.insert(binding.work.clone());

		binding
	}

	#[gpui::test]
	fn latest_long_steps_approach_the_top_over_multiple_frames(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		visual.simulate_resize(gpui::size(gpui::px(1_400.), gpui::px(500.)));

		let binding = surface.update(visual, |s, cx| initialize_latest_steps(s, cx, 40));

		visual.update(ui_frame::draw_frame);
		visual.executor().advance_clock(Duration::from_millis(300));
		visual.update(ui_frame::draw_frame);

		let scroll = surface.read_with(visual, |s, _| s.timeline.scroll[&binding.work].clone());

		scroll.scroll_to_bottom();
		visual.update(ui_frame::draw_frame);
		visual.executor().advance_clock(Duration::from_millis(240));
		visual.update(ui_frame::draw_frame);

		let header = visual.debug_bounds("turn-process-toggle").unwrap();
		let collapsed = visual.debug_bounds("turn-process-block").unwrap();
		let viewport_top = scroll.bounds().top();

		assert!(header.top() - viewport_top > gpui::px(100.));

		visual.simulate_click(header.center(), Default::default());
		visual.update(ui_frame::draw_current_frame);

		assert_eq!(visual.debug_bounds("turn-process-block").unwrap(), collapsed);

		visual.executor().advance_clock(Duration::from_millis(16));
		visual.update(ui_frame::draw_current_frame);

		let first = visual.debug_bounds("turn-process-block").unwrap();

		assert!(first.size.height > collapsed.size.height);
		assert!(visual.debug_bounds("native-process-spacer").is_some());
		assert!(visual.debug_bounds("native-process-row-1").is_some());
		assert!(visual.debug_bounds("native-process-row-40").is_none());
		assert!(
			first.top() > viewport_top + gpui::px(8.) && first.top() < collapsed.top(),
			"first animated frame jumped from {:?} to {:?}, viewport starts at {:?}",
			collapsed.top(),
			first.top(),
			viewport_top,
		);

		visual.executor().advance_clock(Duration::from_millis(80));
		visual.update(ui_frame::draw_current_frame);

		assert!(scroll.max_offset().y + scroll.offset().y > gpui::px(48.));
		assert!(surface.read_with(visual, |s, _| s.opening_steps_from_latest()));
		assert!(visual.debug_bounds("jump-to-latest").is_none());

		visual.executor().advance_clock(Duration::from_millis(240));
		visual.update(ui_frame::draw_current_frame);

		let expanded = visual.debug_bounds("turn-process-block").unwrap();

		assert!(expanded.size.height > first.size.height);
		assert!((expanded.top() - viewport_top).abs() <= gpui::px(1.));
		assert!(
			!surface.read_with(visual, |s, _| s.timeline.native.viewport.0.borrow().is_settling())
		);

		let measured_maximum = scroll.max_offset().y;

		visual.update(ui_frame::draw_current_frame);

		assert!((scroll.max_offset().y - measured_maximum).abs() <= gpui::px(1.));

		visual.executor().advance_clock(Duration::from_millis(240));
		visual.update(ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("jump-to-latest").is_some());

		let header = visual.debug_bounds("turn-process-toggle").unwrap();

		visual.simulate_click(header.center(), Default::default());
		visual.update(ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("native-process-spacer").is_some());

		visual.executor().advance_clock(Duration::from_millis(240));
		visual.update(ui_frame::draw_current_frame);

		let header = visual.debug_bounds("turn-process-toggle").unwrap();

		visual.simulate_click(header.center(), Default::default());
		visual.update(ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("native-process-spacer").is_some());
	}

	#[gpui::test]
	fn folded_find_previews_only_the_selected_item_and_uses_its_anchor(
		cx: &mut gpui::TestAppContext,
	) {
		cx.update(crate::shell::bind_keys);

		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		visual.simulate_resize(gpui::size(gpui::px(1_400.), gpui::px(500.)));

		let binding = open_folded_search_result(&surface, visual);

		visual.update(ui_frame::draw_current_frame);
		visual
			.update(|window, cx| surface.update(cx, |s, cx| s.open_conversation_find(window, cx)));
		visual.update(ui_frame::draw_current_frame);
		visual.executor().advance_clock(std::time::Duration::from_millis(240));
		visual.update(ui_frame::draw_current_frame);
		visual.simulate_input("needle");
		visual.update(ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("conversation-find-folded-preview").is_none());

		for position in [2, 3] {
			visual.simulate_keystrokes("enter");
			visual.update(ui_frame::draw_current_frame);

			let preview = visual.debug_bounds("conversation-find-folded-preview").unwrap();

			assert!(visual.debug_bounds("archived-process-content").is_none());
			assert!(visual.debug_bounds("conversation-find-current").is_none());

			surface.read_with(visual, |s, _| {
				assert!(s.timeline.native.expanded_turns.is_empty());

				let scroll = &s.timeline.scroll[&binding.work];
				let geometry = s.timeline.native.viewport.0.borrow();
				let (top, _) = geometry.rows[&scroll::row_key(&row(position))];

				assert!((top + f32::from(scroll.offset().y) - 56.).abs() < 1.);

				let preview_y = preview.top() - scroll.bounds().top();

				if position == 2 {
					assert!(
						preview_y > gpui::px(57.),
						"the distinct header owns the first hit's anchor"
					);
				} else {
					assert!((preview_y - gpui::px(56.)).abs() < gpui::px(1.));
				}
			});
		}

		let following_reply = scroll::row_key(&row(4));

		for close in [false, true] {
			let before = surface.update(visual, |s, _| {
				let scroll = &s.timeline.scroll[&binding.work];
				let mut geometry = s.timeline.native.viewport.0.borrow_mut();
				let top = geometry.rows[&following_reply].0 + f32::from(scroll.offset().y);

				assert!(top > 0. && top < f32::from(scroll.bounds().size.height));

				geometry.painted_rows.clear();

				top
			});

			visual.simulate_keystrokes(if close { "escape" } else { "x" });
			visual.update(ui_frame::draw_current_frame);

			assert!(visual.debug_bounds("conversation-find-folded-preview").is_none());

			surface.read_with(visual, |s, _| {
				assert!(s.timeline.native.find.current.is_none());
				assert!(s.timeline.native.expanded_turns.is_empty());

				let geometry = s.timeline.native.viewport.0.borrow();
				let painted = &geometry.painted_rows[&following_reply];

				assert!(
					painted.iter().all(|y| (*y - before).abs() < 1.),
					"{before} -> {painted:?}"
				);
			});

			if close {
				visual.update(|window, cx| {
					surface.update(cx, |s, cx| s.open_conversation_find(window, cx))
				});
				visual.update(ui_frame::draw_current_frame);
				visual.executor().advance_clock(std::time::Duration::from_millis(240));
				visual.update(ui_frame::draw_current_frame);
			} else {
				visual.simulate_keystrokes("backspace");
			}

			visual.simulate_keystrokes("enter enter");
			visual.update(ui_frame::draw_current_frame);

			assert!(visual.debug_bounds("conversation-find-folded-preview").is_some());
		}

		let header = visual.debug_bounds("turn-process-toggle").unwrap();

		visual.simulate_click(header.center(), Default::default());
		visual.update(ui_frame::draw_current_frame);
		visual.executor().advance_clock(std::time::Duration::from_millis(240));
		visual.update(ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("conversation-find-folded-preview").is_none());
		assert!(visual.debug_bounds("conversation-find-current").is_some());
		assert!(visual.debug_bounds("archived-process-content").is_some());
	}

	fn open_folded_search_result(
		surface: &gpui::Entity<AgentSurface>,
		visual: &mut gpui::VisualTestContext,
	) -> Binding {
		surface.update(visual, |s, cx| {
			let binding = initialize_latest_history(s, cx);
			let message = |position, role: &str, content: Option<&str>| {
				let mut entry = row(position);

				if let AgentTimelineContent::Item { kind, text, .. } = &mut entry.content {
					*kind = role.into();

					if let Some(content) = content {
						*text = content.into();
					}
				}

				entry
			};
			let entries = vec![
				message(1, "userMessage", None),
				message(2, "reasoning", Some("First needle in this response")),
				message(3, "reasoning", Some("Second needle in this response")),
				message(4, "agentMessage", None),
				AgentTimelineEntry {
					position: 5,
					content: AgentTimelineContent::TurnBoundary {
						turn_id: "turn".into(),
						completed: true,
						status: Some("completed".into()),
						started_at_micros: None,
						duration_ms: None,
						timing: None,
						usage_summary: None,
						usage: None,
						error: None,
					},
				},
			];

			assert!(s.timeline.native.replace(binding.clone(), scroll_page(entries, None)));

			s.timeline.native.saved_positions = true;

			s.timeline.follow_paused.insert(binding.work.clone());
			cx.notify();

			binding
		})
	}

	#[gpui::test]
	fn folded_find_expands_only_requested_neighbors_and_keeps_the_hit_fixed(
		cx: &mut gpui::TestAppContext,
	) {
		cx.update(crate::shell::bind_keys);

		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		visual.simulate_resize(gpui::size(gpui::px(1_400.), gpui::px(640.)));

		surface.update(visual, |s, cx| {
			let binding = initialize_latest_history(s, cx);
			let mut prompt = row(1);

			if let AgentTimelineContent::Item { kind, .. } = &mut prompt.content {
				*kind = "userMessage".into();
			}

			let mut entries = vec![prompt];

			entries.extend((2..14).map(|position| {
				let mut step = row(position);

				if let AgentTimelineContent::Item { kind, text, .. } = &mut step.content {
					*kind = "reasoning".into();
					*text = if [7, 8].contains(&position) {
						"Find this needle".into()
					} else {
						format!("Step {position}")
					};
				}

				step
			}));

			entries.push(row(14));
			entries.push(AgentTimelineEntry {
				position: 15,
				content: AgentTimelineContent::TurnBoundary {
					turn_id: "turn".into(),
					completed: true,
					status: Some("completed".into()),
					started_at_micros: None,
					duration_ms: None,
					timing: None,
					usage: None,
					usage_summary: None,
					error: None,
				},
			});

			assert!(s.timeline.native.replace(binding, scroll_page(entries, None)));

			cx.notify();
		});

		visual.update(ui_frame::draw_current_frame);

		verify_folded_find_context(surface, visual);
	}

	fn verify_folded_find_context(
		surface: gpui::Entity<AgentSurface>,
		visual: &mut gpui::VisualTestContext,
	) {
		let refocus = |visual: &mut gpui::VisualTestContext| {
			visual.update(|window, cx| {
				surface.update(cx, |s, cx| s.open_conversation_find(window, cx))
			});
		};

		refocus(visual);

		visual.update(ui_frame::draw_current_frame);
		visual.executor().advance_clock(std::time::Duration::from_millis(240));
		visual.update(ui_frame::draw_current_frame);
		visual.simulate_input("needle");
		visual.simulate_keystrokes("enter");
		visual.update(ui_frame::draw_current_frame);

		let preview = "conversation-find-folded-preview";
		let bounds = visual.debug_bounds(preview).unwrap();
		let top = bounds.top();
		let center = bounds.center().x;

		assert!(visual.debug_bounds("find-context-step-6").is_none());
		assert!(visual.debug_bounds("find-context-step-8").is_none());
		assert!(visual.debug_bounds("archived-process-content").is_none());

		for (control, arrow, earlier) in [
			("find-expand-earlier-steps", "find-expand-earlier-steps-arrow", true),
			("find-expand-later-steps", "find-expand-later-steps-arrow", false),
		] {
			let button = visual.debug_bounds(control).unwrap();

			assert!((center - visual.debug_bounds(arrow).unwrap().center().x).abs() < gpui::px(1.));
			assert!((bounds.left() - button.left()).abs() < gpui::px(1.));
			assert!((bounds.right() - button.right()).abs() < gpui::px(1.));

			let edge = if earlier {
				button.left() + gpui::px(12.)
			} else {
				button.right() - gpui::px(12.)
			};

			visual.simulate_click(gpui::point(edge, button.center().y), Default::default());
			visual.update(ui_frame::draw_current_frame);

			let current = visual.debug_bounds(preview).unwrap().top();

			assert!((current - top).abs() < gpui::px(1.), "{top:?} -> {current:?}");
		}
		for step in [
			"find-context-step-4",
			"find-context-step-6",
			"find-context-step-8",
			"find-context-step-10",
		] {
			assert!(visual.debug_bounds(step).is_some(), "{step} should be shown");
		}
		for step in ["find-context-step-3", "find-context-step-7", "find-context-step-11"] {
			assert!(visual.debug_bounds(step).is_none(), "{step} should remain folded");
		}

		surface.read_with(visual, |s, _| assert!(s.timeline.native.expanded_turns.is_empty()));
		visual.simulate_keystrokes("space");
		visual.update(ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("find-context-step-11").is_some());
		assert!((visual.debug_bounds(preview).unwrap().top() - top).abs() < gpui::px(1.));

		refocus(visual);

		visual.simulate_keystrokes("enter");
		visual.update(ui_frame::draw_current_frame);

		assert!(visual.debug_bounds(preview).is_some());
		assert!(visual.debug_bounds("find-context-step-6").is_none());
		assert!(visual.debug_bounds("find-context-step-10").is_none());
	}

	#[gpui::test]
	fn saved_process_children_keep_exact_space_and_reveal_offscreen_matches(
		cx: &mut gpui::TestAppContext,
	) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		visual.simulate_resize(gpui::size(gpui::px(1_400.), gpui::px(500.)));

		let binding = open_saved_process_timeline(&surface, visual);

		visual.update(ui_frame::draw_current_frame);

		let (height, initial_preparations) = surface.update(visual, |s, cx| {
			let geometry = s.timeline.native.viewport.0.borrow();
			let first = scroll::row_key(&row(1));

			assert_eq!(geometry.process_rows.len(), 59);
			assert_ne!(geometry.rows[&first], geometry.process_rows[&first]);
			assert!(geometry.prepared_archive_plan.is_some());

			let scroll = &s.timeline.scroll[&binding.work];

			scroll.set_offset(gpui::Point::default());
			cx.notify();

			(
				scroll.max_offset().y + scroll.bounds().size.height,
				geometry.process_fold_preparations,
			)
		});

		visual.update(ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("native-process-spacer").is_some());
		assert!(visual.debug_bounds("native-process-row-30").is_none());

		surface.update(visual, |s, cx| {
			let scroll = &s.timeline.scroll[&binding.work];

			assert_eq!(
				s.timeline.native.viewport.0.borrow().process_fold_preparations,
				initial_preparations
			);
			assert!(
				(scroll.max_offset().y + scroll.bounds().size.height - height).abs() < gpui::px(1.)
			);

			let key = (30, 1, "item-30".to_owned());

			s.timeline.native.find.open = true;
			s.timeline.native.find.current = Some(key.clone());

			s.timeline.native.viewport.find(key);
			cx.notify();
		});

		visual.update(ui_frame::draw_current_frame);

		let (highlighted_height, highlighted_preparations) = surface.update(visual, |s, cx| {
			let geometry = s.timeline.native.viewport.0.borrow();
			let (top, _) = geometry.rows[&scroll::row_key(&row(30))];
			let scroll = &s.timeline.scroll[&binding.work];

			assert!((top + f32::from(scroll.offset().y) - 56.).abs() < 1.);
			assert_eq!(geometry.process_fold_preparations, initial_preparations + 1);

			cx.notify();

			(
				scroll.max_offset().y + scroll.bounds().size.height,
				geometry.process_fold_preparations,
			)
		});

		visual.update(ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("native-process-spacer").is_some());
		assert!(visual.debug_bounds("conversation-find-current").is_some());

		surface.update(visual, |s, cx| {
			let scroll = &s.timeline.scroll[&binding.work];

			assert!(
				(scroll.max_offset().y + scroll.bounds().size.height - highlighted_height).abs()
					< gpui::px(1.)
			);
			assert_eq!(
				s.timeline.native.viewport.0.borrow().process_fold_preparations,
				highlighted_preparations
			);

			s.timeline.native.completions.present_live("turn", "item-1");
			cx.notify();
		});

		visual.update(ui_frame::draw_current_frame);
		surface.read_with(visual, |s, _| {
			assert!(s.timeline.native.completions.settled());
			assert!(
				s.timeline.native.viewport.0.borrow().process_fold_preparations
					> highlighted_preparations
			);
		});
	}

	fn open_saved_process_timeline(
		surface: &gpui::Entity<AgentSurface>,
		visual: &mut gpui::VisualTestContext,
	) -> Binding {
		surface.update(visual, |s, cx| {
			let binding = initialize_latest_history(s, cx);
			let message = |position, kind: &str| {
				let mut entry = row(position);

				if let AgentTimelineContent::Item { kind: role, text, .. } = &mut entry.content {
					*role = kind.into();
					*text =
						format!("Process step {position}\n\n{}", "A line of detail.\n\n".repeat(3));
				}

				entry
			};
			let mut entries = vec![message(0, "userMessage")];

			entries.extend((1..60).map(|position| message(position, "reasoning")));
			entries.push(message(60, "agentMessage"));
			entries.push(AgentTimelineEntry {
				position: 61,
				content: AgentTimelineContent::TurnBoundary {
					turn_id: "turn".into(),
					completed: true,
					status: Some("completed".into()),
					started_at_micros: None,
					duration_ms: None,
					timing: None,
					usage_summary: None,
					usage: None,
					error: None,
				},
			});

			assert!(s.timeline.native.replace(binding.clone(), scroll_page(entries, None)));

			s.timeline.native.saved_positions = true;

			s.timeline.native.expanded_turns.insert("turn".into());
			s.timeline.follow_paused.insert(binding.work.clone());
			s.snapshot.as_mut().unwrap().archived_work_ids.insert(binding.work.clone());
			cx.notify();

			binding
		})
	}

	#[gpui::test]
	fn latest_arrival_scrolls_new_layout_but_respects_a_later_wheel_gesture(
		cx: &mut gpui::TestAppContext,
	) {
		for (cancel, cold, summary) in [
			(false, false, false),
			(true, false, false),
			(false, true, false),
			(false, false, true),
			(true, false, true),
			(false, true, true),
		] {
			let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

			visual.simulate_resize(gpui::size(gpui::px(1_400.), gpui::px(500.)));

			let binding = surface.update(visual, initialize_latest_history);

			visual.update(crate::ui_frame::draw_current_frame);

			surface.update(visual, |s, cx| {
				s.workspace.details_visible = true;

				cx.notify();
			});

			visual.update(crate::ui_frame::draw_current_frame);

			thread::sleep(std::time::Duration::from_millis(250));

			visual.update(crate::ui_frame::draw_current_frame);

			let button = visual.debug_bounds("native-latest-action").unwrap();

			visual.simulate_click(button.center(), Default::default());

			let scroll = surface.read_with(visual, |s, _| {
				assert_eq!(
					s.timeline.native.entries,
					vec![row(10)],
					"keep the visible page while the read is pending"
				);
				assert!(s.timeline.native.viewport.0.borrow().latest_requested);

				s.timeline.scroll[&binding.work].clone()
			});

			if cancel {
				visual.simulate_event(gpui::ScrollEvent {
					position: scroll.bounds().center(),
					delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-40.))),
					..Default::default()
				});
			}

			surface.update(visual, |s, cx| {
				if cold {
					s.timeline.scroll.remove(&binding.work);
				}
				if summary {
					s.refresh_native_summary(
						binding.clone(),
						(100..105).map(|position| row(position).content).collect(),
					);
				} else {
					assert!(s.refresh_native_history(
						binding.clone(),
						AgentTimelinePage {
							terminal_turns: Default::default(),
							scheduled_followup_turns: Default::default(),
							source_threads: Default::default(),
							thread_id: "thread".into(),
							entries: (100..105).map(row).collect(),
							next_cursor: None,
							weather: Default::default(),
							thread_token_total: None,
							thread_token_breakdown: None,
							thread_metrics: None,
							safety_buffering_turn_id: None,
							observed_activities: Vec::new(),
							active_realtime_session_at_page_start: None,
						}
					));
				}

				cx.notify();
			});
			visual.update(crate::ui_frame::draw_current_frame);

			let scroll = surface.read_with(visual, |s, _| s.timeline.scroll[&binding.work].clone());

			assert!(scroll.max_offset().y > gpui::px(1_000.));

			let distance = (scroll.offset().y + scroll.max_offset().y).abs();

			if cancel {
				assert!(distance > gpui::px(100.));
			} else {
				assert!(distance < gpui::px(1.), "summary={summary} cold={cold}: {distance:?}");
			}
		}
	}

	#[gpui::test]
	fn history_feedback_keeps_height_and_reading_position(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		visual.simulate_resize(gpui::size(gpui::px(1_400.), gpui::px(700.)));

		let work = surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);

			s.workspace.graph_visible = false;

			let work = s.selected.clone().unwrap();

			s.snapshot
				.as_mut()
				.unwrap()
				.work_items
				.iter_mut()
				.find(|item| item.id == work)
				.unwrap()
				.codex_thread_id = Some("thread".into());
			s.timeline.native.requested = Some((work.clone(), "thread".into()));

			assert!(s.timeline.native.replace(
				Binding { work: work.clone(), thread: "thread".into(), account: "account".into() },
				AgentTimelinePage {
					terminal_turns: Default::default(),
					scheduled_followup_turns: Default::default(),
					source_threads: Default::default(),
					thread_id: "thread".into(),
					entries: (0..4).map(row).collect(),
					next_cursor: Some("older".into()),
					weather: Default::default(),
					thread_token_total: None,
					thread_token_breakdown: None,
					thread_metrics: None,
					safety_buffering_turn_id: None,
					observed_activities: Vec::new(),
					active_realtime_session_at_page_start: None
				}
			));

			s.timeline.latest_follow_work = None;

			s.timeline.follow_paused.insert(work.clone());
			cx.notify();

			work
		});

		visual.update(|window, cx| {
			ui_frame::draw_frame(window, cx);
		});

		// The fixture closes the initially reserved dock. Measure refreshes only
		// after that independent panel animation has settled.
		thread::sleep(std::time::Duration::from_millis(240));

		visual.update(|window, cx| {
			ui_frame::draw_frame(window, cx);
		});

		let scroll = surface.read_with(visual, |s, _| s.timeline.scroll[&work].clone());

		scroll.set_offset(gpui::point(gpui::px(0.), gpui::px(-300.)));
		visual.update(|window, cx| {
			ui_frame::draw_frame(window, cx);
		});

		verify_history_scroll_limits(surface, visual, scroll);
	}

	fn verify_history_scroll_limits(
		surface: gpui::Entity<AgentSurface>,
		visual: &mut gpui::VisualTestContext,
		scroll: gpui::ScrollHandle,
	) {
		let maximum = scroll.max_offset();
		let offset = scroll.offset();

		for pending in [true, false, true, false] {
			surface.update(visual, |s, cx| {
				s.timeline.native.task =
					pending.then(|| cx.spawn(async |_, _| future::pending::<()>().await));

				cx.notify();
			});

			visual.update(|window, cx| {
				ui_frame::draw_frame(window, cx);
			});

			assert!(visual.debug_bounds("loading-feedback-Loading earlier history").is_none());
			assert!(visual.debug_bounds("native-timeline-retry").is_none());
			assert_eq!(
				scroll.max_offset(),
				maximum,
				"background refresh must not insert or remove rows"
			);
			assert_eq!(
				scroll.offset(),
				offset,
				"background refresh must preserve reading position"
			);
		}
		for pagination in [Pagination::Loading, Pagination::Failed, Pagination::Idle] {
			surface.update(visual, |s, cx| {
				s.timeline.native.pagination = pagination;
				s.timeline.native.task = (pagination == Pagination::Loading)
					.then(|| cx.spawn(async |_, _| future::pending::<()>().await));

				cx.notify();
			});

			visual.update(crate::ui_frame::draw_frame);

			if pagination == Pagination::Loading {
				for delay in [300, 16] {
					thread::sleep(std::time::Duration::from_millis(delay));

					visual.update(crate::ui_frame::draw_frame);
				}

				assert!(visual.debug_bounds("loading-feedback-Loading earlier history").is_some());
			}

			assert_eq!(
				visual.debug_bounds("native-timeline-retry").is_some(),
				pagination == Pagination::Failed
			);
			assert_eq!(scroll.max_offset(), maximum, "pagination feedback must not resize history");
			assert_eq!(scroll.offset(), offset, "pagination feedback must not move the reader");
		}
	}

	#[test]
	fn evicted_rows_and_obsolete_layout_callbacks_cannot_move_the_viewport() {
		let viewport = Viewport::default();
		let key = scroll::row_key(&row(10));

		viewport.0.borrow_mut().measure(key.clone(), 100., 300.);
		viewport.focus(key.clone());

		let old_revision = viewport.0.borrow_mut().measure(key.clone(), 600., 300.).unwrap();

		viewport.focus(key.clone());

		assert!(viewport.0.borrow_mut().finish(old_revision, 1_000.).is_none());

		let revision = viewport.0.borrow_mut().measure(key.clone(), 800., 300.).unwrap();

		assert_eq!(viewport.0.borrow_mut().finish(revision, 1_000.), Some(-744.));

		viewport.focus(key);
		viewport.retain(&[row(1)]);

		assert!(viewport.0.borrow().pending.is_none());
		assert!(viewport.0.borrow().rows.is_empty());
	}

	#[gpui::test]
	fn paging_preserves_visible_answer_when_older_steps_move_the_process_header(
		cx: &mut gpui::TestAppContext,
	) {
		let item = |position, new_kind: &str| {
			let mut entry = row(position);

			if let AgentTimelineContent::Item { kind, text, .. } = &mut entry.content {
				*kind = new_kind.into();

				if new_kind != "agentMessage" {
					*text = "Process step.".into();
				}
			}

			entry
		};
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		visual.simulate_resize(gpui::size(gpui::px(1_400.), gpui::px(500.)));

		let binding = surface.update(visual, |s, cx| {
			let binding = initialize_latest_history(s, cx);
			let terminal = AgentTimelineEntry {
				position: 12,
				content: AgentTimelineContent::TurnBoundary {
					turn_id: "turn".into(),
					completed: true,
					status: Some("completed".into()),
					started_at_micros: None,
					duration_ms: None,
					timing: None,
					usage_summary: None,
					usage: None,
					error: None,
				},
			};
			let latest = vec![item(10, "reasoning"), row(11), terminal];

			assert!(s.timeline.native.replace(binding.clone(), scroll_page(latest, Some("older"))));

			s.timeline.follow_paused.insert(binding.work.clone());

			binding
		});

		visual.update(ui_frame::draw_current_frame);

		let old_header = scroll::row_key(&item(10, "reasoning"));
		let answer = scroll::row_key(&row(11));
		let before = surface.update(visual, |s, cx| {
			let viewport = &s.timeline.native.viewport;
			let scroll = &s.timeline.scroll[&binding.work];
			let geometry = viewport.0.borrow();
			let (top, height) = geometry.rows[&old_header];
			let offset = f32::from(scroll.offset().y);
			let before = geometry.rows[&answer].0 + offset;

			assert!(top + height + offset > 0. && top + offset < before);

			drop(geometry);

			viewport.0.borrow_mut().painted_rows.clear();

			let earlier = vec![item(7, "userMessage"), item(8, "reasoning")];

			assert!(s.prepend_native_history(&binding, "older", scroll_page(earlier, None)));

			cx.notify();

			before
		});

		visual.update(|window, cx| {
			window.draw(cx).clear(cx);

			let s = surface.read(cx);
			let geometry = s.timeline.native.viewport.0.borrow();

			assert!(!geometry.painted_rows.contains_key(&old_header));
			assert!(geometry.painted_rows.contains_key(&scroll::row_key(&item(8, "reasoning"))));

			let painted = &geometry.painted_rows[&answer];

			assert!(!painted.is_empty());
			assert!(
				painted.iter().all(|top| (*top - before).abs() < 1.),
				"paging moved the visible answer from {before} to {painted:?}"
			);
		});
	}

	#[gpui::test]
	fn trimming_newer_rows_preserves_the_visible_row_and_bounds_geometry(
		cx: &mut gpui::TestAppContext,
	) {
		let short = |position| {
			let mut entry = row(position);

			if let decodex_protocol::AgentTimelineContent::Item { text, .. } = &mut entry.content {
				*text = "Agent message.".into();
			}

			entry
		};
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		visual.simulate_resize(gpui::size(gpui::px(1_400.), gpui::px(500.)));

		let binding = surface.update(visual, |s, cx| {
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

			assert!(s.timeline.native.replace(
				binding.clone(),
				scroll_page((10..1_010).map(short).collect(), Some("older"))
			));

			cx.notify();

			binding
		});

		visual.update(crate::ui_frame::draw_current_frame);

		let key = scroll::row_key(&row(11));

		surface.update(visual, |s, cx| {
			let top = s.timeline.native.viewport.0.borrow().rows[&key].0;

			s.timeline.scroll[&binding.work]
				.set_offset(gpui::point(gpui::px(0.), gpui::px(40. - top)));
			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		let before = surface.update(visual, |s, cx| {
			let before = s.timeline.native.viewport.0.borrow().rows[&key].0
				+ f32::from(s.timeline.scroll[&binding.work].offset().y);

			s.timeline.native.viewport.0.borrow_mut().painted_rows.clear();

			assert!(s.prepend_native_history(
				&binding,
				"older",
				scroll_page((1..4).map(short).collect(), None)
			));
			assert!(s.timeline.native.browsing_window);

			cx.notify();

			before
		});

		for frame in 0..3 {
			visual.update(|window, cx| {
				window.draw(cx).clear(cx);

				let s = surface.read(cx);
				let geometry = s.timeline.native.viewport.0.borrow();
				let painted = geometry.painted_rows[&key]
					.iter()
					.copied()
					.find(|p| (*p - before).abs() >= 1.)
					.unwrap_or(before);

				assert!(
					(painted - before).abs() < 1.,
					"frame {frame} moved visible history from {before} to {painted}"
				);
			});

			visual.run_until_parked();
		}

		surface.read_with(visual, |s, _| {
			let geometry = s.timeline.native.viewport.0.borrow();
			let after =
				geometry.rows[&key].0 + f32::from(s.timeline.scroll[&binding.work].offset().y);

			assert!((after - before).abs() < 1., "trim moved row from {before} to {after}");
			assert_eq!(s.timeline.native.entries.len(), 1_000);
			assert_eq!(geometry.rows.len(), 1_000);
			assert!(!geometry.rows.contains_key(&scroll::row_key(&row(1_009))));
		});
	}

	#[gpui::test]
	fn older_page_preserves_visible_assistant_row_without_user_rail_marks(
		cx: &mut gpui::TestAppContext,
	) {
		check_assistant_anchor_at_prepend(cx, 0.);
	}

	#[gpui::test]
	fn wheel_before_the_prepend_frame_keeps_the_anchor_and_applies_its_delta(
		cx: &mut gpui::TestAppContext,
	) {
		check_assistant_anchor_at_prepend(cx, 12.);
	}

	fn check_assistant_anchor_at_prepend(cx: &mut gpui::TestAppContext, wheel_delta: f32) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		visual.simulate_resize(gpui::size(gpui::px(1_400.), gpui::px(500.)));

		let binding = prepare_anchor_binding(&surface, visual);

		visual.update(crate::ui_frame::draw_current_frame);

		let key = scroll::row_key(&row(11));

		surface.update(visual, |s, cx| {
			assert!(s.timeline.marks.is_empty());

			let top = s.timeline.native.viewport.0.borrow().rows[&key].0;

			s.timeline.scroll[&binding.work]
				.set_offset(gpui::point(gpui::px(0.), gpui::px(40. - top)));
			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		let before = surface.update(visual, |s, cx| {
			let before = s.timeline.native.viewport.0.borrow().rows[&key].0
				+ f32::from(s.timeline.scroll[&binding.work].offset().y);

			s.timeline.native.viewport.0.borrow_mut().painted_rows.clear();

			assert!(s.prepend_native_history(
				&binding,
				"older",
				scroll_page((1..4).map(row).collect(), None)
			));

			if wheel_delta != 0. {
				let position = s.timeline.scroll[&binding.work].bounds().center();

				s.scroll_history(
					&gpui::ScrollEvent {
						position,
						delta: gpui::ScrollDelta::Pixels(gpui::point(
							gpui::px(0.),
							gpui::px(wheel_delta),
						)),
						..Default::default()
					},
					None,
					cx,
				);
			}

			cx.notify();

			before + wheel_delta
		});

		for frame in 0..3 {
			visual.update(|window, cx| {
				window.draw(cx).clear(cx);

				let s = surface.read(cx);
				let geometry = s.timeline.native.viewport.0.borrow();
				let painted = geometry.painted_rows[&key]
					.iter()
					.copied()
					.find(|p| (*p - before).abs() >= 1.)
					.unwrap_or(before);

				assert!(
					(painted - before).abs() < 1.,
					"frame {frame} moved visible history from {before} to {painted}"
				);
			});

			visual.run_until_parked();
		}

		surface.read_with(visual, |s, _| {
			let geometry = s.timeline.native.viewport.0.borrow();
			let after =
				geometry.rows[&key].0 + f32::from(s.timeline.scroll[&binding.work].offset().y);

			assert!(
				(after - before).abs() < 1.,
				"row moved from {before} to {after}; offset={:?}, max={:?}, pending={:?}",
				s.timeline.scroll[&binding.work].offset(),
				s.timeline.scroll[&binding.work].max_offset(),
				geometry.pending.as_ref().map(|a| (&a.key, a.viewport_top, a.scheduled))
			);
			assert!(geometry.pending.is_none());
		});
	}

	fn prepare_anchor_binding(
		surface: &gpui::Entity<AgentSurface>,
		visual: &mut gpui::VisualTestContext,
	) -> Binding {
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

			assert!(
				s.timeline.native.replace(
					binding.clone(),
					scroll_page((10..13).map(row).collect(), Some("older"))
				)
			);

			cx.notify();

			binding
		})
	}

	fn scroll_page(
		entries: Vec<decodex_protocol::AgentTimelineEntry>,
		next_cursor: Option<&str>,
	) -> AgentTimelinePage {
		AgentTimelinePage {
			terminal_turns: Default::default(),
			scheduled_followup_turns: Default::default(),
			source_threads: Default::default(),
			thread_id: "thread".into(),
			entries,
			next_cursor: next_cursor.map(str::to_owned),
			weather: Default::default(),
			thread_token_total: None,
			thread_token_breakdown: None,
			thread_metrics: None,
			safety_buffering_turn_id: None,
			observed_activities: Vec::new(),
			active_realtime_session_at_page_start: None,
		}
	}
}
