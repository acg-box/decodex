//! A stationary work signal whose space closes with its opacity after work ends.
use std::{cell::Cell, rc::Rc, time::Instant};

use gpui::{
	App, IntoElement, RenderOnce, Role, SharedString, Window,
	prelude::{
		FluentBuilder as _, InteractiveElement as _, ParentElement as _,
		StatefulInteractiveElement as _, Styled as _,
	},
};

use crate::{
	ui_cloudlet::{Indicator, State},
	ui_loading, ui_motion,
	ui_theme::{
		self, METADATA_GAP, RESPONSE_FOOTER_EXTENT, RESPONSE_FOOTER_HEIGHT, TEXT_MUTED,
		WORK_INDICATOR_SIZE, typography,
	},
};

#[derive(IntoElement)]
pub(crate) struct Working {
	pub key: String,
	pub turn: Option<String>,
	pub activity: State,
	pub completed_turn: Option<String>,
	pub footer_progress: Option<Rc<Cell<f32>>>,
}
impl RenderOnce for Working {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let now = Instant::now();
		let state =
			window.use_keyed_state(SharedString::from(self.key), cx, |_, _| Motion::new(now));
		let reduced = ui_motion::reduced();
		let frame = state.update(cx, |s, _| {
			s.frame(
				self.turn.as_deref(),
				self.activity,
				self.completed_turn.as_deref(),
				now,
				reduced,
			)
		});
		let (moving, elapsed) = (frame.moving, frame.elapsed);
		// Both rows use the same baseline as the metrics gain their share of the space.
		let footer = self.footer_progress.filter(|_| frame.pose == State::Done);
		let progress = footer.as_ref().map_or(0., |progress| progress.get());
		let presence = if footer.is_some() { 1. } else { frame.opacity };
		let opacity = presence * (1. - progress);
		let height = RESPONSE_FOOTER_EXTENT * opacity;
		let pose = if footer.is_some() { frame.action } else { frame.pose };
		let label = if pose == State::Still { frame.action.label() } else { pose.label() };

		if (moving && progress < 1.) || (self.turn.is_some() && !reduced) {
			ui_motion::request_frame(window, cx);
		}

		gpui::div()
			.id("work-status-slot")
			.debug_selector(|| "work-status-slot".into())
			.relative()
			.h(gpui::px(height))
			.flex_none()
			.when(footer.is_none(), |slot| slot.overflow_hidden())
			.when(opacity > 0., |slot| {
				slot.child(
					gpui::div()
						.id("pixel-work-status")
						.debug_selector(|| "pixel-work-status".into())
						.absolute()
						.top(gpui::px(METADATA_GAP - RESPONSE_FOOTER_EXTENT * progress))
						.left_0()
						.role(Role::Status)
						.aria_label(label)
						.flex()
						.items_center()
						.gap(gpui::px(5.))
						.h(gpui::px(RESPONSE_FOOTER_HEIGHT))
						.opacity(opacity)
						.text_size(typography::text_size(12.))
						.line_height(typography::text_size(18.))
						.text_color(ui_theme::rgb(TEXT_MUTED))
						.child(Indicator {
							action: frame.action,
							pose,
							elapsed,
							edge: WORK_INDICATOR_SIZE,
							reduced,
						})
						.child(ui_loading::sweep_label(
							label,
							elapsed,
							reduced || self.turn.is_none() || pose == State::Attention,
						)),
				)
			})
	}
}

#[derive(IntoElement)]
pub(crate) struct Welcome {
	pub key: String,
}
impl RenderOnce for Welcome {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let clock = window.use_keyed_state(
			SharedString::from(format!("welcome-mark-{}", self.key)),
			cx,
			|_, _| Instant::now(),
		);
		let elapsed = clock.read(cx).elapsed().as_secs_f32();
		let reduced = ui_motion::reduced();

		if elapsed < 0.8 && !reduced {
			ui_motion::request_frame(window, cx);
		}

		let progress = if reduced { 1. } else { smooth(elapsed / 0.8) };

		gpui::div()
			.id("welcome-brand-mark")
			.debug_selector(|| "welcome-brand-mark".into())
			.h(gpui::px(76.))
			.flex()
			.items_center()
			.justify_center()
			.opacity(progress)
			.child(Indicator {
				action: State::Idle,
				pose: State::Idle,
				elapsed: elapsed.min(0.8),
				edge: 48.,
				reduced,
			})
	}
}

struct Motion {
	active: bool,
	started: Instant,
	opacity: ui_motion::Tween,
	turn: Option<String>,
	action: State,
	finished: Option<Instant>,
}
impl Motion {
	fn new(now: Instant) -> Self {
		Self {
			active: false,
			started: now,
			opacity: ui_motion::Tween::new(0.),
			turn: None,
			action: State::Working,
			finished: None,
		}
	}

