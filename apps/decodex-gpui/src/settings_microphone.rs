//! Host-local microphone selection and testing for dictation and live voice.
use std::{
	cell::Cell,
	iter,
	rc::Rc,
	time::{Duration, Instant},
};

use gpui::{
	Anchor, AnyElement, App, Bounds, Context, FocusHandle, KeyDownEvent, MouseDownEvent, Pixels,
	RenderOnce, Role, ScrollEvent, ScrollHandle, Task, Window,
	prelude::{
		FluentBuilder as _, InteractiveElement as _, IntoElement, ParentElement as _,
		StatefulInteractiveElement as _, Styled as _,
	},
};

use crate::{
	settings_surface::{self, SettingsSurface},
	shell::{
		DismissStatus, FocusNext, FocusPrevious, agent_surface,
		agent_surface::{MicrophoneTest, MicrophoneTestUpdate},
		workspace_symbols::{self, Symbol},
	},
	ui_feedback::Feedback,
	ui_motion, ui_preferences,
	ui_scroll::Scrollbar,
	ui_theme::{
		self, ACCENT, CONTROL_SELECTED_FILL, CONTROL_SIZE, HOVER_FILL, POPOVER_CONTENT_PADDING,
		POPOVER_GAP, POPOVER_PADDING,
	},
};

const CONTROL_WIDTH: f32 = 190.;
const MENU_WIDTH: f32 = 252.;
const CHOICE_LIST_MAX_HEIGHT: f32 = 168.;
const CHOICE_SCROLLBAR_GUTTER: f32 = 14.;
const METER_INTERVAL: Duration = Duration::from_millis(50);
const TEST_TIMEOUT: Duration = Duration::from_secs(30);
const START_TIMEOUT: Duration = Duration::from_secs(60);

pub(super) struct Picker {
	devices: Option<Result<Vec<String>, String>>,
	trigger: FocusHandle,
	choices: Vec<FocusHandle>,
	anchor: Rc<Cell<Option<Bounds<Pixels>>>>,
	scroll: ScrollHandle,
}
impl Picker {
	pub(super) fn new(cx: &mut Context<SettingsSurface>) -> Self {
		Self {
			devices: None,
			trigger: cx.focus_handle().tab_index(0).tab_stop(true),
			choices: Vec::new(),
			anchor: Rc::default(),
			scroll: ScrollHandle::new(),
		}
	}

	fn open(
		&mut self,
		devices: Result<Vec<String>, String>,
		selected: &str,
		window: &mut Window,
		cx: &mut App,
	) {
		let available = devices.as_deref().unwrap_or_default();
		let index =
			available.iter().position(|device| device == selected).map_or(0, |index| index + 1);

		self.choices = (0..=available.len()).map(|_| cx.focus_handle()).collect();
		self.devices = Some(devices);
		self.scroll = ScrollHandle::new();

		self.focus_choice(index, window, cx);
	}

	fn focus_choice(&self, index: usize, window: &mut Window, cx: &mut App) {
		window.focus(&self.choices[index], cx);
		self.scroll.scroll_to_item(index);
	}
}

#[derive(Default)]
pub(super) struct TestState {
	capture: Option<MicrophoneTest>,
	poll: Option<Task<()>>,
	level: Option<u8>,
	feedback: Option<Feedback>,
}

#[derive(IntoElement)]
struct DeviceMenu {
	trigger: Bounds<Pixels>,
	estimated_height: Pixels,
	content: AnyElement,
}
impl RenderOnce for DeviceMenu {
	fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
		let space_below = window.viewport_size().height - self.trigger.bottom();
		let open_above = space_below < self.estimated_height && self.trigger.top() > space_below;
		let (anchor, y) = if open_above {
			(Anchor::BottomRight, self.trigger.top())
		} else {
			(Anchor::TopRight, self.trigger.bottom())
		};

		gpui::deferred(
			gpui::anchored()
				.anchor(anchor)
				.position(gpui::point(self.trigger.right() + gpui::px(POPOVER_PADDING), y))
				.snap_to_window_with_margin(gpui::px(8.))
				.child(
					gpui::div()
						.w(gpui::px(MENU_WIDTH + POPOVER_PADDING * 2.))
						.child(ui_motion::popover("settings-microphone-menu", true, self.content)),
				),
		)
		.priority(3)
	}
}

