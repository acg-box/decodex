//! Compact feedback for a first read. Refreshes with retained content stay quiet.
use std::{
	cell::RefCell,
	f32::consts::TAU,
	rc::Rc,
	time::{Duration, Instant},
};

use gpui::{
	self, AnyElement, App, DecorationRun, Div, IntoElement, LineLayout, Pixels, RenderOnce, Role,
	ScrollHandle, SharedString, Stateful, Svg, TextAlign, Transformation, Window,
	prelude::{
		FluentBuilder as _, InteractiveElement as _, ParentElement as _,
		StatefulInteractiveElement as _, Styled as _,
	},
};
use unicode_segmentation::UnicodeSegmentation as _;

use crate::{
	ui_cloudlet::{Indicator, State},
	ui_motion,
	ui_theme::{self, INFO, PROCESS_ICON_SIZE, TEXT, TEXT_MUTED, typography},
};

const LOADING_FADE_DELAY: Duration = Duration::from_millis(120);
const HISTORY_FEEDBACK_DELAY: Duration = Duration::from_millis(250);
const HISTORY_FEEDBACK_FADE: f32 = 0.12;
const HISTORY_HANDOFF: f32 = 0.16;

/// One clock for the first workspace reveal, including the native composer window.
#[derive(Default)]
pub(crate) enum WorkspaceArrival {
	#[default]
	Initial,
	Waiting(Instant),
	Revealing(Instant),
	Ready,
}
impl WorkspaceArrival {
	pub(crate) fn observe(&mut self, ready: bool) {
		self.observe_at(ready, Instant::now());
	}

	fn observe_at(&mut self, ready: bool, now: Instant) {
		match (&*self, ready) {
			(Self::Waiting(_), false) | (Self::Revealing(_) | Self::Ready, true) => {},
			(_, false) => *self = Self::Waiting(now),
			(Self::Waiting(since), true) if now.duration_since(*since) >= LOADING_FADE_DELAY =>
				*self = Self::Revealing(now),
			(_, true) => *self = Self::Ready,
		}
	}

	pub(crate) fn progress(&self, delay: f32) -> f32 {
		self.progress_at(Instant::now(), delay, ui_motion::reduced())
	}

	fn progress_at(&self, now: Instant, delay: f32, reduced: bool) -> f32 {
		match self {
			Self::Initial | Self::Waiting(_) => 0.,
			Self::Ready => 1.,
			Self::Revealing(_) if reduced => 1.,
			Self::Revealing(started) => {
				let t = ((now.saturating_duration_since(*started).as_secs_f32() - delay)
					/ HISTORY_HANDOFF)
					.clamp(0., 1.);

				t * t * (3. - 2. * t)
			},
		}
	}
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Presentation {
	Inline,
	Execution,
	Conversation,
	Workspace,
	Pagination,
}

#[derive(IntoElement)]
pub(crate) struct Loading {
	label: &'static str,
	presentation: Presentation,
}
impl RenderOnce for Loading {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let clock = window.use_keyed_state(
			SharedString::from(format!("loading-{}", self.label)),
			cx,
			|_, _| Instant::now(),
		);
		let elapsed = clock.read(cx).elapsed().as_secs_f32();
		let reduced = ui_motion::reduced();

		if !reduced {
			ui_motion::request_frame(window, cx);
		}

		indicator(self.label, self.presentation, elapsed, reduced).opacity(
			if reduced || self.presentation == Presentation::Execution {
				1.
			} else {
				((elapsed - LOADING_FADE_DELAY.as_secs_f32()) / 0.12).clamp(0., 1.)
			},
		)
	}
}

/// First-load placeholder that reserves the reading surface, not a toolbar row.
#[derive(IntoElement)]
pub(crate) struct ConversationLoading {
	label: &'static str,
}
impl RenderOnce for ConversationLoading {
	fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
		// The history shape is unknown until read. Do not invent bubbles or text lengths.
		gpui::div()
			.id(SharedString::from(format!("conversation-loading-surface-{}", self.label)))
			.size_full()
			.flex()
			.items_center()
			.justify_center()
			.child(Loading { label: self.label, presentation: Presentation::Conversation })
	}
}

