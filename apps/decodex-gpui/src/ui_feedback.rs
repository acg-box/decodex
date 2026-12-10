//! Feedback is placed by scope, not by severity.
//!
//! - A field or operation error stays beside the affected control.
//! - Conversation errors and recovery actions share one band above the composer. A send restriction
//!   disables the editor; neither errors nor quotes occupy its toolbar. Archive status and its
//!   restore action occupy the disabled composer without an additional notice above it.
//! - A message receipt stays with its message; it never becomes a global notification.
//! - App-wide connection, account and background notices belong to the notification center.
//! - Read-only notices pair a short state with one plain sentence about its effect or next action.
//!   Keep the explanation beside the state when it fits, and let it wrap before the trailing
//!   action.
//! - Centered empty states are reserved for a surface with no usable content. Modal alerts are
//!   reserved for decisions that must precede an explicit action.
//!
//! Text and actions are left aligned within the owning content column. A locked composer centers
//! its status and keeps the saved draft out of the error presentation. Conversation feedback
//! uses the page surface without an enclosing card or shadow. Tone supplements an icon and
//! explicit wording; it does not determine placement, focus or automatic dismissal. A blocking
//! status remains until its cause is resolved, and never discards the user's saved draft.
//!
//! Use concise, complete wording that explains the state, effect and required action.
//! Explain unfamiliar controls and scope beside the control. Remove repeated labels and
//! boilerplate, while retaining consequences, costs, defaults and recovery steps.
use crate::{ui_motion::HoverHint as _, ui_theme::typography};
use std::{
	ops::Deref,
	time::{Duration, Instant},
};

use gpui::{
	self, AnyElement, App, Div, ElementId, FontWeight, InteractiveElement as _, IntoElement,
	ParentElement as _, RenderOnce, Role, SharedString, Stateful, StatefulInteractiveElement as _,
	Styled as _, Window, prelude::FluentBuilder as _,
};

use crate::{
	ui_loading,
	ui_motion::{self, Tween},
	ui_theme::{
		self, CONVERSATION_INSET, CONVERSATION_WIDTH, ERROR, INFO, SUCCESS, TEXT, TEXT_MUTED,
		WARNING,
	},
};

const NOTICE_TEXT_SIZE: f32 = 12.;
const NOTICE_LINE_HEIGHT: f32 = 18.;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Tone {
	#[default]
	Neutral,
	Info,
	Success,
	Warning,
	Error,
}
impl Tone {
	pub(crate) fn color(self) -> u32 {
		match self {
			Self::Neutral => TEXT_MUTED,
			Self::Info => INFO,
			Self::Success => SUCCESS,
			Self::Warning => WARNING,
			Self::Error => ERROR,
		}
	}

	pub(crate) fn label(self) -> &'static str {
		match self {
			Self::Neutral => "Status",
			Self::Info => "Information",
			Self::Success => "Success",
			Self::Warning => "Attention",
			Self::Error => "Error",
		}
	}

	pub(crate) fn icon(self) -> impl IntoElement {
		let data: &'static [u8] = match self {
			Self::Neutral | Self::Info => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><g fill="none" stroke="white" stroke-width="1.3" stroke-linecap="round"><circle cx="8" cy="8" r="6"/><path d="M8 7v4M8 4.7v.1"/></g></svg>"#,
			Self::Success => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><g fill="none" stroke="white" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round"><circle cx="8" cy="8" r="6"/><path d="m5 8 2 2 4-4"/></g></svg>"#,
			Self::Warning => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><g fill="none" stroke="white" stroke-width="1.3" stroke-linecap="round"><circle cx="8" cy="8" r="6"/><path d="M8 4.7v4M8 11v.1"/></g></svg>"#,
			Self::Error => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><g fill="none" stroke="white" stroke-width="1.3" stroke-linecap="round"><circle cx="8" cy="8" r="6"/><path d="m6 6 4 4M10 6l-4 4"/></g></svg>"#,
		};

		gpui::svg()
			.data(data)
			.size(gpui::px(14.))
			.flex_none()
			.text_color(ui_theme::rgb(self.color()))
	}
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct Feedback {
	pub message: String,
	pub tone: Tone,
	busy: bool,
}
impl Feedback {
	pub(crate) fn neutral(message: impl Into<String>) -> Self {
		Self { message: message.into(), ..Self::default() }
	}

