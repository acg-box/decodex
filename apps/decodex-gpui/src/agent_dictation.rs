//! Subscription dictation edits a draft; only the ordinary Send action starts work.
use crate::ui_theme::typography;
use std::{
	collections::VecDeque,
	future::{self, Future as _},
	task::Poll,
	time::{Duration, Instant},
};

use gpui::{AnyElement, AsyncApp, Task, WeakEntity, prelude::FluentBuilder as _};
use tokio::runtime::Builder;

use crate::{
	shell::agent_surface::{
		self, AgentClient, AgentSurface, Context, EntityId, InteractiveElement, IntoElement,
		ParentElement, Role, StatefulInteractiveElement, Styled, Window, ui_theme::TEXT_MUTED,
		voice::Media,
	},
	ui_feedback::Feedback,
	ui_loading, ui_preferences, ui_theme,
};
#[cfg(test)] use decodex_protocol::DictationBuffer;
use decodex_protocol::{
	DictationAudio, DictationPhase, DictationRequest, DictationStatus, MAX_DICTATION_BACKLOG_BYTES,
};

pub(super) struct DictationUi {
	media: Media,
	session: EntityId,
	original: String,
	expected: String,
	request: Option<DictationRequest>,
	audio: VecDeque<DictationAudio>,
	network_ready: bool,
	capture_ended: bool,
	finishing: bool,
	send_after_finish: bool,
	finish_sent: bool,
	status: String,
	levels: VecDeque<f32>,
	started: Instant,
}
impl AgentSurface {
	pub(super) fn start_dictation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.selected_is_archived() || self.composer_unavailable_reason().is_some() {
			return;
		}
		if self.dictation_task.is_some() || self.voice_task.is_some() {
			return;
		}

		let Some(profile) = self.profile.clone() else { return };
		let Ok(mut media) = Media::new(window) else {
			self.feedback = Feedback::error("Dictation requires the current signed macOS app.");

			cx.notify();

			return;
		};

		let input = ui_preferences::microphone_input(cx);

		if !media.command(serde_json::json!({"operation":"dictate","input":input})) {
			self.feedback = Feedback::error("Could not start microphone.");

			cx.notify();

			return;
		}

		let id = EntityId::new(agent_surface::unique_command()).expect("dictation identity");
		let original = self.composer.read(cx).content().to_owned();

		self.feedback.clear();

		self.dictation = Some(DictationUi {
			media,
			session: id.clone(),
			original: original.clone(),
			expected: original,
			request: Some(DictationRequest::Start { session_id: id.clone() }),
			audio: VecDeque::new(),
			network_ready: false,
			capture_ended: false,
			finishing: false,
			send_after_finish: false,
			finish_sent: false,
			status: "Starting microphone…".into(),
			levels: VecDeque::from(vec![0.; 40]),
			started: Instant::now(),
		});
		self.dictation_task = Some(cx.spawn(async move |surface, cx| {
			loop {
				let request = surface.update(cx, |s, cx| s.poll_dictation(cx)).ok().flatten();
				let Some(request) = request else { break };
				let profile = profile.clone();
				let response = cx.background_executor().spawn(async move {
					let runtime = Builder::new_current_thread().enable_all().build().ok()?;

					runtime.block_on(AgentClient::new(profile).dictation(request)).ok()
				});
				let response = await_response(response, &surface, cx).await;
				let _ = surface.update(cx, |s, cx| {
					if let Some(response) = response {
						s.apply_dictation(response, cx)
					} else if s.dictation.is_some() {
						s.dictation = None;
						s.feedback = Feedback::error(
							"Dictation disconnected. Received text is in your draft.",
						);

						cx.notify();
					}
				});

				cx.background_executor().timer(Duration::from_millis(20)).await;
			}

			cx.background_executor()
				.spawn(async move {
					if let Ok(runtime) = Builder::new_current_thread().enable_all().build() {
						let _ = runtime.block_on(
							AgentClient::new(profile)
								.dictation(DictationRequest::Cancel { session_id: id }),
						);
					}
				})
				.await;

			let _ = surface.update(cx, |s, cx| {
				s.dictation_task = None;

				cx.notify();
			});
		}));