	fn frame(
		&mut self,
		turn: Option<&str>,
		action: State,
		completed: Option<&str>,
		now: Instant,
		reduced: bool,
	) -> Frame {
		if let Some(turn) = turn {
			if self.turn.as_deref() != Some(turn) || self.action != action {
				self.started = now;
			}
			if self.turn.as_deref() != Some(turn) {
				self.turn = Some(turn.into());
			}

			self.action = action;
			self.finished = None;
		} else if let Some(previous) = self.turn.take() {
			self.finished = (!reduced && completed == Some(previous.as_str())).then_some(now);

			if self.finished.is_some() {
				self.started = now;
			}
		}

		let celebrating =
			self.finished.is_some_and(|at| now.duration_since(at).as_secs_f32() < 2.2);
		let (opacity, moving, elapsed) = self.sample(turn.is_some() || celebrating, now);

		Frame {
			opacity,
			moving: moving || celebrating,
			elapsed,
			action: self.action,
			pose: if self.finished.is_some() {
				State::Done
			} else if turn.is_none() {
				State::Still
			} else {
				self.action
			},
		}
	}

	fn sample(&mut self, active: bool, now: Instant) -> (f32, bool, f32) {
		if active && !self.active {
			self.started = now;
		}

		self.active = active;

		self.opacity.target(if active { 1. } else { 0. }, now);

		(
			self.opacity.sample(now),
			self.opacity.moving(now),
			now.duration_since(self.started).as_secs_f32(),
		)
	}
}

struct Frame {
	opacity: f32,
	moving: bool,
	elapsed: f32,
	action: State,
	pose: State,
}
fn smooth(value: f32) -> f32 {
	let t = value.clamp(0., 1.);

	t * t * (3. - 2. * t)
}

#[cfg(test)]
mod tests {
	use std::{thread, time::Duration};

	use crate::ui_working::{Instant, IntoElement, Motion, Window, Working};

	struct Signal(bool);
	impl gpui::Render for Signal {
		fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
			Working {
				key: "test-work".into(),
				turn: self.0.then(|| "turn".into()),
				activity: super::State::Working,
				completed_turn: None,
				footer_progress: None,
			}
		}
	}

	#[test]
	fn only_the_exact_successful_turn_celebrates_once_and_keeps_its_prop() {
		let now = Instant::now();
		let mut motion = Motion::new(now);

		motion.frame(Some("current"), super::State::Writing, None, now, false);

		let done = now + Duration::from_secs(1);
		let frame = motion.frame(None, super::State::Working, Some("current"), done, false);

		assert_eq!(frame.pose, super::State::Done);
		assert_eq!(frame.action, super::State::Writing);

		motion.frame(
			None,
			super::State::Working,
			Some("current"),
			done + Duration::from_millis(2_200),
			false,
		);

		let settled = motion.frame(
			None,
			super::State::Working,
			Some("current"),
			done + Duration::from_millis(2_500),
			false,
		);

		assert_eq!(settled.opacity, 0.);
		assert!(!settled.moving);

		let next = motion.frame(
			Some("next"),
			super::State::Reading,
			Some("current"),
			done + Duration::from_secs(3),
			false,
		);

		assert_eq!(next.pose, super::State::Reading);
	}

	#[test]
	fn interruption_or_an_old_completion_does_not_play_a_success_pose() {
		let now = Instant::now();

		for completed in [None, Some("old")] {
			let mut motion = Motion::new(now);

			motion.frame(Some("current"), super::State::Writing, None, now, false);

			let frame = motion.frame(
				None,
				super::State::Working,
				completed,
				now + Duration::from_secs(1),
				false,
			);

			assert_eq!(frame.pose, super::State::Still);
			assert!(motion.finished.is_none());
		}
	}

	#[test]
	fn appearance_and_disappearance_share_one_continuous_fade() {
		let now = Instant::now();
		let mut motion = Motion::new(now);

		assert_eq!(motion.sample(false, now).0, 0.);
		assert_eq!(motion.sample(true, now).0, 0.);

		let half = now + Duration::from_millis(100);
		let opacity = motion.sample(true, half).0;

		assert!(opacity > 0. && opacity < 1.);
		assert_eq!(motion.sample(false, half).0, opacity, "an interrupted entrance must not jump");
		assert_eq!(motion.sample(false, now + Duration::from_millis(300)).0, 0.);
	}

	#[gpui::test]
	fn finished_work_releases_its_slot(cx: &mut gpui::TestAppContext) {
		let (signal, visual) = cx.add_window_view(|_, _| Signal(false));

		for (active, height) in
			[(false, 0.), (true, crate::ui_theme::RESPONSE_FOOTER_EXTENT), (false, 0.)]
		{
			signal.update(visual, |s, cx| {
				s.0 = active;

				cx.notify();
			});

			visual.update(crate::ui_frame::draw_current_frame);

			thread::sleep(Duration::from_millis(220));

			visual.update(crate::ui_frame::draw_current_frame);

			assert_eq!(
				visual.debug_bounds("work-status-slot").unwrap().size.height,
				gpui::px(height)
			);
		}
	}
}