impl SettingsSurface {
	pub(super) fn microphone_controls(&self, cx: &mut Context<Self>) -> impl IntoElement {
		let selected = ui_preferences::microphone_input(cx).to_owned();

		ui_theme::settings_group(
			"Audio",
			vec![
				ui_theme::settings_row()
					.child(ui_theme::settings_label(
						"Microphone",
						"Used for dictation and live voice.",
					))
					.child(self.microphone_picker(&selected, cx))
					.into_any_element(),
				self.microphone_test_control(cx),
			],
		)
	}

	fn microphone_picker(&self, selected: &str, cx: &mut Context<Self>) -> impl IntoElement {
		let state = &self.microphone_picker;
		let label = input_label(selected);
		let open = state.devices.is_some();
		let anchor = state.anchor.clone();
		let trigger = ui_theme::settings_button("settings-microphone-picker", "")
			.w(gpui::px(CONTROL_WIDTH))
			.justify_between()
			.aria_label(format!("Microphone: {label}"))
			.aria_expanded(open)
			.track_focus(&state.trigger)
			.child(
				gpui::div()
					.flex_1()
					.min_w_0()
					.mr_2()
					.whitespace_nowrap()
					.text_ellipsis()
					.child(label.to_owned()),
			)
			.child(workspace_symbols::icon_sized(Symbol::ChevronDown, 10.))
			.on_click(cx.listener(|s, _, window, cx| s.toggle_microphones(window, cx)))
			.on_key_down(cx.listener(|s, event: &KeyDownEvent, window, cx| {
				if activates(event) || (!event.is_held && event.keystroke.key == "down") {
					s.toggle_microphones(window, cx);
					cx.stop_propagation();
				}
			}));
		let menu = state.devices.as_ref().and_then(|devices| {
			let trigger = state.anchor.get()?;
			let available = devices.as_deref().unwrap_or_default();
			let notice = match devices {
				Err(message) => Some(Feedback::warning(message.clone())),
				Ok(_)
					if !selected.is_empty()
						&& !available.iter().any(|device| device == selected) =>
					Some(Feedback::warning("The selected microphone is unavailable.")),
				_ => None,
			};
			let estimated_height = gpui::px(
				((available.len() + 1) as f32 * CONTROL_SIZE).min(CHOICE_LIST_MAX_HEIGHT)
					+ (POPOVER_GAP + POPOVER_CONTENT_PADDING) * 2.
					+ if notice.is_some() { 60. } else { 0. },
			);

			Some(DeviceMenu {
				trigger,
				estimated_height,
				content: self.microphone_options(selected, available, notice, cx),
			})
		});

		gpui::div()
			.relative()
			.flex_none()
			.on_children_prepainted(move |children, _, _| anchor.set(children.first().copied()))
			.child(trigger)
			.children(menu)
	}

	fn microphone_test_control(&self, cx: &mut Context<Self>) -> AnyElement {
		let state = &self.microphone_test;
		let active = state.capture.is_some();
		let detail = if state.level.is_some() {
			"Speak to check the input level."
		} else if active {
			"Starting microphone…"
		} else {
			"Check the selected microphone on this Mac."
		};
		let level = state.level.unwrap_or(0);
		let meter_value = match state.level {
			Some(level) => format!("{level}%"),
			None if active => "Starting microphone".into(),
			None => "Test stopped".into(),
		};

		ui_theme::settings_rows()
			.child(
				ui_theme::settings_row()
					.child(ui_theme::settings_label("Input level", detail))
					.child(
						gpui::div()
							.w(gpui::px(CONTROL_WIDTH))
							.flex_none()
							.flex()
							.items_center()
							.gap_2()
							.child(
								gpui::div()
									.id("settings-microphone-level")
									.debug_selector(|| "settings-microphone-level".into())
									.role(Role::Meter)
									.aria_label("Microphone input level")
									.aria_value(meter_value)
									.flex_1()
									.h(gpui::px(5.))
									.rounded_full()
									.bg(ui_theme::rgba(HOVER_FILL))
									.child(
										gpui::div()
											.debug_selector(|| {
												"settings-microphone-level-fill".into()
											})
											.h_full()
											.w(gpui::relative(f32::from(level) / 100.))
											.rounded_full()
											.bg(ui_theme::rgb(ACCENT)),
									),
							)
							.child(
								ui_theme::settings_button(
									"settings-microphone-test",
									if active { "Stop test" } else { "Test microphone" },
								)
								.w(gpui::px(110.))
								.on_click(cx.listener(|s, _, window, cx| {
									s.toggle_microphone_test(window, cx)
								}))
								.on_key_down(cx.listener(
									|s, event: &KeyDownEvent, window, cx| {
										if activates(event) {
											s.toggle_microphone_test(window, cx);
											cx.stop_propagation();
										}
									},
								)),
							),
					),
			)
			.children(settings_surface::setting_notice(
				"settings-microphone-test-feedback",
				state.feedback.clone(),
			))
			.into_any_element()
	}