/// Keep mounted across page requests so brief completions do not restart the indicator.
#[derive(IntoElement)]
pub(crate) struct PaginationLoading {
	active: bool,
}
impl RenderOnce for PaginationLoading {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let state =
			window.use_keyed_state("pagination-loading", cx, |_, _| PaginationPresence::default());
		let reduced = ui_motion::reduced();
		let now = Instant::now();
		let (opacity, elapsed) = state.update(cx, |s, _| {
			(s.opacity(self.active, now), now.duration_since(s.started).as_secs_f32())
		});

		if (self.active && (!reduced || opacity == 0.)) || (!self.active && opacity > 0.) {
			ui_motion::request_frame(window, cx);
		}

		gpui::div().when(opacity > 0., |row| {
			row.child(
				indicator("Loading earlier history", Presentation::Pagination, elapsed, reduced)
					.opacity(opacity),
			)
		})
	}
}

/// Fade each new load. Refreshes that retain ready content do not replay it.
#[derive(IntoElement)]
pub(crate) struct Content {
	key: SharedString,
	ready: bool,
	child: AnyElement,
	layout: Option<HistoryLayout>,
	arrival: Option<ContentArrival>,
}
impl Content {
	pub(crate) fn with_arrival(mut self, arrival: ContentArrival) -> Self {
		self.arrival = Some(arrival);

		self
	}
}

impl RenderOnce for Content {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let state = self.arrival.unwrap_or_else(|| {
			window
				.use_keyed_state(
					SharedString::from(format!("load-arrival-{}", self.key)),
					cx,
					|_, _| ContentArrival::default(),
				)
				.read(cx)
				.clone()
		});
		let settled = self.layout.as_ref().is_none_or(|layout| layout.settled);
		let history = self.layout.is_some();
		let reduced = ui_motion::reduced();
		let (opacity, feedback) = {
			let mut s = state.0.borrow_mut();

			if !self.ready {
				s.viewport_measured = false;
			}

			if let Some(layout) = &self.layout {
				// GPUI resolves the scroll anchor before paint. An older cursor needs one
				// layout to determine whether another page is necessary to fill the viewport.
				let settled = settled && (!layout.may_prepend || s.viewport_measured);
				let frame = s.history_frame(self.ready, settled, Instant::now(), reduced);

				(frame.content, Some(frame))
			} else {
				(s.progress(self.ready, Instant::now(), reduced), None)
			}
		};

		if history && self.ready && opacity >= 0.5 {
			crate::startup_once!("history-revealed");
		}
		if feedback.as_ref().is_some_and(|f| {
			(f.pending && (!reduced || f.feedback == 0.)) || (!f.pending && f.content < 1.)
		}) || (!history && opacity < 1. && settled)
		{
			ui_motion::request_frame(window, cx);
		}

		let mut body =
			gpui::div().w_full().min_w_0().flex_none().opacity(opacity).child(self.child);

		if self.ready
			&& self.layout.as_ref().is_some_and(|layout| layout.may_prepend)
			&& !state.0.borrow().viewport_measured
		{
			body = body.on_children_prepainted(move |_, window, _| {
				state.0.borrow_mut().viewport_measured = true;

				// This one layout notification also reveals background windows with motion paused.
				window.request_animation_frame();
			});
		}

		if let (Some(feedback), Some(layout)) = (feedback, self.layout) {
			gpui::div().relative().w_full().min_w_0().flex_none().child(body).when(
				feedback.feedback > 0.,
				|d| {
					d.child(
						gpui::div()
							.absolute()
							.top_0()
							.left_0()
							.right_0()
							.flex()
							.justify_center()
							.child(ui_motion::center_in_reading_area(
								layout.scroll,
								layout.bottom_inset,
								indicator(
									"Loading conversation",
									Presentation::Conversation,
									feedback.elapsed,
									reduced,
								)
								.opacity(feedback.feedback),
							)),
					)
				},
			)
		} else {
			body
		}
	}
}

/// Keep a conversation's reveal clock with its cached history across navigation.
#[derive(Clone, Default)]
pub(crate) struct ContentArrival(Rc<RefCell<Arrival>>);