	pub(crate) fn loading(message: impl Into<String>) -> Self {
		Self { message: message.into(), tone: Tone::Info, busy: true }
	}

	pub(crate) fn info(message: impl Into<String>) -> Self {
		Self { message: message.into(), tone: Tone::Info, ..Self::default() }
	}

	pub(crate) fn success(message: impl Into<String>) -> Self {
		Self { message: message.into(), tone: Tone::Success, ..Self::default() }
	}

	pub(crate) fn warning(message: impl Into<String>) -> Self {
		Self { message: message.into(), tone: Tone::Warning, ..Self::default() }
	}

	pub(crate) fn error(message: impl Into<String>) -> Self {
		Self { message: message.into(), tone: Tone::Error, ..Self::default() }
	}

	pub(crate) fn icon(&self) -> AnyElement {
		if self.busy {
			ui_loading::loading("").into_any_element()
		} else {
			self.tone.icon().into_any_element()
		}
	}

	pub(crate) fn clear(&mut self) {
		*self = Self::default();
	}
}

impl Deref for Feedback {
	type Target = str;

	fn deref(&self) -> &str {
		&self.message
	}
}

/// One mounted slot owns entry, replacement and exit; empty feedback still renders the slot.
#[derive(IntoElement)]
pub(crate) struct Notice {
	id: ElementId,
	scope: SharedString,
	feedback: Option<Feedback>,
	action: Option<AnyElement>,
	loading_delay: Duration,
	inline: bool,
}
impl Notice {
	pub(crate) fn action(mut self, action: Option<AnyElement>) -> Self {
		self.action = action;

		self
	}

	pub(crate) fn inline(mut self) -> Self {
		self.inline = true;

		self
	}
}

impl RenderOnce for Notice {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let state = window.use_keyed_state(self.id, cx, |_, _| NoticeState {
			presence: Presence::new(self.scope.clone()),
			measured: 0.,
			height: Tween::new(0.),
		});
		let now = cx.background_executor().now();
		let reduced = ui_motion::reduced();
		let inline = self.inline;
		let target = self.feedback.filter(|feedback| !feedback.is_empty());
		let delay = if target.as_ref().is_some_and(|f| f.busy) {
			self.loading_delay
		} else {
			Duration::ZERO
		};
		let (feedback, opacity, height, moving, current) = state.update(cx, |s, _| {
			if s.presence.scope != self.scope {
				s.height = Tween::new(0.);
				s.measured = 0.;
			}

			s.presence.update(self.scope, target.clone(), delay, now, reduced);

			let open = s.presence.target.is_some() && !s.presence.waiting(now, delay);

			s.height.target(if open { s.measured } else { 0. }, now);

			(
				s.presence.displayed.clone(),
				s.presence.fade.sample(now),
				s.height.sample(now),
				s.presence.moving(now, delay) || s.height.moving(now),
				s.presence.displayed == target,
			)
		});

		if moving || (feedback.as_ref().is_some_and(|f| f.busy) && !reduced) {
			ui_motion::request_frame(window, cx);
		}