	fn toggle_microphone_test(&mut self, window: &Window, cx: &mut Context<Self>) {
		if self.microphone_test.capture.is_some() {
			self.stop_microphone_test(cx);

			return;
		}

		let capture = MicrophoneTest::start(window, ui_preferences::microphone_input(cx));

		match capture {
			Ok(capture) =>
				self.microphone_test = TestState { capture: Some(capture), ..Default::default() },
			Err(message) => {
				self.microphone_test.feedback = Some(Feedback::warning(message));

				cx.notify();

				return;
			},
		}

		let window = window.window_handle();

		self.microphone_test.poll = Some(cx.spawn(async move |settings, cx| {
			let start = Instant::now();
			let mut listening = None;

			loop {
				cx.background_executor().timer(METER_INTERVAL).await;

				let active = window.update(cx, |_, window, _| window.is_window_active()).ok();
				let keep_polling = settings.update(cx, |settings, cx| {
					let Some(active) = active else {
						settings.stop_microphone_test(cx);

						return false;
					};

					if !active {
						settings.stop_active_microphone_test(cx);
					}

					let Some(capture) = &mut settings.microphone_test.capture else {
						return false;
					};
					let now = Instant::now();

					if listening
						.is_some_and(|since: Instant| now.duration_since(since) >= TEST_TIMEOUT)
					{
						settings.finish_microphone_test(
							Feedback::info("Microphone test ended after 30 seconds."),
							cx,
						);

						return false;
					}
					if listening.is_none() && now.duration_since(start) >= START_TIMEOUT {
						settings.finish_microphone_test(
							Feedback::warning("The microphone did not start. Try the test again."),
							cx,
						);

						return false;
					}
					// A system permission dialog can take keyboard focus before capture.
					if active && let Some(update) = capture.poll() {
						if matches!(&update, MicrophoneTestUpdate::Level(_)) {
							listening.get_or_insert(now);
						}

						settings.apply_microphone_test_update(update, cx);
					}

					settings.microphone_test.capture.is_some()
				});

				if keep_polling.ok() != Some(true) {
					break;
				}
			}
		}));

		cx.notify();
	}

	fn apply_microphone_test_update(
		&mut self,
		update: MicrophoneTestUpdate,
		cx: &mut Context<Self>,
	) {
		match update {
			MicrophoneTestUpdate::Level(level) => {
				if self.microphone_test.level.replace(level) != Some(level) {
					cx.notify();
				}
			},
			MicrophoneTestUpdate::Failed(message) =>
				self.finish_microphone_test(Feedback::warning(message), cx),
		}
	}

	fn finish_microphone_test(&mut self, feedback: Feedback, cx: &mut Context<Self>) {
		self.microphone_test = TestState { feedback: Some(feedback), ..Default::default() };

		cx.notify();
	}

	pub(crate) fn stop_active_microphone_test(&mut self, cx: &mut Context<Self>) {
		if self.microphone_test.capture.as_ref().is_some_and(MicrophoneTest::capturing) {
			self.stop_microphone_test(cx);
		}
	}

	pub(crate) fn stop_microphone_test(&mut self, cx: &mut Context<Self>) {
		if self.microphone_test.capture.is_some() || self.microphone_test.feedback.is_some() {
			self.microphone_test = TestState::default();

			cx.notify();
		}
	}