		cx.notify();
	}

	pub(super) fn cancel_dictation(&mut self, cx: &mut Context<Self>) {
		if let Some(dictation) = self.dictation.take() {
			// A manual edit belongs to the user and must not be replaced by an old draft.
			if self.composer.read(cx).content() == dictation.expected {
				self.composer.update(cx, |input, cx| input.set_content(&dictation.original, cx));
			}
		}

		cx.notify();
	}

	pub(super) fn finish_dictation(&mut self, cx: &mut Context<Self>) {
		if let Some(dictation) = &mut self.dictation
			&& !dictation.finishing
		{
			dictation.finishing = true;
			dictation.status = "Finishing dictation…".into();

			dictation.media.command(serde_json::json!({"operation":"finish"}));
		}

		cx.notify();
	}

	pub(super) fn send_dictation(&mut self, cx: &mut Context<Self>) {
		let Some(dictation) = self.dictation.as_mut().filter(|d| !d.finishing) else { return };

		dictation.send_after_finish = true;

		self.finish_dictation(cx);
	}

	fn drain_dictation_media(&mut self, cx: &mut Context<Self>) -> Option<()> {
		let dictation = self.dictation.as_mut()?;

		if self.composer.read(cx).content() != dictation.expected {
			self.dictation = None;
			self.feedback = Feedback::warning("Dictation stopped to keep your edit.");

			cx.notify();

			return None;
		}

		for _ in 0..64 {
			let Some(event) = dictation.media.poll() else { break };

			match event["type"].as_str() {
				Some("level") => {
					dictation.levels.pop_front();
					dictation.levels.push_back(event["value"].as_f64().unwrap_or_default().clamp(0., 1.) as f32);
				},
				Some("pcm") => {
					if let Some(audio) =
						event["audio"].as_str().and_then(|s| DictationAudio::from_base64(s).ok())
					{
						dictation.audio.push_back(audio);
					} else {
						self.feedback =
							Feedback::error("Invalid microphone audio. Try recording again.");
						self.dictation = None;

						cx.notify();

						return None;
					}

					dictation.levels.pop_front();
					dictation.levels.push_back(event["level"].as_f64().unwrap_or_default().clamp(0., 1.) as f32);

					if dictation.audio.iter().map(|audio| audio.pcm().len()).sum::<usize>()
						> MAX_DICTATION_BACKLOG_BYTES
					{
						self.dictation = None;
						self.feedback = Feedback::error(
							"Could not send audio fast enough. The text received so far is in your draft.",
						);

						cx.notify();

						return None;
					}
				},
				Some("status") =>
					dictation.status =
						event["message"].as_str().unwrap_or("Starting microphone…").into(),
				Some("dictation_ready") => {
					eprintln!(
						"DecodexAudio dictation_click_first_pcm_ms={:.3}",
						dictation.started.elapsed().as_secs_f64() * 1_000.
					);

					dictation.status = "Listening".into();
					dictation.started = Instant::now();
				},
				Some("ended") => dictation.capture_ended = true,
				Some("error") => {
					self.feedback = Feedback::error(
						event["message"].as_str().unwrap_or("Microphone disconnected."),
					);
					self.dictation = None;

					cx.notify();

					return None;
				},
				_ => {},
			}
		}

		cx.notify();

		Some(())
	}

	fn poll_dictation(&mut self, cx: &mut Context<Self>) -> Option<DictationRequest> {
		self.drain_dictation_media(cx)?;

		let dictation = self.dictation.as_mut()?;

		if let Some(request) = dictation.request.take() {
			return Some(request);
		}

		if dictation.network_ready
			&& let Some(audio) = DictationAudio::take_batch(&mut dictation.audio)
		{
			return Some(DictationRequest::Audio { session_id: dictation.session.clone(), audio });
		}
		if dictation.network_ready && dictation.capture_ended && !dictation.finish_sent {
			dictation.finish_sent = true;

			return Some(DictationRequest::Finish { session_id: dictation.session.clone() });
		}

		Some(DictationRequest::Poll { session_id: dictation.session.clone() })
	}

	fn apply_dictation(&mut self, status: DictationStatus, cx: &mut Context<Self>) {
		let Some(dictation) = self.dictation.as_mut().filter(|d| d.session == status.session_id)
		else {
			return;
		};

		if self.composer.read(cx).content() != dictation.expected {
			self.dictation = None;

			cx.notify();

			return;
		}

		let text = merge_draft(&dictation.original, status.text.as_str());

		if text != dictation.expected {
			dictation.expected = text.clone();

			self.composer.update(cx, |input, cx| input.set_streaming_content(&text, cx));
		}

		match status.phase {
			DictationPhase::Listening => dictation.network_ready = true,
			DictationPhase::Finalizing => dictation.status = "Final correction…".into(),
			DictationPhase::Complete => {
				let send = dictation.send_after_finish;

				self.dictation = None;

				if send {
					self.submit(cx);
				}
			},
			DictationPhase::Failed => {
				self.feedback = Feedback::error(
					status.message.as_ref().map_or("Dictation failed.", |m| m.as_str()),
				);
				self.dictation = None;
			},
			_ => {},
		}

		cx.notify();
	}

	pub(super) fn dictation_waveform(
		&self,
		window: &mut Window,
		cx: &mut Context<Self>,
	) -> Option<AnyElement> {
		let d = self.dictation.as_ref()?;

		Some(Self::microphone_waveform(
			"dictation-waveform",
			"Dictation microphone waveform",
			&d.levels,
			d.status != "Listening" || d.finishing || d.capture_ended,
			window,
			cx,
		))
	}

	pub(super) fn dictation_controls(
		&self,
		window: &mut Window,
		cx: &mut Context<Self>,
	) -> Option<AnyElement> {
		let d = self.dictation.as_ref()?;
		let finishing = d.finishing || d.capture_ended || d.status == "Final correction…";

		Some(
			gpui::div()
				.id("dictation-controls")
				.debug_selector(|| "dictation-controls".into())
				.flex_1()
				.min_w_0()
				.flex()
				.items_center()
				.gap(gpui::px(8.))
				.text_size(typography::text_size(11.))
				.text_color(ui_theme::rgb(TEXT_MUTED))
				.child(
					gpui::div().flex_1().min_w_0().flex().justify_center().child(
						gpui::div()
							.w_full()
							.when(!finishing && d.status == "Listening", |view| {
								view.children(self.dictation_waveform(window, cx))
							})
							.when(!finishing && d.status != "Listening", |view| {
								view.child(
									gpui::div()
										.id("dictation-status")
										.min_w_0()
										.text_ellipsis()
										.role(Role::Status)
										.aria_label(d.status.clone())
										.child(d.status.clone()),
								)
							}),
					),
				)
				.child(self.dictation_actions(d, finishing, cx))
				.into_any_element(),
		)
	}

	fn dictation_actions(
		&self,
		d: &DictationUi,
		finishing: bool,
		cx: &mut Context<Self>,
	) -> AnyElement {
		ui_theme::inline_action_group()
			.id("dictation-actions")
			.debug_selector(|| "dictation-actions".into())
			.p(gpui::px(1.))
			.rounded_full()
			.bg(ui_theme::rgba(0xffffff06))
			.child(self.composer_control(
				"dictation-cancel",
				"".into(),
				"Cancel dictation and restore the draft",
				|s, cx| s.cancel_dictation(cx),
				cx,
			))
			.child(if finishing {
				gpui::div()
					.id("dictation-finishing")
					.debug_selector(|| "dictation-finishing".into())
					.w(gpui::px(52. + ui_theme::ACTION_GROUP_GAP))
					.h(gpui::px(26.))
					.flex_none()
					.flex()
					.items_center()
					.when(d.send_after_finish, |view| view.justify_end())
					.role(Role::Status)
					.aria_label(if d.send_after_finish {
						"Finishing dictation before sending"
					} else {
						"Finishing dictation"
					})
					.child(
						gpui::div()
							.w(gpui::px(26.))
							.flex()
							.justify_center()
							.child(ui_loading::loading("")),
					)
					.into_any_element()
			} else {
				ui_theme::spaced_actions()
					.child(self.composer_control(
						"dictation-finish",
						"".into(),
						"Finish dictation and keep the draft",
						|s, cx| s.finish_dictation(cx),
						cx,
					))
					.child(self.composer_control(
						"send",
						"".into(),
						"Finish dictation and send (Enter)",
						|s, cx| s.submit(cx),
						cx,
					))
					.into_any_element()
			})
			.into_any_element()
	}
}
fn merge_draft(original: &str, transcript: &str) -> String {
	if transcript.is_empty() {
		return original.into();
	}
	if original.is_empty() || original.ends_with(char::is_whitespace) {
		format!("{original}{transcript}")
	} else {
		format!("{original} {transcript}")
	}
}
// A subscription handshake must not block capture events or the listening indicator.
async fn await_response(
	response: Task<Option<DictationStatus>>,
	surface: &WeakEntity<AgentSurface>,
	cx: &mut AsyncApp,
) -> Option<DictationStatus> {
	let mut response = Box::pin(response);

	loop {
		let mut tick = Box::pin(cx.background_executor().timer(Duration::from_millis(20)));
		let result = future::poll_fn(|task| {
			if let Poll::Ready(value) = response.as_mut().poll(task) {
				return Poll::Ready(Some(value));
			}

			if tick.as_mut().poll(task).is_ready() {
				return Poll::Ready(None);
			}

			Poll::Pending
		})
		.await;

		if let Some(value) = result {
			return value;
		}

		if surface.update(cx, |s, cx| s.drain_dictation_media(cx).is_none()).unwrap_or(true) {
			return None;
		}
	}
}