		gpui::div()
			.id("conversation-feedback-slot")
			.debug_selector(|| "conversation-feedback-slot".into())
			.w_full()
			.flex_none()
			.h(gpui::px(height))
			.overflow_hidden()
			.when_some(feedback, |slot, feedback| {
				let row = if inline {
					inline_status_row(
						"conversation-feedback-status",
						feedback.tone,
						"",
						&feedback.message,
						feedback.icon(),
					)
				} else {
					status_row(
						"conversation-feedback-status",
						feedback.tone,
						"",
						&feedback.message,
						feedback.icon(),
					)
				}
				.debug_selector(|| "conversation-activity-status".into())
				.children(self.action.filter(|_| current));
				let row = if inline { gpui::div().w_full().child(row) } else { notice_rail(row) };

				slot.child(
					gpui::div()
						.w_full()
						.flex_none()
						.on_children_prepainted(move |bounds, _, cx| {
							if let Some(bounds) = bounds.first() {
								let height = f32::from(bounds.size.height);

								state.update(cx, |s, cx| {
									if (s.measured - height).abs() > 0.5 {
										s.measured = height;

										cx.notify();
									}
								});
							}
						})
						.child(row.opacity(opacity)),
				)
			})
	}
}

struct NoticeState {
	presence: Presence<Feedback>,
	measured: f32,
	height: Tween,
}

/// Retain the old notice during its exit; changing route must never retain another chat's notice.
struct Presence<T> {
	scope: SharedString,
	displayed: Option<T>,
	target: Option<T>,
	changed: Instant,
	fade: Tween,
}
impl<T> Presence<T>
where
	T: Clone + Eq,
{
	fn new(scope: SharedString) -> Self {
		let now = Instant::now();

		Self { scope, displayed: None, target: None, changed: now, fade: Tween::new(0.) }
	}

	fn waiting(&self, now: Instant, delay: Duration) -> bool {
		self.target.is_some() && now.duration_since(self.changed) < delay
	}

	fn moving(&self, now: Instant, delay: Duration) -> bool {
		self.fade.moving(now) || self.waiting(now, delay)
	}

	fn update(
		&mut self,
		scope: SharedString,
		target: Option<T>,
		delay: Duration,
		now: Instant,
		reduced: bool,
	) {
		if self.scope != scope {
			*self = Self::new(scope);
		}
		if self.target != target {
			self.target = target;
			self.changed = now;
		}

		let next = self.target.as_ref().filter(|_| !self.waiting(now, delay));

		if reduced {
			self.displayed = next.cloned();
			self.fade = Tween::new(if next.is_some() { 1. } else { 0. });

			return;
		}
		if self.displayed.as_ref() != next {
			self.fade.target(0., now);

			if self.fade.sample(now) == 0. {
				self.displayed = next.cloned();
			}
		}
		if self.displayed.as_ref() == next && next.is_some() {
			self.fade.target(1., now);
		}
	}
}

/// A persistent state uses the same icon, title, explanation and trailing-action layout.
/// The owner supplies the surface so a composer never acquires a second enclosing border.
pub(crate) fn status_row(
	id: impl Into<ElementId>,
	tone: Tone,
	title: &str,
	detail: &str,
	icon: impl IntoElement,
) -> Stateful<Div> {
	state_row(id, tone, title, detail, icon, false)
}

/// A known read-only restriction keeps its explanation beside the title when space allows.
pub(crate) fn read_only_row(
	id: impl Into<ElementId>,
	title: &str,
	detail: &str,
	icon: impl IntoElement,
) -> Stateful<Div> {
	status_line(id, Tone::Neutral, title, detail, icon)
}

/// A compact status keeps its explanation in the same text flow.
pub(crate) fn status_line(
	id: impl Into<ElementId>,
	tone: Tone,
	title: &str,
	detail: &str,
	icon: impl IntoElement,
) -> Stateful<Div> {
	state_row(id, tone, title, detail, icon, true)
}

/// Local feedback uses one inset row, with the same treatment for persistent and animated notices.
pub(crate) fn inline_feedback(
	id: impl Into<SharedString>,
	title: &str,
	feedback: &Feedback,
) -> Option<Stateful<Div>> {
	if feedback.is_empty() {
		return None;
	}

	let id = id.into();
	let selector = id.to_string();

	Some(
		inline_status_row(id, feedback.tone, title, &feedback.message, feedback.icon())
			.debug_selector(move || selector.clone()),
	)
}