	pub(crate) fn close_microphone_settings(&mut self, cx: &mut Context<Self>) {
		if self.microphone_picker.devices.take().is_some() {
			cx.notify();
		}

		self.stop_microphone_test(cx);
	}

	fn toggle_microphones(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.microphone_picker.devices.is_some() {
			self.close_microphones(window, cx);
		} else {
			let selected = ui_preferences::microphone_input(cx).to_owned();

			self.microphone_picker.open(
				agent_surface::capture_inputs(window),
				&selected,
				window,
				cx,
			);
			cx.notify();
		}
	}

	pub(super) fn dismiss_microphone_picker_on_scroll(
		&mut self,
		_: &ScrollEvent,
		window: &mut Window,
		cx: &mut Context<Self>,
	) {
		if self.microphone_picker.devices.is_some() {
			self.close_microphones(window, cx);
		}
	}

	fn close_microphones(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		self.microphone_picker.devices = None;

		window.focus(&self.microphone_picker.trigger, cx);
		cx.notify();
	}

	fn microphone_options(
		&self,
		selected: &str,
		devices: &[String],
		notice: Option<Feedback>,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let choices = self.microphone_picker.choices.iter().cloned();
		let overflow = (devices.len() + 1) as f32 * CONTROL_SIZE > CHOICE_LIST_MAX_HEIGHT;
		let scroll = &self.microphone_picker.scroll;
		let options =
			iter::once("").chain(devices.iter().map(String::as_str)).zip(choices).enumerate().map(
				|(index, (input, focus))| {
					let id = format!("settings-microphone-input-{index}");
					let label = input_label(input).to_owned();
					let active = input == selected;
					let click_input = input.to_owned();
					let key_input = click_input.clone();

					ui_theme::menu_row(id.clone(), true)
						.debug_selector(move || id.clone())
						.role(Role::MenuItemRadio)
						.aria_label(label.clone())
						.aria_selected(active)
						.track_focus(&focus)
						.h(gpui::px(CONTROL_SIZE))
						.flex_none()
						.flex()
						.items_center()
						.gap_2()
						.when(active, |row| row.bg(ui_theme::rgba(CONTROL_SELECTED_FILL)))
						.child(
							gpui::div()
								.flex_1()
								.min_w_0()
								.whitespace_nowrap()
								.text_ellipsis()
								.child(label),
						)
						.child(workspace_symbols::menu_check(active))
						.on_click(cx.listener(move |s, _, window, cx| {
							s.choose_microphone(&click_input, window, cx)
						}))
						.on_key_down(cx.listener(move |s, event: &KeyDownEvent, window, cx| {
							if activates(event) {
								s.choose_microphone(&key_input, window, cx);
								cx.stop_propagation();
							}
						}))
				},
			);

		gpui::div()
			.id("settings-microphone-devices")
			.role(Role::Menu)
			.aria_label("Microphone devices")
			.occlude()
			.p(gpui::px(POPOVER_CONTENT_PADDING))
			.on_mouse_down_out(cx.listener(|s, event: &MouseDownEvent, _, cx| {
				if !s
					.microphone_picker
					.anchor
					.get()
					.is_some_and(|bounds| bounds.contains(&event.position))
				{
					s.microphone_picker.devices = None;

					cx.notify();
				}
			}))
			.on_action(cx.listener(|s, _: &DismissStatus, window, cx| {
				s.close_microphones(window, cx);
				cx.stop_propagation();
			}))
			.on_action(cx.listener(|s, _: &FocusNext, window, cx| {
				s.close_microphones(window, cx);
				window.focus_next(cx);
				cx.stop_propagation();
			}))
			.on_action(cx.listener(|s, _: &FocusPrevious, window, cx| {
				s.close_microphones(window, cx);
				window.focus_prev(cx);
				cx.stop_propagation();
			}))
			.on_key_down(cx.listener(Self::navigate_microphones))
			// Keep a gesture in the popup when its choices reach either end.
			.on_scroll(|_, _, cx| cx.stop_propagation())
			.child(
				gpui::div()
					.relative()
					.child(
						ui_theme::settings_rows()
							.id("settings-microphone-options")
							.debug_selector(|| "settings-microphone-options".into())
							.max_h(gpui::px(CHOICE_LIST_MAX_HEIGHT))
							.overflow_y_scroll()
							.track_scroll(scroll)
							.when(overflow, |list| list.pr(gpui::px(CHOICE_SCROLLBAR_GUTTER)))
							.children(options),
					)
					.children(overflow.then(|| {
						Scrollbar::new(
							"settings-microphone-scrollbar",
							"Scroll microphones",
							scroll.clone(),
						)
					})),
			)
			.children(settings_surface::setting_notice("microphone-devices-feedback", notice))
			.into_any_element()
	}