#[cfg(test)]
mod tests {

	use std::future;

	use futures_util::FutureExt as _;
	#[cfg(test)] use gpui::{AppContext as _, EntityInputHandler as _};

	use crate::shell::agent_surface::dictation::{
		self, AgentSurface, Context, DictationAudio, DictationBuffer, DictationPhase,
		DictationRequest, DictationStatus, DictationUi, Duration, EntityId, Instant, Media,
		VecDeque,
	};

	struct DictationComposerView(gpui::Entity<AgentSurface>);
	impl gpui::Render for DictationComposerView {
		fn render(
			&mut self,
			window: &mut gpui::Window,
			cx: &mut gpui::Context<Self>,
		) -> impl gpui::IntoElement {
			self.0.update(cx, |s, cx| s.render_composer_capsule(false, window, cx))
		}
	}

	#[test]
	fn provisional_revisions_replace_only_the_dictated_suffix() {
		let original = "Keep this draft\n";

		assert_eq!(dictation::merge_draft(original, "partial"), "Keep this draft\npartial");
		assert_eq!(dictation::merge_draft(original, "Final."), "Keep this draft\nFinal.");
		assert_eq!(dictation::merge_draft(original, ""), original);
	}

	fn recording(original: &str) -> DictationUi {
		DictationUi {
			media: Media,
			session: EntityId::new("dictation-test").expect("id"),
			original: original.into(),
			expected: original.into(),
			request: None,
			audio: VecDeque::new(),
			network_ready: true,
			capture_ended: false,
			finishing: false,
			send_after_finish: false,
			finish_sent: false,
			status: "Listening".into(),
			levels: VecDeque::from(vec![0.; 40]),
			started: Instant::now(),
		}
	}