/// Lay the whole word out as a single font run. The moving light only supplies
/// paint decorations, so kerning, glyph origins and the measured width stay fixed.
#[derive(IntoElement)]
pub(crate) struct SweepLabel {
	label: &'static str,
	elapsed: f32,
	reduced: bool,
}
impl RenderOnce for SweepLabel {
	fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
		let style = window.text_style();
		let line = window.text_system().shape_line(
			self.label.into(),
			style.font_size.to_pixels(window.rem_size()),
			&[style.to_run(self.label.len())],
			None,
		);
		let height = style.line_height_in_pixels(window.rem_size());
		let width = line.width;
		let base = ui_theme::rgb(TEXT_MUTED);
		let lit = ui_theme::rgb(TEXT);

		gpui::canvas(
			|_, _, _| (),
			move |bounds, _, window, cx| {
				let Some(sweep) = sweep_center(self.elapsed, self.reduced) else {
					let _ = line.paint(bounds.origin, height, TextAlign::Left, None, window, cx);

					return;
				};
				let decorations: Vec<_> = self
					.label
					.grapheme_indices(true)
					.map(|(start, grapheme)| {
						let end = start + grapheme.len();
						let center = (line.x_for_index(start) + line.x_for_index(end)) * 0.5;
						let light = (1. - (center / width - sweep).abs() / 0.26).clamp(0., 1.);

						DecorationRun {
							len: grapheme.len() as u32,
							color: base.blend(lit.opacity(light * 0.9)).into(),
							background_color: None,
							underline: None,
							strikethrough: None,
						}
					})
					.collect();
				let _ = LineLayout::paint(
					&line,
					bounds.origin,
					height,
					TextAlign::Left,
					None,
					&decorations,
					window,
					cx,
				);
			},
		)
		.w(width)
		.h(height)
		.flex_none()
	}
}

struct HistoryLayout {
	settled: bool,
	may_prepend: bool,
	scroll: ScrollHandle,
	bottom_inset: Pixels,
}

struct PaginationPresence {
	active: bool,
	started: Instant,
	fade: ui_motion::Tween,
}
impl PaginationPresence {
	fn opacity(&mut self, active: bool, now: Instant) -> f32 {
		if active && !self.active && self.fade.sample(now) == 0. {
			self.started = now;
		}

		self.active = active;

		let visible = active && now.duration_since(self.started).as_millis() >= 250;

		self.fade.target(if visible { 1. } else { 0. }, now);

		self.fade.sample(now)
	}
}

impl Default for PaginationPresence {
	fn default() -> Self {
		Self { active: false, started: Instant::now(), fade: ui_motion::Tween::new(0.) }
	}
}

#[derive(Default)]
struct Arrival {
	viewport_measured: bool,
	started: Option<Instant>,
	pending_since: Option<Instant>,
	loader_at_reveal: f32,
}
impl Arrival {
	fn progress(&mut self, ready: bool, now: Instant, reduced: bool) -> f32 {
		if !ready {
			// Retained refreshes stay ready; a cleared surface starts a new arrival.
			self.started = None;

			return 1.;
		}

		let started = *self.started.get_or_insert(now);

		if reduced {
			return 1.;
		}

		let t = (now.saturating_duration_since(started).as_secs_f32() / 0.32).clamp(0., 1.);

		t * t * (3. - 2. * t)
	}

	fn feedback(&self, now: Instant, reduced: bool) -> f32 {
		let Some(since) = self.pending_since else { return 0. };
		let elapsed = now.saturating_duration_since(since);

		if elapsed < HISTORY_FEEDBACK_DELAY {
			return 0.;
		}
		if reduced {
			return 1.;
		}

		let t = ((elapsed - HISTORY_FEEDBACK_DELAY).as_secs_f32() / HISTORY_FEEDBACK_FADE).min(1.);

		t * t * (3. - 2. * t)
	}