	fn navigate_microphones(
		&mut self,
		event: &KeyDownEvent,
		window: &mut Window,
		cx: &mut Context<Self>,
	) {
		let direction = match event.keystroke.key.as_str() {
			"escape" => {
				self.close_microphones(window, cx);
				cx.stop_propagation();

				return;
			},
			"down" => 1,
			"up" => -1,
			_ => return,
		};
		let choices = &self.microphone_picker.choices;
		let index = choices.iter().position(|choice| choice.is_focused(window)).unwrap_or(0);
		let next = (index as isize + direction).rem_euclid(choices.len() as isize) as usize;

		self.microphone_picker.focus_choice(next, window, cx);
		cx.stop_propagation();
	}

	fn choose_microphone(&mut self, input: &str, window: &mut Window, cx: &mut Context<Self>) {
		if ui_preferences::microphone_input(cx) != input {
			self.stop_microphone_test(cx);

			ui_preferences::select_microphone_input(input, cx);
		}

		self.close_microphones(window, cx);
	}
}

fn input_label(input: &str) -> &str {
	if input.is_empty() { "System default" } else { input }
}

fn activates(event: &KeyDownEvent) -> bool {
	!event.is_held && ["enter", "space"].contains(&event.keystroke.key.as_str())
}

#[cfg(test)]
mod tests {
	use crate::{
		desktop_settings::DesktopSettingsController,
		settings_surface::microphone::{
			MENU_WIDTH, MicrophoneTest, MicrophoneTestUpdate, SettingsSurface, ui_preferences,
		},
		ui_frame,
	};

	#[gpui::test]
	fn microphone_test_displays_local_levels_and_clears_them_on_stop(
		cx: &mut gpui::TestAppContext,
	) {
		let (settings, visual) = cx.add_window_view(|_, cx| {
			SettingsSurface::new(DesktopSettingsController::production(), cx)
		});

		visual.simulate_resize(gpui::size(gpui::px(800.), gpui::px(900.)));

		settings.update(visual, |settings, cx| {
			let mut capture = MicrophoneTest { updates: [MicrophoneTestUpdate::Level(64)].into() };
			let update = capture.poll().unwrap();

			settings.microphone_test.capture = Some(capture);

			settings.apply_microphone_test_update(update, cx);
		});

		visual.update(ui_frame::draw_current_frame);

		let track = visual.debug_bounds("settings-microphone-level").unwrap();
		let fill = visual.debug_bounds("settings-microphone-level-fill").unwrap();

		assert!((fill.size.width / track.size.width - 0.64).abs() < 0.01);

		let button = visual.debug_bounds("settings-microphone-test").unwrap();

		visual.simulate_click(button.center(), Default::default());
		visual.update(ui_frame::draw_current_frame);
		settings.read_with(visual, |settings, _| {
			assert!(settings.microphone_test.capture.is_none());
			assert!(settings.microphone_test.level.is_none());
		});

		assert_eq!(visual.debug_bounds("settings-microphone-test"), Some(button));
	}

	#[gpui::test]
	fn microphone_test_failure_leaves_the_control_ready_to_retry(cx: &mut gpui::TestAppContext) {
		let (settings, visual) = cx.add_window_view(|_, cx| {
			SettingsSurface::new(DesktopSettingsController::production(), cx)
		});

		settings.update(visual, |settings, cx| {
			settings.microphone_test.capture = Some(MicrophoneTest { updates: Default::default() });

			settings.apply_microphone_test_update(
				MicrophoneTestUpdate::Failed("The microphone is in use.".into()),
				cx,
			);
		});

		visual.update(ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("settings-microphone-test-feedback").is_some());

		settings.update(visual, |settings, cx| {
			assert!(settings.microphone_test.capture.is_none());

			settings.refresh(cx);
		});
		visual.update(ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("settings-microphone-test-feedback").is_none());
	}