	#[gpui::test]
	fn dictation_waveform_keeps_draft_visible_and_fits_narrow_composer(
		cx: &mut gpui::TestAppContext,
	) {
		let (view, visual) = cx.add_window_view(|_, cx| {
			let surface = cx.new(AgentSurface::new);

			surface.update(cx, |s, cx| {
				s.composer.update(cx, |input, cx| input.set_content("Draft", cx));

				s.dictation = Some(recording("Draft"));
			});

			DictationComposerView(surface)
		});
		let surface = view.read_with(visual, |v, _| v.0.clone());

		for width in [320., 800.] {
			visual.simulate_resize(gpui::size(gpui::px(width), gpui::px(400.)));

			visual.update(|window, cx| {
				window.draw(cx).clear(cx);

				let input = surface.read(cx).composer.clone();

				input.update(cx, |input, cx| {
					assert_eq!(input.content(), "Draft");
					assert!(input.bounds_for_range(0..5, Default::default(), window, cx).is_some());
				});
			});

			let wave = visual.debug_bounds("dictation-waveform").expect("toolbar waveform");

			assert_eq!(wave.size.height, gpui::px(crate::ui_theme::BODY_LINE_HEIGHT + 10.));

			let toolbar = visual.debug_bounds("composer-action-row").expect("bottom controls");
			let actions = visual.debug_bounds("dictation-actions").unwrap();

			assert!((actions.left() - wave.right() - gpui::px(8.)).abs() < gpui::px(1.));
			assert!(actions.size.width <= gpui::px(82. + crate::ui_theme::ACTION_GROUP_GAP));

			let cancel = visual.debug_bounds("composer-dictation-cancel").unwrap();
			let done = visual.debug_bounds("composer-dictation-finish").unwrap();
			let send = visual.debug_bounds("composer-send").unwrap();

			assert!(done.origin.x - cancel.origin.x <= gpui::px(26.));
			assert_eq!(send.left() - done.right(), gpui::px(crate::ui_theme::ACTION_GROUP_GAP));
			assert!(visual.debug_bounds("composer-attach").is_none());

			if width == 800. {
				assert!(wave.size.width > gpui::px(160.));
			}

			assert!(
				wave.origin.y >= toolbar.origin.y
					&& wave.origin.y + wave.size.height <= toolbar.origin.y + toolbar.size.height,
				"dictation must not add a waveform row"
			);
			assert!(
				wave.origin.x >= gpui::px(0.) && wave.origin.x + wave.size.width <= gpui::px(width)
			);
		}

		surface.update(visual, |s, cx| s.finish_dictation(cx));
		view.update(visual, |_, cx| cx.notify());
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("dictation-finishing").is_some());
		assert!(visual.debug_bounds("dictation-waveform").is_none());
		assert!(visual.debug_bounds("composer-dictation-finish").is_none());
		assert!(visual.debug_bounds("composer-send").is_none());
		assert!(visual.debug_bounds("composer-dictation-cancel").is_some());