fn inline_status_row(
	id: impl Into<ElementId>,
	tone: Tone,
	title: &str,
	detail: &str,
	icon: impl IntoElement,
) -> Stateful<Div> {
	status_line(id, tone, title, detail, icon)
		.min_h(gpui::px(0.))
		.px(gpui::px(8.))
		.py(gpui::px(6.))
		.rounded(gpui::px(4.))
		.bg(ui_theme::rgb(tone.color()).opacity(0.05))
}

/// A status light with the same meaning in its tooltip and accessibility label.
pub(crate) fn status_indicator(
	id: impl Into<SharedString>,
	label: &'static str,
	tone: Tone,
) -> Stateful<Div> {
	gpui::div()
		.id(id.into())
		.role(Role::Status)
		.aria_label(label)
		.w(gpui::px(10.))
		.h(gpui::px(18.))
		.flex_none()
		.flex()
		.items_center()
		.justify_center()
		.child(gpui::div().size(gpui::px(6.)).rounded_full().bg(ui_theme::rgb(tone.color())))
		.hover_hint(label)
}

/// A compact execution state, shared by live history, saved history and Graph.
/// Keep the state name available to assistive technology without repeating it visually.
pub(crate) fn execution_icon(id: impl Into<SharedString>, status: &str) -> Stateful<Div> {
	execution_symbol(id, status, None)
}

/// Keep the operation identifiable when the native result is unavailable.
pub(crate) fn operation_icon(
	id: impl Into<SharedString>,
	status: &str,
	operation: crate::shell::workspace_symbols::Symbol,
) -> Stateful<Div> {
	execution_symbol(id, status, Some(operation))
}