	/// Fast reads reveal immediately once layout settles. A visible loader and
	/// incoming content share one handoff; content never waits for a minimum dwell.
	fn history_frame(
		&mut self,
		ready: bool,
		settled: bool,
		now: Instant,
		reduced: bool,
	) -> HistoryFrame {
		if !ready && self.started.take().is_some() {
			self.pending_since = None;
			self.loader_at_reveal = 0.;
		}

		let pending = !ready || (self.started.is_none() && !settled);

		if pending {
			let since = *self.pending_since.get_or_insert(now);

			self.loader_at_reveal = self.feedback(now, reduced);

			return HistoryFrame {
				content: 0.,
				feedback: self.loader_at_reveal,
				elapsed: now.saturating_duration_since(since).as_secs_f32(),
				pending: true,
			};
		}

		// Use what was actually shown, not a delayed frame's theoretical opacity.
		let started = *self.started.get_or_insert(now);
		let t = if reduced || self.loader_at_reveal == 0. {
			1.
		} else {
			(now.saturating_duration_since(started).as_secs_f32() / HISTORY_HANDOFF).min(1.)
		};
		let feedback = self.loader_at_reveal * (1. - t * t * (3. - 2. * t));

		HistoryFrame {
			content: 1. - feedback,
			feedback,
			elapsed: self
				.pending_since
				.map_or(0., |since| now.saturating_duration_since(since).as_secs_f32()),
			pending: false,
		}
	}
}

struct HistoryFrame {
	content: f32,
	feedback: f32,
	elapsed: f32,
	pending: bool,
}

pub(crate) fn loading(label: &'static str) -> Loading {
	Loading { label, presentation: Presentation::Inline }
}

/// A small progress arc for execution rows, using the shared loading clock and motion policy.
pub(crate) fn execution() -> Loading {
	Loading { label: "Executing", presentation: Presentation::Execution }
}

pub(crate) fn progress(label: &'static str) -> Loading {
	Loading { label, presentation: Presentation::Execution }
}

pub(crate) fn pagination(active: bool) -> PaginationLoading {
	PaginationLoading { active }
}

pub(crate) fn conversation(label: &'static str) -> ConversationLoading {
	ConversationLoading { label }
}

/// Quiet full-workspace feedback; the status remains available to assistive technology.
pub(crate) fn workspace() -> Loading {
	Loading { label: "Opening workspace", presentation: Presentation::Workspace }
}

pub(crate) fn content(
	key: impl Into<SharedString>,
	ready: bool,
	child: impl IntoElement,
) -> Content {
	Content { key: key.into(), ready, child: child.into_any_element(), layout: None, arrival: None }
}

/// Lay out the initial history and restore its scroll anchor before revealing it.
pub(crate) fn history(
	key: impl Into<SharedString>,
	ready: bool,
	settled: bool,
	may_prepend: bool,
	scroll: ScrollHandle,
	bottom_inset: Pixels,
	child: impl IntoElement,
) -> Content {
	Content {
		key: key.into(),
		ready,
		child: child.into_any_element(),
		layout: Some(HistoryLayout { settled, may_prepend, scroll, bottom_inset }),
		arrival: None,
	}
}

pub(crate) fn sweep_label(label: &'static str, elapsed: f32, reduced: bool) -> SweepLabel {
	SweepLabel { label, elapsed, reduced }
}

fn sweep_center(elapsed: f32, reduced: bool) -> Option<f32> {
	if reduced || elapsed < 0.7 {
		return None;
	}

	let phase = (elapsed - 0.7).rem_euclid(3.2);

	(phase <= 1.15).then(|| phase / 1.15 * 1.5 - 0.25)
}