	#[gpui::test]
	fn general_settings_microphone_popup_selects_devices_without_reflowing_audio(
		cx: &mut gpui::TestAppContext,
	) {
		let (settings, visual) = cx.add_window_view(|_, cx| {
			SettingsSurface::new(DesktopSettingsController::production(), cx)
		});

		visual.simulate_resize(gpui::size(gpui::px(800.), gpui::px(620.)));

		let trigger =
			settings.read_with(visual, |settings, _| settings.microphone_picker.trigger.clone());

		visual.update(|window, cx| {
			window.focus(&trigger, cx);

			ui_frame::draw_current_frame(window, cx);
		});

		let test_button = visual.debug_bounds("settings-microphone-test").unwrap();
		let control = visual.debug_bounds("settings-microphone-picker").unwrap();

		for (arrow, input) in [("down", "Studio Microphone"), ("up", "")] {
			visual.simulate_keystrokes("space");

			visual.update(|window, cx| {
				settings.update(cx, |s, cx| {
					assert!(s.microphone_picker.devices.is_some());

					let selected = ui_preferences::microphone_input(cx).to_owned();

					s.microphone_picker.open(
						Ok(vec!["Studio Microphone".into()]),
						&selected,
						window,
						cx,
					);
					cx.notify();
				});

				ui_frame::draw_current_frame(window, cx);
			});

			let surface = visual.debug_bounds("popover-surface").unwrap();

			assert_eq!(surface.size.width, gpui::px(MENU_WIDTH));
			assert!(visual.debug_bounds("settings-microphone-scrollbar").is_none());
			assert_eq!(surface.right(), control.right());
			assert_eq!(visual.debug_bounds("settings-microphone-test"), Some(test_button));

			visual.simulate_keystrokes(arrow);
			visual.update(ui_frame::draw_current_frame);
			visual.simulate_keystrokes("enter");
			visual.update(|window, cx| {
				assert_eq!(ui_preferences::microphone_input(cx), input);
				assert!(trigger.is_focused(window));

				ui_frame::draw_current_frame(window, cx);
			});

			assert!(visual.debug_bounds("settings-microphone-input-0").is_none());
		}

		visual.simulate_keystrokes("space");
		visual.update(ui_frame::draw_current_frame);
		visual.simulate_keystrokes("escape");
		visual.update(|window, cx| {
			assert!(trigger.is_focused(window));

			ui_frame::draw_current_frame(window, cx);
		});

		assert!(visual.debug_bounds("settings-microphone-input-0").is_none());

		visual.update(|window, cx| {
			settings.update(cx, |s, cx| {
				let devices = (1..=12).map(|index| format!("Microphone {index}")).collect();

				s.microphone_picker.open(Ok(devices), "", window, cx);
				cx.notify();
			});

			ui_frame::draw_current_frame(window, cx);
		});

		let options = visual.debug_bounds("settings-microphone-options").unwrap();

		assert_eq!(options.size.height, gpui::px(super::CHOICE_LIST_MAX_HEIGHT));
		assert!(visual.debug_bounds("settings-microphone-scrollbar").is_some());

		visual.simulate_event(gpui::ScrollEvent {
			position: options.center(),
			delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-42.))),
			..Default::default()
		});
		visual.update(ui_frame::draw_current_frame);
		settings.read_with(visual, |s, _| {
			assert!(s.microphone_picker.devices.is_some());
			assert!(s.microphone_picker.scroll.offset().y < gpui::px(0.));
		});

		let settings_viewport = visual.debug_bounds("settings-scroll-viewport").unwrap();

		visual.simulate_event(gpui::ScrollEvent {
			position: gpui::point(
				settings_viewport.left() + gpui::px(8.),
				settings_viewport.center().y,
			),
			delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-42.))),
			..Default::default()
		});
		visual.update(ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("settings-microphone-options").is_none());
		assert!(visual.debug_bounds("settings-microphone-picker").unwrap().top() < control.top());
	}
}