		surface.update(visual, |s, cx| {
			s.dictation = None;

			cx.notify();
		});

		view.update(visual, |_, cx| cx.notify());
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("dictation-waveform").is_none());
	}

	#[gpui::test]
	fn switching_manager_cancels_dictation_before_rebinding_the_editor(
		cx: &mut gpui::TestAppContext,
	) {
		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, cx| {
			s.visual_workspace_fixture(cx);

			s.snapshot
				.as_mut()
				.unwrap()
				.work_items
				.iter_mut()
				.find(|work| work.id == "release")
				.unwrap()
				.kind = decodex_protocol::AgentWorkKindDto::Manager;

			s.composer.update(cx, |input, cx| input.set_content("Main draft", cx));

			s.dictation = Some(recording("Main draft"));

			s.apply_dictation(
				DictationStatus {
					session_id: EntityId::new("dictation-test").unwrap(),
					phase: DictationPhase::Listening,
					text: DictationBuffer::new("partial").unwrap(),
					message: None,
				},
				cx,
			);
			// Identical text does not make this other recipient's draft the recording owner.
			s.draft_profiles.texts.insert("release".into(), "Main draft partial".into());
			s.open_page("release", cx);

			assert!(s.dictation.is_none());
			assert_eq!(s.composer.read(cx).content(), "Main draft partial");

			s.open_page("agent", cx);

			assert_eq!(s.composer.read(cx).content(), "Main draft");
			assert!(!s.sending);
			assert!(s.submission.command.is_none());
		});
	}

	#[gpui::test]
	fn pending_subscription_request_keeps_processing_capture_state(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));
		let waiting = surface.update(visual, |s, cx| {
			s.dictation = Some(recording(""));

			s.composer.update(cx, |input, cx| input.set_content("Manual edit", cx));

			cx.spawn(async move |surface, cx| {
				let request = cx.background_executor().spawn(future::pending());

				dictation::await_response(request, &surface, cx).await
			})
		});

		visual.run_until_parked();
		visual.executor().advance_clock(Duration::from_millis(40));
		visual.run_until_parked();
		surface.read_with(visual, |s, cx| {
			assert!(
				s.dictation.is_none(),
				"Capture events must be handled before the network returns"
			);
			assert_eq!(s.composer.read(cx).content(), "Manual edit");
		});

		assert!(
			matches!(waiting.now_or_never(), Some(None)),
			"Cancellation must release a pending subscription request"
		);
	}

	#[gpui::test]
	fn cancellation_restores_the_draft_and_final_text_waits_for_send(
		cx: &mut gpui::TestAppContext,
	) {
		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, cx| {
			let original = "Existing draft";
			let set_recording = |s: &mut AgentSurface, cx: &mut Context<AgentSurface>| {
				s.composer.update(cx, |input, cx| input.set_content(original, cx));

				s.dictation = Some(recording(original));
			};
			let response = |phase, text| DictationStatus {
				session_id: EntityId::new("dictation-test").expect("id"),
				phase,
				text: DictationBuffer::new(text).expect("text"),
				message: None,
			};

			set_recording(s, cx);

			s.apply_dictation(response(DictationPhase::Listening, "partial"), cx);

			assert_eq!(s.composer.read(cx).content(), "Existing draft partial");

			s.cancel_dictation(cx);

			assert_eq!(s.composer.read(cx).content(), original);

			set_recording(s, cx);

			s.apply_dictation(response(DictationPhase::Listening, "partial"), cx);
			s.apply_dictation(response(DictationPhase::Complete, "Final correction."), cx);

			assert_eq!(s.composer.read(cx).content(), "Existing draft Final correction.");
			assert!(s.dictation.is_none());
			assert!(!s.sending);

			set_recording(s, cx);

			s.composer.update(cx, |input, cx| input.set_content("My manual edit", cx));
			s.cancel_dictation(cx);

			assert_eq!(s.composer.read(cx).content(), "My manual edit");
		});
	}

	#[gpui::test]
	fn dictation_send_waits_for_final_text_and_uses_ordinary_submission(
		cx: &mut gpui::TestAppContext,
	) {
		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, cx| {
			s.visual_workspace_fixture(cx);
			s.model.update(cx, |input, cx| input.set_content("fixture-model", cx));
			s.service_tier = None;
			s.mark_model_intent(cx);
			s.mark_effort_intent(cx);
			s.mark_tier_intent();

			s.profile = None; // Prove ordinary send admission without issuing a network request.

			s.composer.update(cx, |input, cx| input.set_content("Draft", cx));

			s.dictation = Some(recording("Draft"));

			let response = |phase, text| DictationStatus {
				session_id: EntityId::new("dictation-test").unwrap(),
				phase,
				text: DictationBuffer::new(text).unwrap(),
				message: None,
			};

			s.submit(cx);

			assert!(s.dictation.as_ref().unwrap().send_after_finish);
			assert!(!s.sending);

			s.apply_dictation(response(DictationPhase::Finalizing, "partial"), cx);

			assert!(s.dictation.is_some());
			assert_ne!(s.feedback.message, "No service profile is configured.");

			s.apply_dictation(response(DictationPhase::Complete, "Final correction."), cx);

			assert!(s.dictation.is_none());
			assert_eq!(s.composer.read(cx).content(), "Draft Final correction.");
			assert_eq!(s.feedback.message, "No service profile is configured.");

			s.feedback.clear();
			s.apply_dictation(response(DictationPhase::Complete, "duplicate"), cx);

			assert!(s.feedback.is_empty());
			assert_eq!(s.composer.read(cx).content(), "Draft Final correction.");
		});
	}

	#[gpui::test]
	fn dictation_send_does_not_send_after_failure_cancel_or_manual_edit(
		cx: &mut gpui::TestAppContext,
	) {
		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, cx| {
			s.visual_workspace_fixture(cx);

			s.profile = None;

			for outcome in ["failure", "cancel", "edit", "done"] {
				s.feedback.clear();
				s.composer.update(cx, |input, cx| input.set_content("Draft", cx));

				s.dictation = Some(recording("Draft"));

				if outcome == "done" {
					s.finish_dictation(cx);
				} else {
					s.send_dictation(cx);
				}
				if outcome == "cancel" {
					s.cancel_dictation(cx);
				}
				if outcome == "edit" {
					s.composer.update(cx, |input, cx| input.set_content("Manual", cx));
				}

				s.apply_dictation(
					DictationStatus {
						session_id: EntityId::new("dictation-test").unwrap(),
						phase: if outcome == "failure" {
							DictationPhase::Failed
						} else {
							DictationPhase::Complete
						},
						text: DictationBuffer::new("Final").unwrap(),
						message: None,
					},
					cx,
				);

				assert!(!s.sending);
				assert_ne!(s.feedback.message, "No service profile is configured.");
				assert_eq!(
					s.composer.read(cx).content(),
					match outcome {
						"cancel" => "Draft",
						"edit" => "Manual",
						_ => "Draft Final",
					}
				);
			}
		});
	}

	#[gpui::test]
	fn early_audio_waits_for_subscription_ready_and_drains_before_finish(
		cx: &mut gpui::TestAppContext,
	) {
		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, cx| {
			s.composer.update(cx, |input, cx| input.set_content("", cx));

			let mut capture = recording("");

			capture.network_ready = false;
			capture.capture_ended = true;

			capture.audio.push_back(DictationAudio::from_base64("AAA=").expect("frame"));

			s.dictation = Some(capture);

			assert!(matches!(s.poll_dictation(cx), Some(DictationRequest::Poll { .. })));

			s.apply_dictation(
				DictationStatus {
					session_id: EntityId::new("dictation-test").expect("id"),
					phase: DictationPhase::Listening,
					text: DictationBuffer::new("").expect("text"),
					message: None,
				},
				cx,
			);

			assert!(matches!(s.poll_dictation(cx), Some(DictationRequest::Audio { .. })));
			assert!(matches!(s.poll_dictation(cx), Some(DictationRequest::Finish { .. })));
			assert!(matches!(s.poll_dictation(cx), Some(DictationRequest::Poll { .. })));
		});
	}
}