fn execution_symbol(
	id: impl Into<SharedString>,
	status: &str,
	operation: Option<crate::shell::workspace_symbols::Symbol>,
) -> Stateful<Div> {
	let (tone, label, path) = match status {
		"running" | "inProgress" | "Running" => (Tone::Info, "Running", None),
		"completed" => (Tone::Success, "Completed", Some("m3 8 3.2 3.2L13 4.5")),
		"failed" => (Tone::Error, "Failed", Some("m4 4 8 8M12 4l-8 8")),
		"declined" => (Tone::Warning, "Declined", Some("m5 12 6-8")),
		"interrupted" => (Tone::Neutral, "Stopped", Some("M4.5 4.5h7v7h-7z")),
		"exited" => (Tone::Neutral, "Exited", Some("M4 8h8")),
		"waiting" | "recorded" => (
			Tone::Neutral,
			if status == "waiting" { "Waiting" } else { "Recorded" },
			Some("M13.5 8a5.5 5.5 0 1 1-11 0 5.5 5.5 0 0 1 11 0M8 4.5V8l2.5 1.5"),
		),
		_ => (
			Tone::Neutral,
			"Execution result unavailable",
			Some("M6 5a2.2 2.2 0 1 1 3.2 2L8 8.5V9M8 12v.1"),
		),
	};
	let symbol = if status == "unreported"
		&& let Some(operation) = operation
	{
		crate::shell::workspace_symbols::icon_sized(operation, ui_theme::PROCESS_ICON_SIZE)
	} else {
		path.map_or_else(|| ui_loading::execution().into_any_element(), |path| {
		gpui::svg().data(format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="{path}" fill="none" stroke="white" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg>"#).as_bytes())
			.size(gpui::px(ui_theme::PROCESS_ICON_SIZE))
			.text_color(ui_theme::rgb(tone.color())).into_any_element()
		})
	};
	gpui::div()
		.id(id.into())
		.role(Role::Status)
		.aria_label(label)
		.w(gpui::px(ui_theme::PROCESS_ICON_SLOT))
		.h(gpui::px(18.))
		.flex_none()
		.flex()
		.items_center()
		.justify_center()
		.text_color(ui_theme::rgb(tone.color()))
		.child(symbol)
		.hover_hint(label)
}

pub(crate) fn notice(
	id: impl Into<ElementId>,
	scope: impl Into<SharedString>,
	feedback: Option<Feedback>,
) -> Notice {
	Notice {
		id: id.into(),
		scope: scope.into(),
		feedback,
		action: None,
		loading_delay: Duration::from_millis(250),
		inline: false,
	}
}

/// Lock immediately, retain the saved draft through exit, then restore its editor.
pub(crate) fn composer_block(
	scope: impl Into<SharedString>,
	reason: Option<&'static str>,
	window: &mut Window,
	cx: &mut App,
) -> (Option<&'static str>, f32) {
	let scope = scope.into();
	let state =
		window.use_keyed_state("composer-block-presence", cx, |_, _| Presence::new(scope.clone()));
	let now = Instant::now();
	let (displayed, opacity, moving) = state.update(cx, |s, _| {
		s.update(scope, reason, Duration::ZERO, now, ui_motion::reduced());

		(s.displayed, s.fade.sample(now), s.moving(now, Duration::ZERO))
	});

	if moving {
		ui_motion::request_frame(window, cx);
	}

	(displayed, opacity)
}

pub(crate) fn notice_rail(content: impl IntoElement) -> Div {
	gpui::div()
		.w_full()
		.min_w_0()
		.flex()
		.justify_center()
		.px(gpui::px(CONVERSATION_INSET))
		.child(gpui::div().w_full().min_w_0().max_w(gpui::px(CONVERSATION_WIDTH)).child(content))
}

fn status_text(title: &str, detail: &str) -> String {
	match (title.is_empty(), detail.is_empty()) {
		(true, _) => detail.to_owned(),
		(_, true) => title.to_owned(),
		_ => format!("{title}. {detail}"),
	}
}

fn status_frame(id: impl Into<ElementId>, label: String, min_height: f32) -> Stateful<Div> {
	gpui::div()
		.id(id)
		.role(Role::Status)
		.aria_label(label)
		.w_full()
		.min_w_0()
		.min_h(gpui::px(min_height))
		.flex()
		.items_center()
		.gap(gpui::px(10.))
		.text_size(typography::text_size(NOTICE_TEXT_SIZE))
		.line_height(typography::text_size(NOTICE_LINE_HEIGHT))
}

/// Both edges reserve the width of the action group, keeping the message on the composer's axis.
pub(crate) fn locked_composer_row(
	id: &'static str,
	tone: Tone,
	title: &str,
	detail: &str,
	path: Option<&str>,
	actions: Vec<AnyElement>,
) -> Stateful<Div> {
	use crate::shell::workspace_symbols::{self, Symbol};

	let edge = gpui::px(ui_theme::CHROME_CONTROL_SIZE * actions.len().max(1) as f32);
	let mut label = status_text(title, detail);
	let mut copy = state_copy(title, detail, true);
	if let Some(path) = path {
		label.push(' ');
		label.push_str(path);
		copy = copy.child(
			gpui::div()
				.id("composer-folder-path")
				.debug_selector(|| "composer-folder-path".into())
				.w_full()
				.min_w_0()
				.overflow_hidden()
				.whitespace_nowrap()
				.text_ellipsis_start()
				.text_size(typography::text_size(ui_theme::CAPTION_SIZE))
				.line_height(typography::text_size(ui_theme::CAPTION_LINE_HEIGHT))
				.text_color(ui_theme::rgb(TEXT_MUTED))
				.child(path.to_owned())
				.hover_hint(path.to_owned()),
		);
	}

	status_frame(id, label, 32.)
		.debug_selector(move || id.into())
		.text_center()
		.child(
			ui_theme::inline_action_group().w(edge).child(
				ui_theme::inline_action_slot()
					.debug_selector(|| "composer-input-lock".into())
					.text_color(ui_theme::rgb(tone.color()))
					.child(workspace_symbols::icon_sized(
						Symbol::Lock,
						ui_theme::NAVIGATION_ACTION_SIZE,
					)),
			),
		)
		.child(copy)
		.child(ui_theme::inline_action_group().w(edge).justify_end().children(actions))
}

fn state_row(
	id: impl Into<ElementId>,
	tone: Tone,
	title: &str,
	detail: &str,
	icon: impl IntoElement,
	inline: bool,
) -> Stateful<Div> {
	status_frame(id, status_text(title, detail), if inline { 32. } else { 44. })
		.child(
			gpui::div()
				.h(gpui::px(NOTICE_LINE_HEIGHT))
				.flex_none()
				.flex()
				.items_center()
				.text_color(ui_theme::rgb(tone.color()))
				.child(icon),
		)
		.child(state_copy(title, detail, inline))
}

fn state_copy(title: &str, detail: &str, inline: bool) -> Div {
	let copy = gpui::div().flex_1().min_w_0().flex().flex_col().gap(gpui::px(2.));
	if inline {
		let text = status_text(title, detail);
		let emphasis = (!title.is_empty()).then(|| {
			(
				0..title.len(),
				gpui::HighlightStyle {
					font_weight: Some(FontWeight::MEDIUM),
					color: Some(ui_theme::rgb(TEXT).into()),
					..Default::default()
				},
			)
		});
		return copy.child(
			gpui::div()
				.w_full()
				.min_w_0()
				.debug_selector(|| "status-row-detail".into())
				.text_color(ui_theme::rgb(TEXT_MUTED))
				.child(gpui::StyledText::new(text).with_highlights(emphasis)),
		);
	}
	copy.when(!title.is_empty(), |copy| {
		copy.child(
			gpui::div()
				.w_full()
				.min_w_0()
				.font_weight(FontWeight::MEDIUM)
				.text_color(ui_theme::rgb(TEXT))
				.child(title.to_owned()),
		)
	})
	.when(!detail.is_empty(), |copy| {
		copy.child(
			gpui::div()
				.w_full()
				.min_w_0()
				.debug_selector(|| "status-row-detail".into())
				.text_color(ui_theme::rgb(TEXT_MUTED))
				.child(detail.to_owned()),
		)
	})
}

#[cfg(test)]
mod tests {

	use gpui::{InteractiveElement as _, ParentElement as _, Render, Styled as _};

	use crate::ui_feedback::{
		self, Duration, Feedback, Instant, IntoElement, Presence, Window, gpui,
	};

	const SETTLE: Duration = Duration::from_millis(220);
	struct ExecutionRows;
	impl Render for ExecutionRows {
		fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
			gpui::div().flex().flex_col().children(
				[
					"running",
					"completed",
					"failed",
					"declined",
					"interrupted",
					"exited",
					"recorded",
					"unreported",
				]
				.map(|status| {
					gpui::div()
						.debug_selector(move || format!("execution-row-{status}"))
						.h(gpui::px(crate::ui_theme::PROCESS_ROW_HEIGHT))
						.flex()
						.items_center()
						.child(
							ui_feedback::execution_icon(status, status)
								.debug_selector(move || format!("execution-symbol-{status}")),
						)
				}),
			)
		}
	}

	#[gpui::test]
	fn execution_states_share_one_compact_slot_including_live_progress(
		cx: &mut gpui::TestAppContext,
	) {
		let (_, visual) = cx.add_window_view(|_, _| ExecutionRows);
		visual.update(crate::ui_frame::draw_current_frame);
		for (status, row_id, symbol_id) in [
			("running", "execution-row-running", "execution-symbol-running"),
			("completed", "execution-row-completed", "execution-symbol-completed"),
			("failed", "execution-row-failed", "execution-symbol-failed"),
			("declined", "execution-row-declined", "execution-symbol-declined"),
			("interrupted", "execution-row-interrupted", "execution-symbol-interrupted"),
			("exited", "execution-row-exited", "execution-symbol-exited"),
			("recorded", "execution-row-recorded", "execution-symbol-recorded"),
			("unreported", "execution-row-unreported", "execution-symbol-unreported"),
		] {
			let row = visual.debug_bounds(row_id).unwrap();
			let symbol = visual.debug_bounds(symbol_id).unwrap();
			assert_eq!(symbol.size.width, gpui::px(crate::ui_theme::PROCESS_ICON_SLOT));
			assert!(
				symbol.top() >= row.top() && symbol.bottom() <= row.bottom(),
				"{status} exceeds its row"
			);
		}
	}

	struct NoticeView(Option<Feedback>);
	impl Render for NoticeView {
		fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
			gpui::div().w(gpui::px(500.)).flex().flex_col().child(ui_feedback::notice(
				"notice",
				"chat",
				self.0.clone(),
			))
		}
	}

	struct RecoveryView {
		inline: bool,
	}
	impl Render for RecoveryView {
		fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
			ui_feedback::notice_rail(
				ui_feedback::state_row(
					"recovery-notice", ui_feedback::Tone::Neutral,
					"Different provider",
					"This chat uses a previous provider. Fork to continue with the currently configured provider and its inherited conversation context.",
					ui_feedback::Tone::Neutral.icon(), self.inline,
				)
				.debug_selector(|| "recovery-notice".into())
				.child(crate::ui_theme::settings_button("recovery-fork", "Fork")),
			)
		}
	}

	#[gpui::test]
	fn recovery_notice_wraps_text_without_pushing_its_action_outside_the_rail(
		cx: &mut gpui::TestAppContext,
	) {
		let (view, visual) = cx.add_window_view(|_, _| RecoveryView { inline: true });
		for (width, inline) in [(280., true), (420., true), (280., false), (420., false)] {
			view.update(visual, |v, _| v.inline = inline);
			visual.simulate_resize(gpui::size(gpui::px(width), gpui::px(300.)));
			visual.update(crate::ui_frame::draw_current_frame);
			let row = visual.debug_bounds("recovery-notice").unwrap();
			let detail = visual.debug_bounds("status-row-detail").unwrap();
			let button = visual.debug_bounds("recovery-fork").unwrap();
			assert!(
				detail.right() <= button.left(),
				"copy must wrap before the action: {detail:?}, {button:?}"
			);
			assert!(button.right() <= row.right(), "action must stay inside the notice rail");
			assert!(
				row.bottom() <= gpui::px(300.),
				"copy must use the available line width rather than a narrow column"
			);
			assert!(
				detail.size.height > gpui::px(super::NOTICE_LINE_HEIGHT),
				"narrow copy must wrap onto more than one line"
			);
		}
	}

	#[test]
	fn brief_loading_never_enters_and_does_not_leak_into_the_next_operation() {
		let now = Instant::now();
		let delay = Duration::from_millis(250);
		let mut state = Presence::new("chat".into());

		state.update("chat".into(), Some("loading"), delay, now, false);

		assert!(state.displayed.is_none());

		state.update("chat".into(), None, delay, now + Duration::from_millis(180), false);

		assert!(state.displayed.is_none());
		assert!(!state.moving(now + SETTLE, delay));

		state.update("chat".into(), Some("loading"), delay, now + SETTLE, false);

		assert!(state.displayed.is_none());

		state.update("chat".into(), Some("loading"), delay, now + SETTLE + delay, false);

		assert_eq!(state.displayed, Some("loading"));
	}

	#[test]
	fn exit_keeps_the_message_and_can_reverse_without_an_opacity_jump() {
		let now = Instant::now();
		let mut state = Presence::new("chat".into());

		state.update("chat".into(), Some("warning"), Duration::ZERO, now, false);

		let settled = now + SETTLE;

		state.update("chat".into(), None, Duration::ZERO, settled, false);

		let interrupted = settled + Duration::from_millis(70);
		let fading = state.fade.sample(interrupted);

		assert_eq!(state.displayed, Some("warning"));
		assert!(fading > 0. && fading < 1.);

		state.update("chat".into(), Some("warning"), Duration::ZERO, interrupted, false);

		assert_eq!(state.fade.sample(interrupted), fading);
		assert_eq!(state.fade.sample(interrupted + SETTLE), 1.);

		state.update("chat".into(), None, Duration::ZERO, interrupted + SETTLE, false);
		state.update("chat".into(), None, Duration::ZERO, interrupted + SETTLE * 2, false);

		assert!(state.displayed.is_none());
	}

	#[test]
	fn replacement_uses_the_latest_result_and_drops_superseded_notices() {
		let now = Instant::now();
		let mut state = Presence::new("chat".into());

		state.update("chat".into(), Some("checking"), Duration::ZERO, now, false);
		state.update("chat".into(), Some("unavailable"), Duration::ZERO, now + SETTLE, false);

		assert_eq!(state.displayed, Some("checking"));

		state.update("chat".into(), Some("ready"), Duration::ZERO, now + SETTLE * 2, false);

		assert_eq!(state.displayed, Some("ready"));
	}

	#[test]
	fn changing_chat_cannot_fade_out_the_previous_chats_notice() {
		let now = Instant::now();
		let mut state = Presence::new("first".into());

		state.update("first".into(), Some("private warning"), Duration::ZERO, now, false);
		state.update("second".into(), None, Duration::ZERO, now + SETTLE, false);

		assert!(state.displayed.is_none());
		assert_eq!(state.fade.sample(now + SETTLE), 0.);
	}

	#[test]
	fn reduced_motion_settles_without_lingering_or_continuous_frames() {
		let now = Instant::now();
		let mut state = Presence::new("chat".into());

		state.update("chat".into(), Some("warning"), Duration::ZERO, now, false);
		state.update("chat".into(), None, Duration::ZERO, now + SETTLE, true);

		assert!(state.displayed.is_none());
		assert!(!state.moving(now + SETTLE, Duration::ZERO));
	}

	#[gpui::test]
	fn the_slot_measures_content_and_animates_height_through_exit(cx: &mut gpui::TestAppContext) {
		let (view, visual) = cx.add_window_view(|_, _| NoticeView(None));

		visual.update(crate::ui_frame::draw_current_frame);

		view.update(visual, |s, cx| {
			s.0 = Some(Feedback::warning("Draft kept"));

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_frame);

		visual.executor().advance_clock(SETTLE);

		visual.update(crate::ui_frame::draw_frame);

		visual.executor().advance_clock(SETTLE);

		visual.update(crate::ui_frame::draw_frame);

		let open = visual.debug_bounds("conversation-feedback-slot").unwrap().size.height;

		assert!(f32::from(open) > 24., "The notice must acquire its measured height");

		view.update(visual, |s, cx| {
			s.0 = None;

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_frame);

		assert!(visual.debug_bounds("conversation-activity-status").is_some());

		visual.executor().advance_clock(Duration::from_millis(50));

		visual.update(crate::ui_frame::draw_frame);

		let closing = visual.debug_bounds("conversation-feedback-slot").unwrap().size.height;

		assert!(f32::from(closing) > 0. && closing < open);

		visual.executor().advance_clock(SETTLE);

		visual.update(crate::ui_frame::draw_frame);

		assert_eq!(
			f32::from(visual.debug_bounds("conversation-feedback-slot").unwrap().size.height),
			0.
		);
		assert!(visual.debug_bounds("conversation-activity-status").is_none());
	}
}