fn progress_arc(edge: f32, elapsed: f32, reduced: bool) -> Svg {
	let angle = if reduced { 0. } else { elapsed * TAU / 0.9 };

	gpui::svg()
		.data(br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M8 2.5a5.5 5.5 0 1 1-5.5 5.5" fill="none" stroke="white" stroke-width="1.6" stroke-linecap="round"/></svg>"#)
		.size(gpui::px(edge))
		.flex_none()
		.text_color(ui_theme::rgb(INFO))
		.with_transformation(Transformation::rotate(gpui::radians(angle)))
}

fn indicator(
	label: &'static str,
	presentation: Presentation,
	elapsed: f32,
	reduced: bool,
) -> Stateful<Div> {
	if presentation == Presentation::Execution {
		return gpui::div()
			.id("execution-progress")
			.role(Role::Status)
			.aria_label(label)
			.size(gpui::px(PROCESS_ICON_SIZE))
			.child(progress_arc(PROCESS_ICON_SIZE, elapsed, reduced));
	}

	let edge = match presentation {
		Presentation::Workspace => 48.,
		Presentation::Conversation => 32.,
		_ => 16.,
	};

	gpui::div()
		.id(SharedString::from(format!("loading-row-{label}")))
		.role(Role::Status)
		.aria_label(if label.is_empty() { "Loading" } else { label })
		.debug_selector(move || format!("loading-feedback-{label}"))
		.min_h(gpui::px(24.))
		.flex_none()
		.flex()
		.when(presentation == Presentation::Workspace, |row| row.flex_col())
		.items_center()
		.gap(gpui::px(8.))
		.text_size(typography::text_size(11.))
		.text_color(ui_theme::rgb(TEXT_MUTED))
		.child(if matches!(presentation, Presentation::Workspace | Presentation::Conversation) {
			let cloud =
				Indicator { action: State::Opening, pose: State::Opening, elapsed, edge, reduced };

			gpui::div()
				.flex()
				.when(presentation == Presentation::Conversation, |slot| {
					// Align the painted cloud body with the text inside its 32-point canvas.
					slot.relative().top(gpui::px(2.))
				})
				.child(cloud)
				.into_any_element()
		} else {
			progress_arc(edge, elapsed, reduced).into_any_element()
		})
		.when(presentation != Presentation::Pagination && !label.is_empty(), |row| {
			row.child(sweep_label(label, elapsed, reduced))
		})
}

#[cfg(test)]
mod tests {

	use gpui::{
		IntoElement, Render,
		prelude::{
			InteractiveElement as _, ParentElement as _, StatefulInteractiveElement as _,
			Styled as _,
		},
	};

	use crate::{
		ui_frame,
		ui_loading::{
			self, Arrival, ContentArrival, Duration, Instant, PaginationPresence, WorkspaceArrival,
			gpui,
		},
	};

	#[test]
	fn shimmer_waits_sweeps_and_stays_static_with_reduced_motion() {
		assert_eq!(super::sweep_center(0.5, false), None);
		assert!((super::sweep_center(1.275, false).unwrap() - 0.5).abs() < 0.001);
		assert_eq!(super::sweep_center(2.1, false), None);

		for i in 0..50 {
			assert_eq!(super::sweep_center(i as f32 / 10., true), None);
		}
	}

	#[test]
	fn fast_history_reads_never_flash_feedback_or_wait_for_an_arrival_animation() {
		let start = Instant::now();
		let mut state = Arrival::default();
		let waiting = state.history_frame(false, false, start, false);

		assert_eq!((waiting.content, waiting.feedback), (0., 0.));

		let ready = state.history_frame(true, true, start + Duration::from_millis(180), false);

		assert_eq!((ready.content, ready.feedback), (1., 0.));

		let cached = state.history_frame(true, false, start + Duration::from_secs(1), false);

		assert_eq!(
			(cached.content, cached.feedback),
			(1., 0.),
			"cached history does not replay loading after navigation"
		);

		let mut delayed_frame = Arrival::default();

		delayed_frame.history_frame(false, false, start, false);

		let ready = delayed_frame.history_frame(true, true, start + Duration::from_secs(1), false);

		assert_eq!(
			(ready.content, ready.feedback),
			(1., 0.),
			"a late frame must not introduce feedback that was never shown"
		);
	}

	#[test]
	fn slow_history_crossfades_without_holding_back_the_result() {
		let start = Instant::now();
		let at = |ms| start + Duration::from_millis(ms);
		let mut state = Arrival::default();

		state.history_frame(false, false, start, false);

		assert_eq!(state.history_frame(false, false, at(249), false).feedback, 0.);
		assert_eq!(state.history_frame(false, false, at(370), false).feedback, 1.);

		let ready = state.history_frame(true, true, at(400), false);

		assert_eq!((ready.content, ready.feedback), (0., 1.));

		let during = state.history_frame(true, true, at(480), false);

		assert!((during.content - 0.5).abs() < 0.001);
		assert!((during.content + during.feedback - 1.).abs() < 0.001);

		let done = state.history_frame(true, true, at(560), false);

		assert_eq!((done.content, done.feedback), (1., 0.));

		let next = state.history_frame(false, false, at(600), false);

		assert_eq!((next.content, next.feedback), (0., 0.), "new reads get their own delay");
	}

	#[test]
	fn feedback_cannot_flash_off_at_the_delay_boundary_and_reduced_motion_stays_delayed() {
		let start = Instant::now();
		let at = |ms| start + Duration::from_millis(ms);
		let mut state = Arrival::default();

		state.history_frame(false, false, start, false);

		let opening = state.history_frame(false, false, at(280), false).feedback;
		let ready = state.history_frame(true, true, at(280), false);

		assert_eq!(ready.feedback, opening, "the handoff starts at the displayed opacity");
		assert_eq!(ready.content, 1. - opening);

		let during = state.history_frame(true, true, at(300), false);

		assert!(during.feedback < opening && during.feedback > 0. && during.content > 0.);

		let mut reduced = Arrival::default();

		assert_eq!(reduced.history_frame(false, false, start, true).feedback, 0.);
		assert_eq!(reduced.history_frame(false, false, at(249), true).feedback, 0.);
		assert_eq!(reduced.history_frame(false, false, at(250), true).feedback, 1.);
		assert_eq!(reduced.history_frame(true, true, at(251), true).content, 1.);
	}

	#[test]
	fn pagination_feedback_ignores_fast_reads_and_stays_continuous_between_pages() {
		let start = Instant::now();
		let at = |ms| start + std::time::Duration::from_millis(ms);
		let mut state = PaginationPresence::default();

		assert_eq!(state.opacity(true, at(0)), 0.);
		assert_eq!(state.opacity(false, at(100)), 0., "fast reads stay invisible");
		assert_eq!(state.opacity(true, at(110)), 0.);
		assert_eq!(state.opacity(true, at(350)), 0.);
		assert_eq!(state.opacity(true, at(360)), 0., "fade starts after the delay");
		assert_eq!(state.opacity(true, at(560)), 1.);
		assert_eq!(state.opacity(false, at(570)), 1.);

		let closing = state.opacity(false, at(660));

		assert!(closing > 0. && closing < 1., "completion fades instead of blinking off");
		assert_eq!(state.opacity(true, at(660)), closing, "resuming must preserve current opacity");
		assert_eq!(state.opacity(true, at(860)), 1.);
		assert_eq!(state.opacity(false, at(870)), 1.);
		assert_eq!(state.opacity(false, at(1_100)), 0.);
		assert_eq!(state.opacity(true, at(1_110)), 0., "a later read gets a new delay");
	}

	#[test]
	fn workspace_regions_reveal_in_place_and_refresh_does_not_restart_them() {
		let mut arrival = WorkspaceArrival::default();
		let start = Instant::now();
		let at = |ms| start + Duration::from_millis(ms);

		assert_eq!(arrival.progress_at(start, 0., false), 0.);

		arrival.observe_at(true, start);

		assert_eq!(arrival.progress_at(start, 0.04, false), 1., "already available");

		arrival.observe_at(false, at(10));
		arrival.observe_at(true, at(100));

		assert_eq!(arrival.progress_at(at(100), 0.04, false), 1., "loader was still hidden");

		arrival.observe_at(false, at(200));
		arrival.observe_at(false, at(400));
		arrival.observe_at(true, at(500));

		let sidebar = arrival.progress_at(at(590), 0., false);
		let chat = arrival.progress_at(at(590), 0.04, false);

		assert!(chat > 0. && chat < sidebar && sidebar < 1.);
		assert_eq!(arrival.progress_at(at(500), 0.04, true), 1.);

		arrival.observe_at(true, at(680));

		assert_eq!(arrival.progress_at(at(701), 0.04, false), 1., "refresh keeps the reveal clock");

		arrival.observe_at(false, at(710));

		assert_eq!(arrival.progress_at(at(710), 0., false), 0.);
	}
	#[test]
	fn initial_history_waits_for_pagination_or_an_unresolved_anchor() {
		let now = Instant::now();
		let mut state = Arrival::default();

		assert_eq!(state.history_frame(true, false, now, false).content, 0.);
		assert_eq!(state.history_frame(true, true, now, false).content, 1.);
		assert_eq!(state.history_frame(true, false, now, false).content, 1.);
	}

	#[gpui::test]
	fn first_history_paint_resolves_the_bottom_before_revealing_complete_pages(
		cx: &mut gpui::TestAppContext,
	) {
		struct Page {
			height: f32,
			ready: bool,
			may_prepend: bool,
			scroll: gpui::ScrollHandle,
			arrival: ContentArrival,
		}

		impl Render for Page {
			fn render(
				&mut self,
				_: &mut gpui::Window,
				_: &mut gpui::Context<Self>,
			) -> impl IntoElement {
				gpui::div()
					.id("viewport")
					.h(gpui::px(240.))
					.overflow_y_scroll()
					.track_scroll(&self.scroll)
					.child(
						ui_loading::history(
							"history",
							self.ready,
							true,
							self.may_prepend,
							self.scroll.clone(),
							gpui::px(0.),
							gpui::div().h(gpui::px(if self.ready { self.height } else { 0. })),
						)
						.with_arrival(self.arrival.clone()),
					)
			}
		}

		for (height, may_prepend) in [(60., false), (900., false), (900., true)] {
			let scroll = gpui::ScrollHandle::new();
			let arrival = ContentArrival::default();
			let (page, visual) = cx.add_window_view(|_, _| Page {
				height,
				ready: false,
				may_prepend,
				scroll: scroll.clone(),
				arrival: arrival.clone(),
			});

			visual.update(|window, cx| {
				page.update(cx, |page, cx| {
					page.ready = true;

					page.scroll.scroll_to_bottom();
					cx.notify();
				});

				window.refresh();

				ui_frame::draw_current_frame(window, cx);

				assert_eq!(scroll.offset().y, -scroll.max_offset().y);
				assert_eq!(scroll.max_offset().y > gpui::px(0.), height > 240.);
				assert_eq!(arrival.0.borrow().started.is_some(), !may_prepend);
			});

			if may_prepend {
				assert!(arrival.0.borrow().viewport_measured);

				visual.update(crate::ui_frame::draw_frame);

				assert!(arrival.0.borrow().started.is_some());
			}
		}
	}
	#[test]
	fn retained_content_stays_visible_but_an_explicit_reload_replays_arrival() {
		let now = Instant::now();
		let mut state = Arrival::default();

		assert_eq!(state.progress(false, now, false), 1.);
		assert_eq!(state.progress(true, now, false), 0.);

		let halfway = now + std::time::Duration::from_millis(160);

		assert!((state.progress(true, halfway, false) - 0.5).abs() < 0.001);

		let done = now + std::time::Duration::from_millis(320);

		assert_eq!(state.progress(true, done, false), 1.);
		assert_eq!(state.progress(false, done, false), 1.);
		assert_eq!(state.progress(true, done, false), 0.);
		assert!(
			(state.progress(true, done + std::time::Duration::from_millis(160), false) - 0.5).abs()
				< 0.001
		);
		assert_eq!(Arrival::default().progress(true, now, true), 1.);
	}

	#[test]
	fn cached_history_keeps_its_reveal_clock_when_the_view_is_recreated() {
		let arrival = ContentArrival::default();
		let now = Instant::now();
		let first = ui_loading::history(
			"thread",
			true,
			true,
			false,
			Default::default(),
			gpui::px(0.),
			gpui::div(),
		)
		.with_arrival(arrival.clone());

		assert_eq!(
			first
				.arrival
				.as_ref()
				.unwrap()
				.0
				.borrow_mut()
				.history_frame(true, true, now, false)
				.content,
			1.
		);

		drop(first);

		let reopened = ui_loading::history(
			"thread",
			true,
			true,
			false,
			Default::default(),
			gpui::px(0.),
			gpui::div(),
		)
		.with_arrival(arrival);

		assert_eq!(
			reopened
				.arrival
				.as_ref()
				.unwrap()
				.0
				.borrow_mut()
				.history_frame(true, true, now + std::time::Duration::from_secs(1), false,)
				.content,
			1.,
		);
	}
}
