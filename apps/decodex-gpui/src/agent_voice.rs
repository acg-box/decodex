//! Live media controls; subscription signaling and task execution stay in the service.
#[path = "voice_history_block.rs"] pub(crate) mod history;

#[cfg(target_os = "macos")]
#[path = "native_voice_audio.rs"]
mod audio;
#[cfg(target_os = "macos")]
#[path = "native_dictation_capture.rs"]
mod dictation_capture;
#[path = "native_microphone_test.rs"] mod microphone_test;
#[cfg(target_os = "macos")]
#[path = "native_voice_transport.rs"]
mod transport;

pub(crate) use microphone_test::{MicrophoneTest, MicrophoneTestUpdate};

#[cfg(all(target_os = "macos", not(test)))] use std::os::unix::ffi::OsStrExt as _;
use std::{
	array,
	collections::{BTreeMap, BTreeSet},
	time::Duration,
};

use gpui::{AnyElement, App, Bounds, WeakEntity, prelude::FluentBuilder as _};
use raw_window_handle as _;
use serde_json::Value;
use tokio::runtime::Builder;
use ui_theme::{BLUE, TEXT_MUTED};

#[cfg(test)] use crate::shell::agent_surface::{Entity, Render};
#[cfg(all(target_os = "macos", not(test)))] use crate::ui_theme::native_bridge;
use crate::{
	frame_trace,
	shell::{
		agent_surface,
		agent_surface::{
			AgentClient, AgentHistoryResult, AgentSurface, Context, EntityId, InteractiveElement,
			IntoElement, ParentElement, Role, StatefulInteractiveElement, Styled, Window,
			text_reveal::StreamingText, ui_theme, voice::history::VoiceBlock,
		},
	},
	ui_feedback::Feedback,
	ui_loading, ui_motion, ui_preferences,
	ui_theme::{BODY_LINE_HEIGHT, MESSAGE_GAP, typography},
	ui_time,
};
use decodex_protocol::{
	AgentHistoryEntryDto, AgentTimelineContent, AgentTimelineEntry, AgentVoiceDraft,
	AgentVoiceOptions, AgentVoicePhase, AgentVoicePresentation, AgentVoiceRequest,
	AgentVoiceStatus, ConversationModel, ConversationReasoningEffort, HistoryText, VoiceSdp,
};
use history::Conversation;

pub(super) struct VoiceUi {
	options: AgentVoiceOptions,
	media: Media,
	session: EntityId,
	work: EntityId,
	request: Option<AgentVoiceRequest>,
	answered: bool,
	signaling: bool,
	connected: bool,
	connection_status: String,
	muted: bool,
	captions: Vec<Caption>,
	matched_receipts: BTreeSet<i64>,
	levels: std::collections::VecDeque<f32>,
	follow: bool,
}

#[cfg(all(target_os = "macos", not(test)))]
pub(super) struct Media {
	host: *mut std::ffi::c_void,
	command_fn: unsafe extern "C" fn(*mut std::ffi::c_void, *const std::ffi::c_char) -> bool,
	poll_fn: unsafe extern "C" fn(*mut std::ffi::c_void) -> *const std::ffi::c_char,
	destroy: unsafe extern "C" fn(*mut std::ffi::c_void),
	transport: Option<transport::Transport>,
	capture: Option<dictation_capture::Capture>,
	muted: bool,
	level_at: std::time::Instant,
	_main_thread: std::marker::PhantomData<std::rc::Rc<()>>,
}

#[cfg(any(not(target_os = "macos"), test))]
pub(super) struct Media;
#[cfg(all(target_os = "macos", not(test)))]
impl Media {
	pub(super) fn new(window: &Window) -> Result<Self, ()> {
		let path = native_bridge::bundled_library_path(&std::env::current_exe().map_err(|_| ())?)
			.ok_or(())?;

		if !std::fs::symlink_metadata(&path).map_err(|_| ())?.file_type().is_file() {
			return Err(());
		}

		let path = std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(|_| ())?;

		// SAFETY: fixed signed-app library and exact versioned C ABI; this object cannot cross
		// threads.
		unsafe {
			let image = libc::dlopen(path.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);

			if image.is_null() {
				return Err(());
			}

			let version: unsafe extern "C" fn() -> u32 =
				native_bridge::symbol(image, c"decodex_voice_media_abi_version").ok_or(())?;

			if version() != 4 {
				return Err(());
			}

			let create: unsafe extern "C" fn(*mut std::ffi::c_void) -> *mut std::ffi::c_void =
				native_bridge::symbol(image, c"decodex_voice_media_create").ok_or(())?;
			let command_fn =
				native_bridge::symbol(image, c"decodex_voice_media_command").ok_or(())?;
			let poll_fn = native_bridge::symbol(image, c"decodex_voice_media_poll").ok_or(())?;
			let destroy = native_bridge::symbol(image, c"decodex_voice_media_destroy").ok_or(())?;
			let native =
				raw_window_handle::HasWindowHandle::window_handle(window).map_err(|_| ())?;
			let raw_window_handle::RawWindowHandle::AppKit(handle) = native.as_raw() else {
				return Err(());
			};
			let host = create(handle.ns_view.as_ptr());

			if host.is_null() {
				return Err(());
			}

			// Keep the signed platform library loaded for native callbacks.
			Ok(Self {
				host,
				command_fn,
				poll_fn,
				destroy,
				transport: None,
				capture: None,
				muted: false,
				level_at: std::time::Instant::now(),
				_main_thread: std::marker::PhantomData,
			})
		}
	}

	pub(super) fn command(&mut self, value: Value) -> bool {
		match value["operation"].as_str() {
			Some("answer") =>
				return value["sdp"].as_str().is_some_and(|sdp| {
					self.transport.as_ref().is_some_and(|transport| {
						transport.command(transport::Command::Answer(sdp.into()))
					})
				}),
			Some("mute") => {
				let muted = value["muted"].as_bool().unwrap_or(false);
				let accepted = self
					.transport
					.as_ref()
					.is_none_or(|transport| transport.command(transport::Command::Mute(muted)));

				if accepted {
					self.muted = muted;
				}

				return accepted;
			},
			Some("finish") if self.capture.is_some() => {
				self.capture.as_ref().expect("finish matched an active capture").finish();

				return true;
			},
			Some("start" | "dictate" | "stop") => {
				self.transport = None;
				self.capture = None;
			},
			_ => {},
		}

		let Ok(text) = std::ffi::CString::new(value.to_string()) else { return false };

		// SAFETY: retained native host; argument is copied by the synchronous call.
		unsafe { (self.command_fn)(self.host, text.as_ptr()) }
	}

	fn poll_platform(&mut self) -> Option<Value> {
		// SAFETY: native event data lives until the next poll/destroy; copy it immediately.
		unsafe {
			let event = (self.poll_fn)(self.host);

			if event.is_null() {
				None
			} else {
				serde_json::from_slice(std::ffi::CStr::from_ptr(event).to_bytes()).ok()
			}
		}
	}

	pub(super) fn poll(&mut self) -> Option<Value> {
		if let Some(event) = self.poll_platform() {
			if event["type"] == "dictation_authorized" {
				let started = event["device"]
					.as_u64()
					.and_then(|id| u32::try_from(id).ok())
					.ok_or(audio::owner::AudioError::Prepare)
					.and_then(dictation_capture::Capture::start);

				match started {
					Ok(capture) => self.capture = Some(capture),
					Err(error) =>
						return Some(serde_json::json!({"type":"error","message":error.message()})),
				}

				return None;
			}
			if event["type"] != "voice_authorized" {
				return Some(event);
			}

			let started = event["device"]
				.as_u64()
				.and_then(|id| u32::try_from(id).ok())
				.ok_or(audio::owner::AudioError::Prepare)
				.and_then(transport::Transport::start_device);

			match started {
				Ok(transport) => {
					if self.muted {
						transport.command(transport::Command::Mute(true));
					}

					self.transport = Some(transport);
				},
				Err(error) =>
					return Some(serde_json::json!({"type":"error","message":error.message()})),
			}
		}
		if let Some(capture) = &self.capture
			&& let Some(event) = capture.poll()
		{
			return Some(event);
		}

		self.poll_transport()
	}

	fn poll_transport(&mut self) -> Option<Value> {
		if let Some(transport) = &self.transport {
			if let Some(event) = transport.poll() {
				return Some(event);
			}

			if self.level_at.elapsed() >= Duration::from_millis(50) {
				self.level_at = std::time::Instant::now();

				return Some(
					serde_json::json!({"type":"level","level":if self.muted {0.0} else {transport.level()}}),
				);
			}
		}

		None
	}
}

#[cfg(any(not(target_os = "macos"), test))]
impl Media {
	pub(super) fn new(_: &Window) -> Result<Self, ()> {
		Err(())
	}

	pub(super) fn command(&mut self, _: Value) -> bool {
		false
	}

	pub(super) fn poll(&mut self) -> Option<Value> {
		None
	}

	fn poll_transport(&mut self) -> Option<Value> {
		None
	}
}

#[cfg(all(target_os = "macos", not(test)))]
impl Drop for Media {
	fn drop(&mut self) {
		self.command(serde_json::json!({"operation":"stop"}));

		// SAFETY: unique host, destroyed exactly once on the GPUI main thread.
		unsafe { (self.destroy)(self.host) };
	}
}

pub(super) struct CaptionHistory {
	session: EntityId,
	work: EntityId,
	ended_at_micros: i64,
	captions: Vec<Caption>,
	matched_receipts: BTreeSet<i64>,
}

#[derive(Default)]
pub(super) struct VoiceTimeline {
	pub rows: BTreeMap<usize, Vec<AnyElement>>,
	pub fallback_sessions: BTreeSet<String>,
}

struct CompletedVoice {
	session: String,
	at_micros: i64,
	text: String,
	presentation: Option<AgentVoicePresentation>,
}

#[derive(Clone, Debug)]
struct Caption {
	key: String,
	complete: bool,
	turn: String,
	role: &'static str,
	text: String,
}

impl AgentSurface {
	pub(crate) fn stop_voice(&mut self, cx: &mut Context<Self>) {
		self.cancel_dictation(cx);

		let _ = self.retire_voice_media();

		cx.notify();
	}

	pub(super) fn voice_read_action(
		&self,
		work: &str,
		identity: &str,
		text: &str,
		partial: bool,
		cx: &mut Context<Self>,
	) -> Option<AnyElement> {
		let voice = self.voice.as_ref().filter(|v| {
			v.work.as_str() == work && v.connected && v.answered && v.request.is_none()
		})?;

		if text.trim().is_empty() {
			return None;
		}

		let (work, text, session) = (work.to_owned(), text.to_owned(), voice.session.clone());

		Some(self.workspace_action(
			format!("voice-read-{identity}"),
			if partial { "Read shown text" } else { "Read aloud" }.into(),
			move |s, cx| s.queue_voice_speech(&work, &session, &text, cx),
			cx,
		))
	}

	fn queue_voice_speech(
		&mut self,
		work: &str,
		session: &EntityId,
		text: &str,
		cx: &mut Context<Self>,
	) {
		let Some(voice) = self.voice.as_mut().filter(|v| {
			v.work.as_str() == work
				&& &v.session == session
				&& v.connected
				&& v.answered
				&& v.request.is_none()
		}) else {
			return;
		};

		if text.trim().is_empty() {
			return;
		}

		match HistoryText::new(text) {
			Ok(text) => {
				voice.request =
					Some(AgentVoiceRequest::Speak { session_id: session.clone(), text });
				self.feedback = Feedback::loading("Sending read-aloud request…");
			},
			Err(_) =>
				self.feedback = Feedback::warning("Reply too long to read aloud in one request."),
		}

		cx.notify();
	}

	fn prepare_voice_ui(
		&mut self,
		options: AgentVoiceOptions,
		media: Media,
		session: &EntityId,
		work: EntityId,
	) {
		if let Some(height) = self.timeline.voice_min_height.get(work.as_str()) {
			height.set(0.);
		}

		self.feedback.clear();

		self.voice = Some(VoiceUi {
			options,
			media,
			session: session.clone(),
			work,
			request: None,
			answered: false,
			signaling: false,
			connected: false,
			connection_status: "Preparing audio…".into(),
			muted: false,
			captions: Vec::new(),
			matched_receipts: Default::default(),
			levels: std::collections::VecDeque::from(vec![0.; 40]),
			follow: true,
		});
	}

	pub(super) fn start_voice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		frame_trace::voice_event("start_requested");

		if self.selected_is_archived() || self.composer_unavailable_reason().is_some() {
			frame_trace::voice_event("conversation_unavailable");

			return;
		}
		if self.voice.is_some() || self.voice_task.is_some() || self.dictation_task.is_some() {
			frame_trace::voice_event("media_busy");

			return;
		}
		if self.profile.is_none() {
			self.feedback = Feedback::warning("Voice requires a service connection.");

			cx.notify();

			return;
		}

		let Some(work) = self
			.composer_manager
			.clone()
			.or_else(|| self.root_id())
			.and_then(|id| EntityId::new(id).ok())
		else {
			self.feedback = Feedback::warning("Send a message before starting voice.");

			cx.notify();

			return;
		};

		// The actor checks policy before signaling. A voice-settings read requires
		// an existing thread and must not prevent the first call in an empty topic.
		self.start_allowed_voice(work, window, cx);
	}

	fn start_allowed_voice(&mut self, work: EntityId, window: &mut Window, cx: &mut Context<Self>) {
		if self.selected_is_archived()
			|| self.composer_unavailable_reason().is_some()
			|| self.voice_task.is_some()
			|| self.dictation_task.is_some()
		{
			return;
		}

		let Some(profile) = self.profile.clone() else {
			return;
		};
		let mut options = match self.voice_call_options(work.as_str(), cx) {
			Ok(options) => options,
			Err(message) => {
				self.feedback = Feedback::warning(message);

				cx.notify();

				return;
			},
		};

		self.prepare_voice_execution(&work, cx, &mut options);

		let mut media = match Media::new(window) {
			Ok(media) => media,
			Err(()) => {
				frame_trace::voice_event("host_create_failed");

				self.feedback = Feedback::error("Voice requires the current signed Decodex app.");

				cx.notify();

				return;
			},
		};
		let input = ui_preferences::microphone_input(cx);

		if !media.command(serde_json::json!({"operation":"start","input":input})) {
			frame_trace::voice_event("host_start_failed");

			self.feedback = Feedback::error("The audio host could not start.");

			cx.notify();

			return;
		}

		let session =
			EntityId::new(agent_surface::unique_command()).expect("bounded voice identity");

		self.prepare_voice_ui(options, media, &session, work);

		frame_trace::voice_event("audio_preparing");

		let sleep =
			cx.on_system_sleep(Self::voice_sleep_handler(cx.weak_entity(), session.clone()));

		self.voice_task = Some(cx.spawn(async move |surface, cx| {
			let _sleep = sleep;

			loop {
				let request = surface.update(cx, |s, cx| s.poll_voice_media(cx)).ok().flatten();
				let Some(request) = request else {
					let profile = profile.clone();
					let session = session.clone();

					cx.background_executor()
						.spawn(async move {
							if let Ok(runtime) = Builder::new_current_thread().enable_all().build()
							{
								let _ =
									runtime
										.block_on(AgentClient::new(profile).voice(
											AgentVoiceRequest::Stop { session_id: session },
										));
							}
						})
						.await;

					break;
				};

				// Wait for the local offer before asking the service to start a call.
				if let Some(request) = request {
					let profile = profile.clone();
					let result = cx
						.background_executor()
						.spawn(async move {
							let runtime =
								Builder::new_current_thread().enable_all().build().ok()?;

							runtime.block_on(AgentClient::new(profile).voice(request)).ok()
						})
						.await;
					let _ = surface.update(cx, |s, cx| {
						s.apply_voice_response(&session, result, cx);
					});
				}

				cx.background_executor().timer(Duration::from_millis(100)).await;
			}

			let _ = surface.update(cx, |s, cx| {
				s.voice_task = None;

				cx.notify();
			});
		}));

		cx.notify();
	}

	fn prepare_voice_execution(
		&mut self,
		work: &EntityId,
		cx: &mut Context<'_, Self>,
		options: &mut AgentVoiceOptions,
	) {
		if self.is_new_conversation() {
			options.draft = Some(AgentVoiceDraft {
				cwd: self.draft_chat_folder().cloned(),
				project_id: self
					.workspace
					.new_conversation_workspace
					.as_deref()
					.map(EntityId::new)
					.transpose()
					.expect("saved Project identity"),
			});
		}
		if options.draft.is_some()
			|| self
				.conversation_record(work.as_str())
				.is_some_and(|item| item.codex_thread_id.is_none())
		{
			let mut execution = self.draft_profiles.execution.choice(work.as_str());

			execution.model =
				self.composer_model_value(cx).and_then(|value| ConversationModel::new(value).ok());
			execution.reasoning_effort = self
				.composer_effort_value(cx)
				.and_then(|value| ConversationReasoningEffort::new(value).ok());
			execution.service_tier = self.composer_speed(cx).map(|speed| speed.effective);

			if options.draft.is_some() {
				execution.permission_mode = Some(self.creation_permission_mode());
			}

			options.execution = Some(Box::new(execution));

			self.remember_composer_execution(cx);
		}
	}

	fn voice_sleep_handler(
		owner: WeakEntity<Self>,
		session: EntityId,
	) -> impl Fn(&mut App) + 'static {
		move |cx| {
			let _ = owner.update(cx, |s, cx| {
				if !s.voice.as_ref().is_some_and(|voice| voice.session == session) {
					return;
				}
				if s.voice_on_current_conversation() {
					s.feedback = Feedback::neutral("Live stopped because your Mac went to sleep.");
				}

				// Release local audio now. The call loop sends Stop for its own session.
				s.retire_voice_media();
				cx.notify();
			});
		}
	}

	fn poll_voice_media(&mut self, cx: &mut Context<Self>) -> Option<Option<AgentVoiceRequest>> {
		let voice = self.voice.as_mut()?;

		for _ in 0..128 {
			let Some(event) = voice.media.poll() else { break };

			match event["type"].as_str() {
				Some("offer") => {
					let offer = event["sdp"].as_str().and_then(|s| VoiceSdp::new(s.into()).ok())?;

					voice.signaling = true;
					voice.connection_status = "Connecting…".into();
					voice.request = Some(AgentVoiceRequest::Start {
						session_id: voice.session.clone(),
						work_id: voice.work.clone(),
						offer,
						options: voice.options.clone(),
					});
				},
				Some("connected") => voice.connected = true,
				Some("status") =>
					voice.connection_status =
						event["message"].as_str().unwrap_or("Connecting…").into(),
				Some("level") => {
					voice.levels.pop_front();
					voice
						.levels
						.push_back(event["level"].as_f64().unwrap_or_default().clamp(0., 1.) as f32);
				},
				Some("caption") => {
					update_caption(&event["event"], &mut voice.captions);
				},
				Some("error" | "ended") => {
					if event["type"] == "error" {
						frame_trace::voice_event("audio_failed");

						self.feedback = Feedback::error(
							event["message"].as_str().unwrap_or("Voice disconnected."),
						);
					}

					let _ = self.retire_voice_media();

					cx.notify();

					return None;
				},
				_ => {},
			}
		}

		let request = voice.request.take().or_else(|| {
			voice.signaling.then(|| AgentVoiceRequest::Poll { session_id: voice.session.clone() })
		});

		if let Some((work, history)) = self.history.take() {
			self.reconcile_voice_captions(&work, &history);

			self.history = Some((work, history));
		}

		cx.notify();

		Some(request)
	}

	fn apply_voice_response(
		&mut self,
		session: &EntityId,
		status: Option<AgentVoiceStatus>,
		cx: &mut Context<Self>,
	) {
		if !self.voice.as_ref().is_some_and(|voice| &voice.session == session) {
			return;
		}

		if let Some(status) = status {
			self.apply_voice_status(status, cx);
		} else {
			// Signaling can disconnect while WebRTC still sends microphone audio.
			// Dropping media stops local capture; the loop then stops this exact session.
			self.feedback = Feedback::error(
				self.retire_voice_media()
					.unwrap_or_else(|| "Connection lost. Voice stopped.".into()),
			);

			cx.notify();
		}
	}

	fn apply_voice_status(&mut self, status: AgentVoiceStatus, cx: &mut Context<Self>) {
		let Some(voice) = self.voice.as_mut().filter(|v| v.session == status.session_id) else {
			return;
		};

		match status.phase {
			AgentVoicePhase::Connecting => {
				voice.request = Some(AgentVoiceRequest::Poll { session_id: voice.session.clone() });
			},
			AgentVoicePhase::Ready => {
				if let Some(message) = status.message {
					self.feedback = Feedback::warning(message.as_str());
				}

				if !voice.answered
					&& let Some(answer) = status.answer
				{
					voice.answered = voice
						.media
						.command(serde_json::json!({"operation":"answer","sdp":answer.as_str()}));
				}
			},
			AgentVoicePhase::Ended | AgentVoicePhase::Failed => {
				if let Some(message) = status.message {
					self.feedback = if status.phase == AgentVoicePhase::Failed {
						Feedback::error(message.as_str())
					} else {
						Feedback::neutral(message.as_str())
					};
				}

				let _ = self.retire_voice_media();

				if status.phase == AgentVoicePhase::Failed {
					// Resume may have discovered the shared conversation lock.
					self.refresh(cx);
				}
			},
		}

		cx.notify();
	}

	pub(super) fn voice_owner(&self) -> Option<&str> {
		self.voice.as_ref().map(|voice| voice.work.as_str())
	}

	pub(super) fn voice_on_current_conversation(&self) -> bool {
		self.voice.as_ref().is_some_and(|voice| {
			!self.workspace.browsing
				&& self.native_agents.selected.is_none()
				&& self
					.selected
					.as_deref()
					.or(self.composer_manager.as_deref())
					.or(self.root_id().as_deref())
					== Some(voice.work.as_str())
		})
	}

	pub(super) fn background_voice_toolbar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
		let voice = self.voice.as_ref()?;

		if self.voice_on_current_conversation() {
			return None;
		}

		let work = voice.work.as_str();
		let label = self
			.snapshot
			.as_ref()
			.and_then(|s| s.work_items.iter().find(|item| item.id == work))
			.map(|item| self.work_label(item))
			.unwrap_or_else(|| "Conversation".into());

		Some(
			gpui::div()
				.id("background-voice")
				.debug_selector(|| "background-voice".into())
				.w_full()
				.flex_none()
				.flex()
				.items_center()
				.gap_2()
				.px_3()
				.py_2()
				.child(self.composer_control(
					"voice-return",
					format!("Voice: {label}"),
					"Return to voice conversation",
					|s, cx| {
						if let Some(work) = s.voice_owner().map(str::to_owned) {
							s.open_page(&work, cx);
						}
					},
					cx,
				))
				.child(gpui::div().flex_1())
				.children(self.voice_toolbar(cx))
				.into_any_element(),
		)
	}

	pub(super) fn voice_controls(
		&self,
		window: &mut Window,
		cx: &mut Context<Self>,
	) -> Option<AnyElement> {
		if !self.voice_on_current_conversation() {
			return None;
		}

		let voice = self.voice.as_ref()?;

		if !voice.connected {
			return Some(
				gpui::div()
					.id("voice-waiting")
					.debug_selector(|| "voice-waiting".into())
					.h(gpui::px(BODY_LINE_HEIGHT + 10.))
					.flex()
					.items_center()
					.justify_center()
					.text_size(typography::text_size(11.))
					.role(Role::Status)
					.w_full()
					.min_w_0()
					.text_color(crate::ui_theme::rgb(TEXT_MUTED))
					.aria_label("Connecting voice (microphone off)")
					.child(ui_loading::loading(""))
					.into_any_element(),
			);
		}

		Some(Self::microphone_waveform(
			"live-waveform",
			"Live microphone waveform",
			&voice.levels,
			voice.muted,
			window,
			cx,
		))
	}

	pub(super) fn microphone_waveform(
		id: &'static str,
		label: &'static str,
		levels: &std::collections::VecDeque<f32>,
		inactive: bool,
		window: &mut Window,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let panel = gpui::div()
			.id(id)
			.debug_selector(move || id.into())
			.role(Role::Image)
			.aria_label(if inactive { "Microphone inactive" } else { label })
			.w_full()
			.min_w_0()
			.h(gpui::px(BODY_LINE_HEIGHT + 10.))
			.px(gpui::px(8.))
			.overflow_hidden()
			.flex()
			.items_center()
			.justify_center()
			.gap(gpui::px(2.));
		let amplitudes: [f32; 7] = array::from_fn(|i| {
			let level = levels.iter().rev().nth(i).copied().unwrap_or_default();

			ui_motion::value(
				(id, i),
				if inactive { 0. } else { 22. * microphone_meter_level(level) },
				window,
				cx,
			)
		});

		panel
			.child(
				gpui::canvas(
					|_, _, _| (),
					move |bounds, _, window, _| {
						let width = f32::from(bounds.size.width);
						let count = ((width + 2.) / 4.5).floor().max(1.) as usize;
						let stride =
							if count > 1 { (width - 2.5) / (count - 1) as f32 } else { 0. };

						for i in 0..count {
							let distance = if count > 1 {
								(2. * i as f32 / (count - 1) as f32 - 1.).abs()
							} else {
								0.
							};
							let envelope = 0.25 + 0.75 * (1. - distance).powf(0.7);
							let height =
								2. + amplitudes[(distance * 6.).round() as usize] * envelope;
							let alpha = if inactive { 0.35 } else { 0.3 + 0.7 * envelope };
							let color = crate::ui_theme::rgba(
								((if inactive { TEXT_MUTED } else { BLUE }) << 8)
									| (alpha * 255.) as u32,
							);
							let bar = Bounds::new(
								bounds.origin
									+ gpui::point(
										gpui::px(i as f32 * stride),
										(bounds.size.height - gpui::px(height)) / 2.,
									),
								gpui::size(gpui::px(2.5), gpui::px(height)),
							);

							window.paint_quad(gpui::fill(bar, color).corner_radii(gpui::px(1.25)));
						}
					},
				)
				.w_full()
				.h_full(),
			)
			.into_any_element()
	}

	pub(super) fn voice_toolbar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
		let voice = self.voice.as_ref()?;
		let label = if !voice.connected {
			voice.connection_status.as_str()
		} else if voice.muted {
			"Microphone muted"
		} else {
			"Live"
		};

		Some(
			gpui::div()
				.flex_none()
				.flex()
				.items_center()
				.gap(gpui::px(8.))
				.text_size(typography::text_size(11.))
				.text_color(crate::ui_theme::rgb(TEXT_MUTED))
				.child(
					gpui::div()
						.id("voice-status")
						.role(Role::Status)
						.aria_label(label.to_owned())
						.when(voice.connected && voice.muted, |view| view.child(label.to_owned())),
				)
				.children(voice.connected.then(|| {
					self.composer_control(
						"voice-mute",
						if voice.muted { "Unmute" } else { "Mute" }.into(),
						"Toggle microphone",
						|s, cx| {
							if let Some(voice) = &mut s.voice {
								let muted = !voice.muted;

								if voice
									.media
									.command(serde_json::json!({"operation":"mute","muted":muted}))
								{
									voice.muted = muted;
								} else {
									s.feedback =
										Feedback::error(s.retire_voice_media().unwrap_or_else(
											|| "Microphone control failed. Voice stopped.".into(),
										));
								}
							}

							cx.notify();
						},
						cx,
					)
				}))
				.child(self.composer_control(
					"voice-end",
					if voice.connected { "End" } else { "Cancel" }.into(),
					"End voice call and continue work",
					|s, cx| {
						let _ = s.retire_voice_media();

						s.load_history(cx);
						cx.notify();
					},
					cx,
				))
				.into_any_element(),
		)
	}

	fn retire_voice_media(&mut self) -> Option<String> {
		let mut failure = None;

		if let Some(mut voice) = self.voice.take() {
			// Only drain existing media. A queued permission grant must not start a new transport.
			failure = drain_caption_events(&mut voice.captions, || voice.media.poll_transport());

			for caption in &mut voice.captions {
				caption.complete = true;
			}

			voice.captions.retain(|caption| !caption.text.trim().is_empty());

			if !voice.captions.is_empty() {
				self.retired_voice_captions.push(CaptionHistory {
					session: voice.session,
					matched_receipts: voice.matched_receipts,
					work: voice.work,
					ended_at_micros: ui_time::now(),
					captions: voice.captions,
				});
			}
		}
		if let Some((work, history)) = self.history.take() {
			self.reconcile_voice_captions(&work, &history);

			self.history = Some((work, history));
		}

		failure
	}

	pub(super) fn reconcile_voice_captions(&mut self, work: &str, history: &AgentHistoryResult) {
		let AgentHistoryResult::Available { entries, .. } = history else { return };

		if self.retired_voice_captions.is_empty() {
			return;
		}

		let native = self.timeline.native.binding.as_ref().is_some_and(|b| b.work == work);
		let groups = history::groups(&self.timeline.native.entries);
		let ready = self.complete_native_voice_sessions(work, &groups);

		for call in self.retired_voice_captions.iter_mut().filter(|v| v.work.as_str() == work) {
			if native {
				if ready.contains(call.session.as_str())
					|| entries.iter().any(|e| {
						e.receipt.as_ref().is_some_and(|r| {
							r.voice_session_id.as_deref() == Some(call.session.as_str())
								&& r.voice.as_ref().is_some_and(|p| p.duration_ms.is_some())
						})
					}) {
					call.captions.clear();
				}
			} else {
				reconcile_captions(
					&call.session,
					&mut call.captions,
					&mut call.matched_receipts,
					entries,
				);
			}
		}

		self.retired_voice_captions.retain(|v| !v.captions.is_empty());
		// A save receipt is not a rendered timeline page. Keep active speech in
		// place for the whole call, even when storage has already accepted it.
	}

	fn complete_native_voice_sessions<'a>(
		&self,
		work: &str,
		groups: &'a [Conversation],
	) -> BTreeSet<&'a str> {
		if !self.timeline.native.binding.as_ref().is_some_and(|b| b.work == work) {
			return BTreeSet::new();
		}

		groups
			.iter()
			.filter_map(|group| {
				let first = &self.timeline.native.entries[group.indices[0]].content;

				(group.ended
					&& matches!(first, AgentTimelineContent::VoiceBoundary { kind, .. }
				if kind == "realtimeSessionStarted"))
				.then_some(group.session.as_str())
			})
			.collect()
	}

	pub(super) fn voice_presentation(
		&self,
		work: &str,
		session: &str,
	) -> Option<AgentVoicePresentation> {
		self.saved_delivery_entries(work)
			.into_values()
			.filter_map(|entry| entry.receipt.as_ref())
			.filter(|receipt| receipt.voice_session_id.as_deref() == Some(session))
			.find_map(|receipt| receipt.voice.clone())
	}

	fn saved_voice_records(
		&self,
		work: &str,
		entries: &[&AgentHistoryEntryDto],
		complete: &BTreeSet<&str>,
	) -> Vec<CompletedVoice> {
		if !self.timeline.native.binding.as_ref().is_some_and(|b| b.work == work) {
			return Vec::new();
		}

		history::saved_groups(entries)
			.into_iter()
			.filter_map(|(indices, text)| {
				let first = entries[indices[0]];
				let session = first.receipt.as_ref()?.voice_session_id.as_deref()?;

				if complete.contains(session) {
					return None;
				}

				let presentation = indices
					.into_iter()
					.filter_map(|index| entries[index].receipt.as_ref()?.voice.as_ref())
					.find(|presentation| presentation.duration_ms.is_some())?;

				Some(CompletedVoice {
					session: session.into(),
					at_micros: first.created_at_micros,
					text,
					presentation: Some(presentation.clone()),
				})
			})
			.collect()
	}

	pub(super) fn covered_voice_handoff(&self, work: &str, text: &str) -> bool {
		self.native_agents.selected.is_none()
			&& voice_tail(text).is_some_and(|tail| {
				let groups = history::groups(&self.timeline.native.entries);
				let entries = self.saved_delivery_entries(work).into_values().collect::<Vec<_>>();

				self.completed_voice_records(work, &groups, &entries)
					.iter()
					.any(|record| normalized(&record.text).ends_with(&tail))
			})
	}

	pub(super) fn active_voice_owns_session(&self, work: &str, session: &str) -> bool {
		self.voice
			.as_ref()
			.is_some_and(|v| v.work.as_str() == work && v.session.as_str() == session)
	}

	fn completed_voice_records(
		&self,
		work: &str,
		groups: &[Conversation],
		entries: &[&AgentHistoryEntryDto],
	) -> Vec<CompletedVoice> {
		let complete = self.complete_native_voice_sessions(work, groups);
		let mut records = self.saved_voice_records(work, entries, &complete);
		let retired = self
			.retired_voice_captions
			.iter()
			.filter(|v| {
				v.work.as_str() == work
					&& !complete.contains(v.session.as_str())
					&& !records.iter().any(|record| record.session == v.session.as_str())
			})
			.map(|call| CompletedVoice {
				session: call.session.as_str().into(),
				at_micros: call.ended_at_micros,
				text: call
					.captions
					.iter()
					.map(|c| format!("{}: {}", c.role, c.text))
					.collect::<Vec<_>>()
					.join("\n"),
				presentation: entries
					.iter()
					.filter_map(|entry| entry.receipt.as_ref())
					.filter(|receipt| {
						receipt.voice_session_id.as_deref() == Some(call.session.as_str())
					})
					.find_map(|receipt| receipt.voice.clone()),
			})
			.collect::<Vec<_>>();

		records.extend(retired);
		records.sort_by_key(|record| record.at_micros);

		records
	}

	fn completed_voice_block(
		&self,
		work: &str,
		record: CompletedVoice,
		cx: &mut Context<Self>,
	) -> VoiceBlock {
		let key = format!("saved-voice-{work}-{}", record.session);

		VoiceBlock {
			action: self.side_chat_response_action(&record.text, &key, cx),
			viewport: Some(self.voice_history_viewport(cx)),
			key,
			title: "Voice conversation".into(),
			text: record.text,
			presentation: record.presentation,
		}
	}

	pub(super) fn completed_voice_timeline(
		&self,
		work: &str,
		summary: &[AgentTimelineContent],
		entries: &[AgentTimelineEntry],
		groups: &[Conversation],
		cx: &mut Context<Self>,
	) -> VoiceTimeline {
		let mut voice = VoiceTimeline::default();

		if self.native_agents.selected.is_some() {
			return voice;
		}

		let saved = self.saved_delivery_entries(work).into_values().collect::<Vec<_>>();
		let records = self.completed_voice_records(work, groups, &saved);

		if records.is_empty() {
			return voice;
		}

		let items =
			summary.iter().chain(entries.iter().map(|entry| &entry.content)).collect::<Vec<_>>();
		let mut turn_times = saved
			.iter()
			.filter_map(|entry| {
				let receipt = entry.receipt.as_ref()?;

				(receipt.event_kind == "user_message" && entry.created_at_micros > 0)
					.then_some((receipt.delivered_turn_id.as_deref()?, entry.created_at_micros))
			})
			.collect::<BTreeMap<_, _>>();

		for item in &items {
			if let AgentTimelineContent::TurnBoundary {
				turn_id, started_at_micros: Some(at), ..
			} = item
				&& *at > 0
			{
				turn_times.insert(turn_id, *at);
			}
		}

		let transcripts: Vec<_> = records.iter().map(|record| normalized(&record.text)).collect();
		let tails: Vec<_> = items
			.iter()
			.enumerate()
			.filter_map(|(index, item)| {
				let AgentTimelineContent::Item { kind, text, attachments, .. } = item else {
					return None;
				};

				if kind != "userMessage" || !attachments.is_empty() {
					return None;
				}

				let tail = voice_tail(text)?;
				let mut matches = transcripts
					.iter()
					.enumerate()
					.filter(|(_, transcript)| transcript.ends_with(&tail));
				let (record, _) = matches.next()?;

				matches.next().is_none().then_some((record, index))
			})
			.collect();

		for (record_index, record) in records.into_iter().enumerate() {
			voice.fallback_sessions.insert(record.session.clone());

			let position = groups
				.iter()
				.find(|group| group.session == record.session)
				.map(|group| summary.len() + group.indices[0])
				.or_else(|| {
					let mut positions = tails.iter().filter(|(owner, _)| *owner == record_index);
					let (_, index) = positions.next()?;

					positions.next().is_none().then_some(*index)
				})
				.or_else(|| {
					items.iter().position(|item| match item {
						AgentTimelineContent::Item { turn_id, .. }
						| AgentTimelineContent::TurnBoundary { turn_id, .. } => turn_times
							.get(turn_id.as_str())
							.is_some_and(|at| *at > record.at_micros),
						_ => false,
					})
				})
				.unwrap_or(items.len());

			voice
				.rows
				.entry(position)
				.or_default()
				.push(self.completed_voice_block(work, record, cx).into_any_element());
		}

		voice
	}

	pub(super) fn live_chat_caption(
		&self,
		work: &str,
		cx: &mut Context<Self>,
	) -> Option<AnyElement> {
		let completed = if self.timeline.native.binding.as_ref().is_some_and(|b| b.work == work) {
			Vec::new()
		} else {
			let saved = self.saved_delivery_entries(work).into_values().collect::<Vec<_>>();

			self.completed_voice_records(work, &[], &saved)
		};
		let captions = self
			.voice
			.as_ref()
			.filter(|v| v.work.as_str() == work)
			.into_iter()
			.flat_map(|v| &v.captions);
		// Keep arrival order across completion and interruption. Sorting unfinished
		// speakers moves an interruption above the reply it interrupted.
		let captions = presentation_captions(captions);

		if captions.is_empty() && completed.is_empty() {
			return None;
		}

		Some(
			gpui::div()
				.debug_selector(|| "live-voice-captions".into())
				.gap(gpui::px(MESSAGE_GAP))
				.flex()
				.flex_col()
				.children(
					completed
						.into_iter()
						.map(|record| self.completed_voice_block(work, record, cx)),
				)
				.children(captions.into_iter().map(|caption| {
					agent_surface::speech_bubble(
						caption.role,
						&caption.text,
						&caption.key,
						Some(
							StreamingText::caption(caption.text.clone(), caption.key.clone())
								.into_any_element(),
						),
					)
					.debug_selector({
						let key = caption.key.clone();

						move || format!("voice-caption-{key}")
					})
					.into_any_element()
				}))
				.into_any_element(),
		)
	}

	pub(super) fn live_voice_scroll_observer(
		&self,
		work: &str,
		cx: &Context<Self>,
	) -> Option<AnyElement> {
		let voice = self.voice.as_ref().filter(|v| v.work.as_str() == work && v.follow)?;
		let session = voice.session.clone();
		let scroll = self.timeline.scroll.get(work)?.clone();
		let surface = cx.entity().downgrade();

		Some(
			gpui::canvas(
				|_, _, _| {},
				move |_, _, _, cx| {
					// The new scroll range is available only after layout. A final wrapped
					// line can grow after the render-time follow check has already settled.
					if (scroll.offset().y + scroll.max_offset().y).abs() > gpui::px(0.5) {
						let surface = surface.clone();
						let session = session.clone();

						cx.defer(move |cx| {
							let _ = surface.update(cx, |s, cx| {
								if s.voice.as_ref().is_some_and(|v| {
									v.session == session
										&& v.follow
										&& s.selected.as_deref() == Some(v.work.as_str())
								}) {
									cx.notify();
								}
							});
						});
					}
				},
			)
			.absolute()
			.inset_0()
			.into_any_element(),
		)
	}

	pub(super) fn follow_voice_scroll(&self, window: &mut Window, cx: &mut Context<Self>) {
		let Some(v) = self
			.voice
			.as_ref()
			.filter(|v| v.follow && self.selected.as_deref() == Some(v.work.as_str()))
		else {
			return;
		};
		let Some(scroll) = self.timeline.scroll.get(v.work.as_str()) else {
			return;
		};
		let current = f32::from(scroll.offset().y);
		let target = -f32::from(scroll.max_offset().y);

		if (target - current).abs() > 0.5 {
			let reduced = ui_motion::reduced();
			let next = if reduced { target } else { current + (target - current) * 0.24 };

			scroll.set_offset(gpui::point(gpui::px(0.), gpui::px(next)));

			if !reduced {
				ui_motion::request_frame(window, cx);
			}

			cx.notify();
		}
	}

	pub(super) fn set_voice_follow(&mut self, following: bool) {
		if let Some(voice) = &mut self.voice {
			voice.follow = following;
		}
	}
}

pub(crate) fn capture_inputs(window: &Window) -> Result<Vec<String>, String> {
	const UNAVAILABLE: &str = "Could not list microphones. Reopen to try again.";

	let unavailable = || UNAVAILABLE.to_owned();
	let mut media = Media::new(window).map_err(|()| unavailable())?;

	if !media.command(serde_json::json!({"operation":"devices"})) {
		return Err(unavailable());
	}

	let event = media.poll().filter(|event| event["type"] == "devices").ok_or_else(unavailable)?;

	if let Some(message) = event["message"].as_str() {
		return Err(message.to_owned());
	}

	let inputs = event["inputs"].as_array().ok_or_else(unavailable)?;

	Ok(inputs.iter().filter_map(|input| input.as_str().map(str::to_owned)).collect())
}

fn microphone_meter_level(rms: f32) -> f32 {
	// Display speech between -42 and -12 dBFS. This floor affects only the meter;
	// captured PCM still reaches dictation unchanged.
	let decibels = 20. * rms.max(0.000_001).log10();

	((decibels + 42.) / 30.).clamp(0., 1.)
}

fn normalized(text: &str) -> String {
	text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn voice_tail(text: &str) -> Option<String> {
	if history::delegation(text)?.source != "transcript_tail_flush" {
		return None;
	}

	let tail = normalized(&history::handoff(text)?);

	(!tail.is_empty()).then_some(tail)
}

fn presentation_captions<'a>(captions: impl Iterator<Item = &'a Caption>) -> Vec<Caption> {
	let mut rows: Vec<Caption> = Vec::new();

	for caption in captions.filter(|caption| !caption.text.is_empty()) {
		if let Some(previous) = rows.last_mut().filter(|previous| previous.role == caption.role) {
			previous.text.push_str("\n\n");
			previous.text.push_str(&caption.text);

			previous.complete = caption.complete;
		} else {
			rows.push(caption.clone());
		}
	}

	rows
}

fn reconcile_captions(
	session: &EntityId,
	captions: &mut Vec<Caption>,
	matched: &mut BTreeSet<i64>,
	entries: &[AgentHistoryEntryDto],
) {
	captions.retain(|caption| {
		if !caption.complete {
			return true;
		}
		if caption.text.is_empty() {
			return false;
		}

		let found = entries.iter().find(|entry| {
			!matched.contains(&entry.id)
				&& entry.kind == caption.role
				&& entry.text.trim() == caption.text.trim()
				&& entry.receipt.as_ref().is_some_and(|receipt| {
					receipt.voice_session_id.as_deref() == Some(session.as_str())
						&& receipt.event_kind == format!("voice_{}", caption.role)
						&& receipt.disposed
				})
		});

		if let Some(entry) = found {
			matched.insert(entry.id);

			false
		} else {
			true
		}
	});
}

/// Consume queued text and retain the first failure before releasing the media object.
/// The native mailbox has a 128-event bound; retirement never waits for more input.
fn drain_caption_events(
	captions: &mut Vec<Caption>,
	mut poll: impl FnMut() -> Option<Value>,
) -> Option<String> {
	let mut failure = None;

	for _ in 0..128 {
		let Some(event) = poll() else { break };

		if event["type"] == "caption" {
			update_caption(&event["event"], captions);
		} else if event["type"] == "error" && failure.is_none() {
			failure = event["message"].as_str().map(str::to_owned);
		}
	}

	failure
}

fn append_caption_delta(event: &Value, captions: &mut Vec<Caption>, role: &'static str) {
	let Some(delta) = event.pointer("/item/text").and_then(Value::as_str) else { return };

	if delta.is_empty() {
		return;
	}
	// WebRTC emits both flat transcript events and identified turn events.
	// Once a turn owns this speaker, its deltas are the only append source.
	if captions.iter().any(|c| c.role == role && !c.complete && !c.turn.is_empty()) {
		return;
	}
	if !captions.iter().any(|c| c.role == role && !c.complete) {
		captions.push(Caption {
			key: agent_surface::unique_command(),
			complete: false,
			turn: String::new(),
			role,
			text: String::new(),
		});
	}

	let caption = captions
		.iter_mut()
		.rev()
		.find(|c| c.role == role && !c.complete)
		.expect("unfinished caption exists after insertion");

	caption.text.push_str(delta);

	bound_caption(caption);
}

/// Keep each turn until history can replace it, including interleaved final updates.
fn update_caption(event: &Value, captions: &mut Vec<Caption>) {
	let kind = event["type"].as_str().unwrap_or_default();
	let added_role = match kind {
		"input_transcript.added" => Some("user"),
		"output_transcript.added" => Some("assistant"),
		_ => None,
	};

	if let Some(role) = added_role {
		append_caption_delta(event, captions, role);

		return;
	}

	let id = if kind == "turn.delta" {
		event["turn_id"].as_str()
	} else {
		event.pointer("/turn/id").and_then(Value::as_str)
	}
	.filter(|id| !id.is_empty());
	let role = match event.pointer("/turn/role").and_then(Value::as_str) {
		Some("user") => Some("user"),
		Some("assistant") => Some("assistant"),
		_ => None,
	};

	if kind == "turn.created" {
		let (Some(id), Some(role)) = (id, role) else { return };

		adopt_created_caption(id, role, captions);
	}
	// Frameless v3 finals can omit the turn ID, including a final with no deltas.
	if kind == "turn.done" && id.is_none() {
		let Some(role) = role else { return };
		let Some(text) = event.pointer("/turn/transcript").and_then(Value::as_str) else { return };

		if !captions.iter().any(|c| c.role == role && !c.complete) {
			if text.is_empty() {
				return;
			}

			captions.push(Caption {
				key: agent_surface::unique_command(),
				complete: false,
				turn: String::new(),
				role,
				text: String::new(),
			});
		}

		let caption = captions
			.iter_mut()
			.rev()
			.find(|c| c.role == role && !c.complete)
			.expect("unfinished caption exists after insertion");

		caption.text = text.into();
		caption.complete = true;

		bound_caption(caption);

		return;
	}

	let Some(id) = id else { return };

	if kind == "turn.done"
		&& !captions.iter().any(|c| c.turn == id)
		&& let Some(role) = role
	{
		if let Some(caption) =
			captions.iter_mut().rev().find(|c| c.turn.is_empty() && c.role == role && !c.complete)
		{
			// Some peers add identity only to the final.
			caption.turn = id.into();
		} else if event
			.pointer("/turn/transcript")
			.and_then(Value::as_str)
			.is_some_and(|text| !text.is_empty())
		{
			// The native parser also accepts a final when no delta was received.
			captions.push(Caption {
				key: agent_surface::unique_command(),
				complete: false,
				turn: id.into(),
				role,
				text: String::new(),
			});
		}
	}

	let Some(caption) = captions.iter_mut().find(|c| c.turn == id) else { return };

	if kind == "turn.done" {
		caption.complete = true;
	}

	match kind {
		"turn.created" | "turn.done" => {
			if let Some(text) = event.pointer("/turn/transcript").and_then(Value::as_str) {
				caption.text = text.into();
			}
		},
		"turn.delta" => caption.text.push_str(event["delta"].as_str().unwrap_or_default()),
		_ => return,
	}

	bound_caption(caption);
}

fn adopt_created_caption(id: &str, role: &'static str, captions: &mut Vec<Caption>) {
	if !captions.iter().any(|c| c.turn == id) {
		if let Some(caption) =
			captions.iter_mut().rev().find(|c| c.turn.is_empty() && c.role == role && !c.complete)
		{
			// Adopt provisional text; the creation snapshot replaces that same caption.
			caption.turn = id.into();
		} else {
			captions.push(Caption {
				key: agent_surface::unique_command(),
				complete: false,
				turn: id.into(),
				role,
				text: String::new(),
			});
		}
	}
}

fn bound_caption(caption: &mut Caption) {
	// Match persisted voice tails so history can replace the live caption.
	let mut start = caption.text.len().saturating_sub(32_768);

	while !caption.text.is_char_boundary(start) {
		start += 1;
	}

	caption.text.drain(..start);
}

#[cfg(test)]
mod tests {

	use std::thread;

	#[cfg(test)] use gpui::AppContext as _;
	use gpui::{
		EntityInputHandler as _, Focusable as _, InteractiveElement as _, ParentElement,
		Styled as _,
	};
	use raw_window_handle as _;

	#[cfg(any(all(target_os = "macos", not(test)), any(not(target_os = "macos"), test)))]
	use crate::shell::agent_surface::voice::Media;
	#[cfg(test)] use crate::shell::agent_surface::voice::{Entity, Render};
	use crate::{
		shell::{
			agent_surface,
			agent_surface::{
				native_timeline,
				native_timeline::{Binding, Timeline},
				voice::{
					self, AgentHistoryResult, AgentSurface, AgentVoicePhase, AgentVoiceRequest,
					Caption, Context, EntityId, IntoElement, VoiceUi, Window, history,
				},
				wire_test_support,
			},
		},
		ui_feedback::Tone,
	};
	use decodex_protocol::{AgentTimelineContent, AgentTimelineEntry, AgentVoicePresentation};

	struct VoiceComposerView(Entity<AgentSurface>);

	struct VoiceToolbarView(Entity<AgentSurface>);

	struct VoiceHistoryView(Entity<AgentSurface>);
	impl Render for VoiceHistoryView {
		fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
			self.0.update(cx, |s, cx| {
				let work = s
					.snapshot
					.as_ref()
					.unwrap()
					.work_items
					.iter()
					.find(|w| Some(&w.id) == s.selected.as_ref())
					.unwrap()
					.clone();

				gpui::div()
					.w_full()
					.debug_selector(|| "voice-test-history".into())
					.child(s.history_panel(&work, cx))
			})
		}
	}

	impl Render for VoiceComposerView {
		fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
			self.0.update(cx, |s, cx| s.render_composer_capsule(false, window, cx))
		}
	}

	impl Render for VoiceToolbarView {
		fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
			self.0.update(cx, |s, cx| gpui::div().children(s.voice_toolbar(cx)))
		}
	}

	fn completed_records(surface: &AgentSurface) -> Vec<super::CompletedVoice> {
		let entries = surface.saved_delivery_entries("agent").into_values().collect::<Vec<_>>();
		let groups = history::groups(&surface.timeline.native.entries);

		surface.completed_voice_records("agent", &groups, &entries)
	}

	#[test]
	fn microphone_meter_ignores_quiet_noise_and_keeps_speech_dynamics() {
		for rms in [0., 0.000_1, 0.001, 0.003, 0.007] {
			assert_eq!(super::microphone_meter_level(rms), 0.);
		}

		let quiet = super::microphone_meter_level(0.02);
		let normal = super::microphone_meter_level(0.06);
		let loud = super::microphone_meter_level(0.15);

		assert!(quiet > 0. && quiet < normal && normal < loud && loud < 1.);
		assert_eq!(super::microphone_meter_level(1.), 1.);
	}

	#[gpui::test]
	fn snapshot_refresh_keeps_unpublished_live_but_stops_removed_or_archived_owners(
		cx: &mut gpui::TestAppContext,
	) {
		for transition in ["draft", "removed", "archived"] {
			let surface = cx.new(AgentSurface::new);

			surface.update(cx, |s, cx| {
				s.visual_workspace_fixture(cx);

				if transition == "draft" {
					s.new_project_agent(None, cx);
				}

				let owner = s.selected.clone().unwrap();

				s.prepare_voice_ui(
					Default::default(),
					Media,
					&EntityId::new("snapshot-live").unwrap(),
					EntityId::new(&owner).unwrap(),
				);

				let mut next = s.snapshot.clone().unwrap();

				match transition {
					"removed" => next.work_items.retain(|work| work.id != owner),
					"archived" => {
						next.archived_work_ids.insert(owner.clone());
					},
					_ => assert!(!next.work_items.iter().any(|work| work.id == owner)),
				}

				s.apply_refreshed_snapshot(
					Ok(decodex_protocol::AgentSnapshotResult::Available(next)),
					cx,
				);

				assert_eq!(s.voice_owner(), (transition == "draft").then_some(owner.as_str()));

				if transition == "draft" {
					let next = s.snapshot.clone().unwrap();

					s.apply_refreshed_snapshot(
						Ok(decodex_protocol::AgentSnapshotResult::Available(next)),
						cx,
					);

					assert_eq!(s.voice_owner(), Some(owner.as_str()));
				}

				s.stop_voice(cx);
			});
		}
	}

	#[gpui::test]
	fn first_voice_click_uses_the_selected_assistant_or_new_chat(cx: &mut gpui::TestAppContext) {
		for (assistant, project) in [(true, None), (false, None), (false, Some("first-project"))] {
			let (_root, profile, server) = wire_test_support::fixture(|_| async {});

			server.join().unwrap();

			let (view, visual) =
				cx.add_window_view(|_, cx| VoiceComposerView(cx.new(AgentSurface::new)));
			let surface = view.read_with(visual, |view, _| view.0.clone());
			let owner = surface.update(visual, |s, cx| {
				s.visual_workspace_fixture(cx);
				s.visual_personal_navigation(cx);

				s.profile = Some(profile);

				if assistant {
					s.open_assistant(cx);
				} else {
					let snapshot = s.snapshot.as_mut().unwrap();

					snapshot.work_items.clear();
					snapshot.agents.clear();

					*snapshot.assistant = Default::default();
					s.selected = None;
					s.composer_manager = None;

					assert!(s.root_id().is_none());

					s.new_project_agent(project, cx);

					let action = s.build_submission("First input", cx).unwrap();
					let decodex_protocol::AgentActionDto::NewConversation {
						project_id,
						work_id,
						cwd,
						..
					} = action
					else {
						panic!("first text uses an ordinary chat draft")
					};

					assert_eq!(project_id.as_ref().map(EntityId::as_str), project);
					assert_eq!(Some(work_id.as_str()), s.selected.as_deref());
					assert_eq!(s.composer_manager, s.selected);
					assert!(cwd.is_none());
				}

				cx.notify();

				s.selected.clone().unwrap()
			});

			visual.update(crate::ui_frame::draw_current_frame);

			let button = visual.debug_bounds("composer-send").expect("Live action");

			visual.simulate_click(button.center(), Default::default());
			surface.read_with(visual, |s, _| {
				// The test has no signed media host. Its error proves the click reached Live.
				assert_eq!(s.feedback.message, "Voice requires the current signed Decodex app.");
				assert_eq!(s.selected.as_ref(), Some(&owner));
				assert_eq!(owner == "agent", assistant);
				assert_eq!(s.is_new_conversation(), !assistant);
			});
		}
	}

	#[gpui::test]
	fn connecting_voice_has_no_active_waveform_or_microphone_control(
		cx: &mut gpui::TestAppContext,
	) {
		let (view, visual) = cx.add_window_view(|_, cx| {
			let surface = cx.new(AgentSurface::new);

			surface.update(cx, |s, _| {
				s.selected = Some("agent".into());

				s.prepare_voice_ui(
					Default::default(),
					Media,
					&EntityId::new("waiting").unwrap(),
					EntityId::new("agent").unwrap(),
				)
			});

			VoiceComposerView(surface)
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("voice-waiting").is_some());
		assert!(visual.debug_bounds("live-waveform").is_none());
		assert!(visual.debug_bounds("composer-voice-mute").is_none());
		assert!(visual.debug_bounds("composer-voice-end").is_some());

		view.update(visual, |v, cx| {
			v.0.update(cx, |s, cx| {
				s.voice.as_mut().unwrap().connected = true;

				cx.notify();
			});

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("voice-waiting").is_none());
		assert!(visual.debug_bounds("live-waveform").is_some());
		assert!(visual.debug_bounds("composer-voice-mute").is_some());
	}

	#[gpui::test]
	fn voice_follow_tracks_layout_growth_and_preserves_manual_reading(
		cx: &mut gpui::TestAppContext,
	) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		visual.simulate_resize(gpui::size(gpui::px(900.), gpui::px(400.)));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);

			s.workspace.graph_visible = false;

			s.timeline.voice_min_height.entry("agent".into()).or_default().set(10_000.);
			s.prepare_voice_ui(
				Default::default(),
				Media,
				&EntityId::new("call").unwrap(),
				EntityId::new("agent").unwrap(),
			);

			assert_eq!(s.timeline.voice_min_height["agent"].get(), 0.);

			s.voice.as_mut().unwrap().captions = vec![Caption {
				key: "growing".into(),
				turn: "growing".into(),
				role: "assistant",
				complete: false,
				text: "Hello".into(),
			}];

			cx.notify();
		});

		thread::sleep(std::time::Duration::from_millis(240));

		for _ in 0..50 {
			visual.update(crate::ui_frame::draw_current_frame);
		}

		surface.update(visual, |s, cx| {
			s.voice.as_mut().unwrap().captions[0].text =
				"A long reply that wraps over multiple lines. ".repeat(80);

			cx.notify();
		});

		thread::sleep(std::time::Duration::from_millis(150));

		for _ in 0..60 {
			visual.update(crate::ui_frame::draw_current_frame);
		}

		surface.update(visual, |s, cx| {
			let scroll = &s.timeline.scroll["agent"];

			assert!(scroll.max_offset().y > gpui::px(100.));
			assert!(
				(scroll.offset().y + scroll.max_offset().y).abs() < gpui::px(1.),
				"new wrapped lines must remain visible"
			);

			s.scroll_history(
				&gpui::ScrollEvent {
					delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(100.))),
					..Default::default()
				},
				None,
				cx,
			);

			assert!(!s.voice.as_ref().unwrap().follow);
		});

		let before = surface.read_with(visual, |s, _| s.timeline.scroll["agent"].offset());

		surface.update(visual, |s, cx| {
			s.voice.as_mut().unwrap().captions[0].text.push_str(&"More speech. ".repeat(80));
			cx.notify();
		});

		thread::sleep(std::time::Duration::from_millis(150));

		for _ in 0..10 {
			visual.update(crate::ui_frame::draw_current_frame);
		}

		surface.read_with(visual, |s, _| assert_eq!(s.timeline.scroll["agent"].offset(), before));
	}

	#[gpui::test]
	fn native_history_renders_one_caption_block_and_keeps_interruption_order(
		cx: &mut gpui::TestAppContext,
	) {
		let (view, visual) = cx.add_window_view(voice_history_fixture);
		let surface = view.read_with(visual, |v, _| v.0.clone());

		for width in [360., 1_000.] {
			visual.simulate_resize(gpui::size(gpui::px(width), gpui::px(1_200.)));
			surface.update(visual, |s, cx| {
				s.voice.as_mut().unwrap().captions.clear();
				cx.notify();
			});
			visual.update(crate::ui_frame::draw_current_frame);

			let baseline = visual.debug_bounds("voice-test-history").unwrap().size.height;

			surface.update(visual, |s, cx| {
				s.voice.as_mut().unwrap().captions = [
					("first", "user", true, "Count to ten"),
					("reply", "assistant", false, "One, two, three"),
					("interrupt", "user", false, "Stop"),
				]
				.into_iter()
				.map(|(key, role, complete, text)| Caption {
					key: key.into(),
					turn: key.into(),
					role,
					complete,
					text: text.into(),
				})
				.collect();

				cx.notify();
			});

			for completed in [false, true] {
				surface.update(visual, |s, cx| {
					s.voice.as_mut().unwrap().captions[1].complete = completed;

					cx.notify();
				});

				visual.update(crate::ui_frame::draw_current_frame);

				let first = visual.debug_bounds("voice-caption-first").unwrap();
				let reply = visual.debug_bounds("voice-caption-reply").unwrap();
				let interrupt = visual.debug_bounds("voice-caption-interrupt").unwrap();

				assert!(
					first.bottom() + gpui::px(crate::ui_theme::MESSAGE_GAP) <= reply.top()
						&& reply.bottom() + gpui::px(crate::ui_theme::MESSAGE_GAP)
							<= interrupt.top(),
					"Completion must not reorder or overlap speech"
				);

				let block = visual.debug_bounds("live-voice-captions").unwrap();
				let total = visual.debug_bounds("voice-test-history").unwrap().size.height;

				assert!(
					total - baseline
						<= block.size.height + gpui::px(crate::ui_theme::MESSAGE_GAP + 1.),
					"The native history must not insert the live block twice"
				);
				assert!(block.right() <= gpui::px(width + 1.));

				surface.update(visual, |s, cx| {
					let work = s.voice.as_ref().unwrap().work.as_str().to_owned();

					s.reconcile_voice_captions(&work, &saved_voice_history(Some("call")));

					s.timeline.native.entries = vec![decodex_protocol::AgentTimelineEntry {
						position: 0,
						content: decodex_protocol::AgentTimelineContent::Speech {
							item_id: "saved".into(),
							session_id: "call".into(),
							role: "user".into(),
							text: "Count to ten".into(),
							truncated: false,
						},
					}];

					cx.notify();
				});

				visual.update(crate::ui_frame::draw_current_frame);

				assert_eq!(
					visual.debug_bounds("voice-caption-first").unwrap().origin,
					first.origin,
					"History refresh must not move active speech"
				);
				assert!(
					visual.debug_bounds("voice-history-block").is_none(),
					"Do not insert a second live representation from native history"
				);
			}
		}
	}

	fn voice_history_fixture(
		_: &mut gpui::Window,
		cx: &mut gpui::Context<VoiceHistoryView>,
	) -> VoiceHistoryView {
		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, cx| {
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

			let id = work.id.clone();
			let mut timeline = Timeline::default();

			assert!(timeline.replace(
				Binding { work: id.clone(), thread: "thread".into(), account: "account".into() },
				decodex_protocol::AgentTimelinePage {
					scheduled_followup_turns: Default::default(),
					terminal_turns: Default::default(),
					source_threads: Default::default(),
					thread_id: "thread".into(),
					entries: vec![],
					next_cursor: None,
					weather: Default::default(),
					thread_token_total: None,
					thread_token_breakdown: None,
					thread_metrics: None,
					safety_buffering_turn_id: None,
					observed_activities: Vec::new(),
					active_realtime_session_at_page_start: None
				}
			));

			s.timeline.native = timeline;

			s.prepare_voice_ui(
				Default::default(),
				Media,
				&EntityId::new("call").unwrap(),
				EntityId::new(id).unwrap(),
			);
		});

		VoiceHistoryView(surface)
	}

	#[gpui::test]
	fn live_receipts_and_native_refresh_keep_speech_until_closed_history_is_ready(
		cx: &mut gpui::TestAppContext,
	) {
		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, cx| {
			s.prepare_voice_ui(
				Default::default(),
				Media,
				&EntityId::new("call").unwrap(),
				EntityId::new("agent").unwrap(),
			);

			s.timeline.native.binding =
				Some(crate::shell::agent_surface::native_timeline::Binding {
					work: "agent".into(),
					thread: "thread".into(),
					account: "account".into(),
				});

			voice::update_caption(
				&serde_json::json!({"type":"turn.done","turn":{"id":"u","role":"user","transcript":"Hello"}}),
				&mut s.voice.as_mut().unwrap().captions,
			);

			let key = s.voice.as_ref().unwrap().captions[0].key.clone();

			s.reconcile_voice_captions("agent", &saved_voice_history(Some("call")));

			assert_eq!(s.voice.as_ref().unwrap().captions[0].key, key);

			s.timeline.native.entries.push(decodex_protocol::AgentTimelineEntry {
				position: 0,
				content: decodex_protocol::AgentTimelineContent::VoiceBoundary {
					item_id: "started".into(),
					session_id: "call".into(),
					kind: "realtimeSessionStarted".into(),
					outcome: None,
				},
			});
			s.timeline.native.entries.push(decodex_protocol::AgentTimelineEntry {
				position: 1,
				content: decodex_protocol::AgentTimelineContent::Speech {
					item_id: "speech".into(),
					session_id: "call".into(),
					role: "user".into(),
					text: "Hello".into(),
					truncated: false,
				},
			});
			s.reconcile_voice_captions("agent", &saved_voice_history(Some("call")));

			assert!(s.live_chat_caption("agent", cx).is_some());
			assert!(s.active_voice_owns_session("agent", "call"));
			assert!(!s.active_voice_owns_session("agent", "other-call"));
			assert!(!s.active_voice_owns_session("other-work", "call"));

			let _ = s.retire_voice_media();

			s.reconcile_voice_captions("agent", &saved_voice_history(Some("call")));

			assert!(
				completed_records(s).iter().any(|call| call.session == "call"),
				"Do not clear speech before the closed native group arrives"
			);

			s.timeline.native.entries.push(decodex_protocol::AgentTimelineEntry {
				position: 2,
				content: decodex_protocol::AgentTimelineContent::VoiceBoundary {
					item_id: "closed".into(),
					session_id: "call".into(),
					kind: "realtimeSessionClosed".into(),
					outcome: Some("ended".into()),
				},
			});

			let start = s.timeline.native.entries.remove(0);

			s.reconcile_voice_captions("agent", &saved_voice_history(Some("call")));

			assert!(
				!completed_records(s).is_empty(),
				"A partial native page must not discard the full retained call"
			);

			s.timeline.native.entries.insert(0, start);

			assert!(
				completed_records(s).is_empty(),
				"Native group and live text must switch on the same page"
			);

			s.reconcile_voice_captions("agent", &saved_voice_history(Some("call")));

			assert!(s.retired_voice_captions.is_empty());

			cx.notify();
		});
	}

	#[gpui::test]
	fn ending_empty_live_does_not_leave_a_retained_transcript_without_history(
		cx: &mut gpui::TestAppContext,
	) {
		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, cx| {
			s.prepare_voice_ui(
				Default::default(),
				Media,
				&EntityId::new("empty").unwrap(),
				EntityId::new("agent").unwrap(),
			);
			s.voice.as_mut().unwrap().captions.push(Caption {
				key: "blank".into(),
				turn: "blank".into(),
				role: "user",
				complete: false,
				text: " \n\u{3000}".into(),
			});
			s.retire_voice_media();

			assert!(s.retired_voice_captions.is_empty());
			assert!(s.live_chat_caption("agent", cx).is_none());
		});
	}

	#[gpui::test]
	fn voice_tail_flush_does_not_render_task_duration_but_preserves_failure(
		cx: &mut gpui::TestAppContext,
	) {
		let (view, visual) = cx.add_window_view(|_, cx| {
			VoiceHistoryView(cx.new(|cx| {
				let mut surface = AgentSurface::new(cx);

				surface.visual_workspace_fixture(cx);

				surface
			}))
		});
		let surface = view.read_with(visual, |v, _| v.0.clone());

		surface.update(visual,|s,cx|{
            s.visual_workspace_fixture(cx);

            let work = s.snapshot.as_mut().unwrap().work_items.iter_mut().find(|w|Some(&w.id)==s.selected.as_ref()).unwrap();

            work.codex_thread_id=Some("thread".into());
            s.timeline.native.binding=Some(crate::shell::agent_surface::native_timeline::Binding {work:work.id.clone(),thread:"thread".into(),account:"account".into()});
            s.timeline.native.entries=vec![
                decodex_protocol::AgentTimelineEntry {position:0, content:decodex_protocol::AgentTimelineContent::Speech {item_id:"speech".into(),session_id:"call".into(),role:"user".into(),text:"Hello".into(),truncated:false}},
                decodex_protocol::AgentTimelineEntry {position:1, content:decodex_protocol::AgentTimelineContent::VoiceBoundary {item_id:"closed".into(),session_id:"call".into(),kind:"realtimeSessionClosed".into(),outcome:Some("ended".into())}},
                decodex_protocol::AgentTimelineEntry {position:2, content:decodex_protocol::AgentTimelineContent::Item {turn_id:"tail".into(),item_id:"input".into(),kind:"userMessage".into(),phase:None,text:"<realtime_delegation><source>transcript_tail_flush</source><input>Session ended</input><transcript_delta>user: Hello</transcript_delta></realtime_delegation>".into(),attachments:vec![],activity:None,collaboration:None,truncated:false}},
                decodex_protocol::AgentTimelineEntry {position:3, content:decodex_protocol::AgentTimelineContent::TurnBoundary { started_at_micros: None,turn_id:"tail".into(),completed:true,status:Some("completed".into()),error:None,duration_ms:Some(0),usage:None,timing: None, usage_summary:None}},
            ];
            cx.notify();
        });

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("voice-history-block").is_some());
		assert!(
			visual.debug_bounds("native-turn-metrics").is_none(),
			"A transcript flush is not a timed user task"
		);

		surface.update(visual, |s, cx| {
			if let decodex_protocol::AgentTimelineContent::TurnBoundary { status, .. } =
				&mut s.timeline.native.entries[3].content
			{
				*status = Some("failed".into());
			}

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(
			visual.debug_bounds("native-turn-metrics").is_some(),
			"Actual failed turns must remain visible"
		);
	}

	#[gpui::test]
	fn starting_media_retires_availability_feedback(cx: &mut gpui::TestAppContext) {
		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, cx| {
			s.feedback = crate::ui_feedback::Feedback::neutral("Checking voice availability…");

			s.prepare_voice_ui(
				Default::default(),
				Media,
				&EntityId::new("call").unwrap(),
				EntityId::new("agent").unwrap(),
			);

			assert!(s.feedback.is_empty());
			assert_eq!(s.voice.as_ref().unwrap().connection_status, "Preparing audio…");

			let _ = s.retire_voice_media();

			assert!(
				s.feedback.is_empty(),
				"Ending the call must not resurrect availability feedback"
			);

			cx.notify();
		});
	}

	#[gpui::test]
	fn voice_feedback_distinguishes_failure_from_notices_and_normal_end(
		cx: &mut gpui::TestAppContext,
	) {
		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, cx| {
			s.composer.update(cx, |input, cx| input.set_content("Unsent draft", cx));

			for (phase, tone, ended) in [
				(AgentVoicePhase::Ready, Tone::Warning, false),
				(AgentVoicePhase::Failed, Tone::Error, true),
				(AgentVoicePhase::Ended, Tone::Neutral, true),
			] {
				s.prepare_voice_ui(
					Default::default(),
					Media,
					&EntityId::new("call").unwrap(),
					EntityId::new("agent").unwrap(),
				);

				let status = decodex_protocol::AgentVoiceStatus {
					session_id: EntityId::new("old-call").unwrap(),
					phase,
					answer: None,
					message: decodex_protocol::WireText::new("Operation detail").ok(),
				};

				s.apply_voice_status(status.clone(), cx);

				assert!(s.feedback.is_empty(), "an old call cannot replace current feedback");

				s.apply_voice_status(
					decodex_protocol::AgentVoiceStatus {
						session_id: EntityId::new("call").unwrap(),
						..status
					},
					cx,
				);

				assert_eq!(s.feedback.tone, tone);
				assert_eq!(s.voice.is_none(), ended);
				assert_eq!(s.composer.read(cx).content(), "Unsent draft");
			}
		});
	}

	#[test]
	fn consecutive_speech_appends_to_one_stable_bubble_until_the_speaker_changes() {
		let mut captions = Vec::new();

		for (id, role, text) in [
			("u", "user", "Count to ten"),
			("a1", "assistant", "One, two"),
			("a2", "assistant", "Three, four"),
			("stop", "user", "Stop"),
			("a3", "assistant", "Okay"),
		] {
			voice::update_caption(
				&serde_json::json!({"type":"turn.done","turn":{"id":id,"role":role,"transcript":text}}),
				&mut captions,
			);
		}

		let first = voice::presentation_captions(captions[..2].iter());
		let continued = voice::presentation_captions(captions[..3].iter());

		assert_eq!(continued.len(), 2);
		assert_eq!(first[1].key, continued[1].key);
		assert_eq!(continued[1].text, "One, two\n\nThree, four");

		let interrupted = voice::presentation_captions(captions.iter());

		assert_eq!(
			interrupted.iter().map(|c| c.role).collect::<Vec<_>>(),
			vec!["user", "assistant", "user", "assistant"]
		);
		assert_eq!(captions.len(), 5, "Presentation must not merge source turn identities");
	}

	#[test]
	fn mixed_webrtc_events_keep_one_caption_per_turn_without_fragment_tails() {
		let mut captions = Vec::new();

		for (id, role, first, rest, final_text) in [
			("u1", "user", "Can", " you hear me?", "Can you hear me?"),
			("a1", "assistant", "Yes", ", I can.", "Yes, I can."),
			("u2", "user", "Count", " to ten", "Count to ten."),
			("a2", "assistant", "One", ", two, three", "One, two, three"),
			("u3", "user", "Stop", "", "Stop."),
			("a3", "assistant", "Okay", ", stopped.", "Okay, stopped."),
		] {
			let kind = format!("{role}_transcript.added")
				.replace("user_", "input_")
				.replace("assistant_", "output_");

			voice::update_caption(
				&serde_json::json!({"type":kind,"item":{"text":first}}),
				&mut captions,
			);

			let key = captions.last().unwrap().key.clone();

			voice::update_caption(
				&serde_json::json!({"type":"turn.created","turn":{"id":id,"role":role,"transcript":first}}),
				&mut captions,
			);

			assert_eq!(
				captions.last().unwrap().key,
				key,
				"Turn identity must adopt its provisional caption"
			);

			voice::update_caption(
				&serde_json::json!({"type":kind,"item":{"text":rest}}),
				&mut captions,
			);
			voice::update_caption(
				&serde_json::json!({"type":"turn.delta","turn_id":id,"delta":rest}),
				&mut captions,
			);

			assert_eq!(
				captions.last().unwrap().text,
				format!("{first}{rest}"),
				"Parallel flat events must not double live text"
			);

			voice::update_caption(
				&serde_json::json!({"type":"turn.done","turn":{"id":id,"role":role,"transcript":final_text}}),
				&mut captions,
			);
		}

		assert_eq!(captions.len(), 6);
		assert!(captions.iter().all(|c| c.complete && !c.turn.is_empty()));
		assert_eq!(captions[0].text, "Can you hear me?");
		assert_eq!(captions[4].text, "Stop.");
	}

	#[test]
	fn captions_preserve_both_speakers_and_late_finals() {
		let mut captions = Vec::new();

		for event in [
			serde_json::json!({"type":"turn.created","turn":{"id":"u","role":"user","transcript":"Hello"}}),
			serde_json::json!({"type":"turn.created","turn":{"id":"a","role":"assistant","transcript":"Hi"}}),
			serde_json::json!({"type":"turn.delta","turn_id":"u","delta":" world"}),
			serde_json::json!({"type":"turn.done","turn":{"id":"u","transcript":"Hello, world!"}}),
		] {
			voice::update_caption(&event, &mut captions);
		}

		assert_eq!(
			captions.iter().map(|c| (c.role, c.text.as_str())).collect::<Vec<_>>(),
			vec![("user", "Hello, world!"), ("assistant", "Hi")]
		);

		voice::update_caption(
			&serde_json::json!({"type":"turn.done","turn":{"id":"a","transcript":""}}),
			&mut captions,
		);

		assert_eq!(captions[0].text, "Hello, world!");
		assert!(captions[1].text.is_empty());
	}

	#[test]
	fn frameless_captions_accept_interleaved_deltas_and_idless_finals() {
		let mut captions = Vec::new();

		for event in [
			serde_json::json!({"type":"input_transcript.added","item":{"text":"hello"}}),
			serde_json::json!({"type":"output_transcript.added","item":{"text":"reply"}}),
			serde_json::json!({"type":"input_transcript.added","item":{"text":" world"}}),
			serde_json::json!({"type":"turn.done","turn":{"role":"user","transcript":"Hello, world!"}}),
			serde_json::json!({"type":"turn.done","turn":{"id":"late-id","role":"assistant","transcript":"Reply."}}),
			serde_json::json!({"type":"turn.done","turn":{"id":"final-only","role":"user","transcript":"Another sentence."}}),
		] {
			voice::update_caption(&event, &mut captions);
		}

		assert_eq!(
			captions.iter().map(|c| (c.role, c.text.as_str(), c.complete)).collect::<Vec<_>>(),
			vec![
				("user", "Hello, world!", true),
				("assistant", "Reply.", true),
				("user", "Another sentence.", true)
			]
		);

		voice::update_caption(
			&serde_json::json!({"type":"input_transcript.added","item":{"text":"discard"}}),
			&mut captions,
		);
		voice::update_caption(
			&serde_json::json!({"type":"turn.done","turn":{"role":"user","transcript":""}}),
			&mut captions,
		);

		assert_eq!(captions.len(), 4);
		assert!(captions[3].text.is_empty() && captions[3].complete);

		voice::update_caption(
			&serde_json::json!({"type":"input_transcript.added","item":{"text":"界".repeat(12_000)}}),
			&mut captions,
		);

		assert_eq!(captions[4].text.len(), 32_766);
	}

	#[test]
	fn long_live_captions_keep_the_latest_utf8_correction() {
		let prefix = "Old opening ".to_owned() + &"界".repeat(11_000);
		let suffix = " The latest correction must remain.";

		for finalized in [false, true] {
			let mut captions = Vec::new();

			if finalized {
				voice::update_caption(
					&serde_json::json!({"type":"turn.done","turn":{"role":"user","transcript":prefix.clone()+suffix}}),
					&mut captions,
				);
			} else {
				for text in [&*prefix, suffix] {
					voice::update_caption(
						&serde_json::json!({"type":"input_transcript.added","item":{"text":text}}),
						&mut captions,
					);
				}
			}

			assert_eq!(captions.len(), 1);
			assert!(captions[0].text.len() <= 32_768);
			assert!(captions[0].text.ends_with(suffix));
			assert!(!captions[0].text.contains("Old opening"));
			assert_eq!(captions[0].complete, finalized);
		}
	}

	#[test]
	fn retiring_media_reads_queued_corrections_before_finalizing_captions() {
		let mut captions = Vec::new();

		voice::update_caption(
			&serde_json::json!({"type":"input_transcript.added","item":{"text":"uncorrected"}}),
			&mut captions,
		);

		let mut pending = std::collections::VecDeque::from([
			serde_json::json!({"type":"level","level":0.2}),
			serde_json::json!({"type":"caption","event":{"type":"turn.done","turn":{"role":"user","transcript":"Corrected final."}}}),
			serde_json::json!({"type":"caption","event":{"type":"output_transcript.added","item":{"text":"Reply"}}}),
			serde_json::json!({"type":"error","message":"The audio device disconnected."}),
			serde_json::json!({"type":"error","message":"The control channel closed."}),
			serde_json::json!({"type":"ended"}),
		]);
		let failure = voice::drain_caption_events(&mut captions, || pending.pop_front());

		assert_eq!(failure.as_deref(), Some("The audio device disconnected."));
		assert!(pending.is_empty());
		assert_eq!(
			captions.iter().map(|c| (c.role, c.text.as_str(), c.complete)).collect::<Vec<_>>(),
			vec![("user", "Corrected final.", true), ("assistant", "Reply", false)]
		);

		let mut polled = 0;
		let failure = voice::drain_caption_events(&mut captions, || {
			polled += 1;

			Some(serde_json::json!({"type":"level"}))
		});

		assert!(failure.is_none());
		assert_eq!(polled, 128, "Retirement must not wait for an ongoing producer");
	}

	#[gpui::test]
	fn rejected_microphone_control_stops_voice_and_retains_text(cx: &mut gpui::TestAppContext) {
		for muted in [false, true] {
			let (view, visual) = cx.add_window_view(|_, cx| {
				let surface = cx.new(AgentSurface::new);

				surface.update(cx, |s, cx| {
					s.composer.update(cx, |input, cx| input.set_content("Draft remains", cx));

					s.voice = Some(VoiceUi {
						options: Default::default(),
						media: Media,
						session: EntityId::new("call").unwrap(),
						work: EntityId::new("agent").unwrap(),
						request: None,
						answered: true,
						signaling: true,
						connected: true,
						connection_status: "Live".into(),
						muted,
						captions: vec![Caption {
							key: agent_surface::unique_command(),
							complete: false,
							turn: "turn".into(),
							role: "user",
							text: "Keep this caption".into(),
						}],
						matched_receipts: Default::default(),
						levels: Default::default(),
						follow: true,
					});
				});

				VoiceToolbarView(surface)
			});

			visual.update(crate::ui_frame::draw_current_frame);

			let button = visual.debug_bounds("composer-voice-mute").expect("microphone control");

			visual.simulate_click(button.center(), Default::default());

			view.read_with(visual, |view, cx| {
				let s = view.0.read(cx);

				assert!(s.voice.is_none(), "A rejected microphone command must stop local media");
				assert!(s.feedback.contains("Microphone control failed"));
				assert_eq!(s.composer.read(cx).content(), "Draft remains");
				assert_eq!(s.retired_voice_captions.len(), 1);

				let caption = &s.retired_voice_captions[0].captions[0];

				assert_eq!(caption.text, "Keep this caption");
				assert!(caption.complete);
			});
		}
	}

	#[gpui::test]
	fn selected_speech_stays_bound_to_the_call_and_preserves_the_draft(
		cx: &mut gpui::TestAppContext,
	) {
		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, cx| {
			s.composer.update(cx, |input, cx| input.set_content("Draft", cx));

			let id = EntityId::new("call").unwrap();

			s.voice = Some(VoiceUi {
				options: Default::default(),
				media: Media,
				session: id.clone(),
				work: EntityId::new("agent").unwrap(),
				request: None,
				answered: true,
				signaling: true,
				connected: true,
				connection_status: "Live".into(),
				muted: false,
				captions: Vec::new(),
				matched_receipts: Default::default(),
				levels: Default::default(),
				follow: true,
			});

			s.queue_voice_speech("other", &id, "Wrong work", cx);
			s.queue_voice_speech(
				"agent",
				&EntityId::new("previous-call").unwrap(),
				"Stale button",
				cx,
			);

			assert!(s.voice.as_ref().unwrap().request.is_none());

			s.queue_voice_speech("agent", &id, &"x".repeat(65_537), cx);

			assert!(s.voice.as_ref().unwrap().request.is_none(), "no silent truncation");

			s.queue_voice_speech("agent", &id, "Selected reply", cx);
			s.queue_voice_speech("agent", &id, "Do not replace pending output", cx);

			assert_eq!(
				s.poll_voice_media(cx).unwrap().unwrap(),
				AgentVoiceRequest::Speak {
					session_id: id.clone(),
					text: decodex_protocol::HistoryText::new("Selected reply").unwrap(),
				}
			);
			assert!(matches!(
				s.poll_voice_media(cx).unwrap().unwrap(),
				AgentVoiceRequest::Poll { .. }
			));

			s.apply_voice_status(
				decodex_protocol::AgentVoiceStatus {
					session_id: id,
					phase: AgentVoicePhase::Ready,
					answer: None,
					message: decodex_protocol::WireText::new("Read-aloud could not be confirmed.")
						.ok(),
				},
				cx,
			);

			assert!(s.voice.as_ref().unwrap().connected);
			assert!(s.feedback.contains("not be confirmed"));
			assert_eq!(s.composer.read(cx).content(), "Draft");
		});
	}

	#[gpui::test]
	fn composer_text_uses_full_width_above_a_stable_action_row(cx: &mut gpui::TestAppContext) {
		let (view, visual) =
			cx.add_window_view(|_, cx| VoiceComposerView(cx.new(AgentSurface::new)));
		let surface = view.read_with(visual, |v, _| v.0.clone());

		for width in [360., 800.] {
			visual.simulate_resize(gpui::size(gpui::px(width), gpui::px(400.)));

			let mut footer_height = None;

			for text in ["Short draft", "First line\nSecond line\nThird line"] {
				surface.update(visual, |s, cx| {
					s.composer.update(cx, |input, cx| input.set_content(text, cx))
				});
				visual.update(crate::ui_frame::draw_current_frame);

				let editor = visual.debug_bounds("composer-editor-area").unwrap();
				let footer = visual.debug_bounds("composer-action-row").unwrap();
				let send = visual.debug_bounds("composer-send").unwrap();

				assert_eq!(editor.size.width, footer.size.width);
				assert!(editor.origin.y + editor.size.height <= footer.origin.y);
				assert!(send.origin.x + send.size.width <= gpui::px(width));
				assert_eq!(send.origin.y + send.size.height, footer.origin.y + footer.size.height);

				if let Some(height) = footer_height {
					assert_eq!(footer.size.height, height);
				}

				footer_height = Some(footer.size.height);
			}
		}
	}

	#[gpui::test]
	fn system_sleep_stops_only_the_live_call_that_registered_for_it(cx: &mut gpui::TestAppContext) {
		let surface = cx.new(AgentSurface::new);
		let first = EntityId::new("preparing").unwrap();
		let sleep = surface.update(cx, |s, cx| {
			s.selected = Some("agent".into());

			s.prepare_voice_ui(Default::default(), Media, &first, EntityId::new("agent").unwrap());

			AgentSurface::voice_sleep_handler(cx.weak_entity(), first.clone())
		});

		cx.update(&sleep);
		surface.update(cx, |s, cx| {
			assert!(s.poll_voice_media(cx).is_none(), "the call loop must send Stop");

			s.apply_voice_response(&first, None, cx);

			assert!(s.feedback.contains("went to sleep"));
			assert_eq!(s.feedback.tone, Tone::Neutral);
			assert!(s.retired_voice_captions.is_empty());

			s.prepare_voice_ui(
				Default::default(),
				Media,
				&EntityId::new("next").unwrap(),
				EntityId::new("agent").unwrap(),
			);
		});
		cx.update(sleep);
		surface.update(cx, |s, _| {
			assert!(s.active_voice_owns_session("agent", "next"));
			assert!(s.feedback.is_empty());
		});
	}

	#[gpui::test]
	fn navigating_keeps_the_call_owner_and_each_conversation_draft(cx: &mut gpui::TestAppContext) {
		let surface = cx.new(AgentSurface::new);
		let sleep = surface.update(cx, |s, cx| {
			s.visual_workspace_fixture(cx);

			let owner = s.selected.clone().unwrap();
			let mut other = s
				.snapshot
				.as_ref()
				.unwrap()
				.work_items
				.iter()
				.find(|w| w.id == owner)
				.unwrap()
				.clone();

			other.id = "other-voice-chat".into();
			other.kind = decodex_protocol::AgentWorkKindDto::Manager;
			other.codex_thread_id = Some("other-thread".into());

			s.snapshot.as_mut().unwrap().work_items.push(other);

			s.composer_manager = Some(owner.clone());

			s.composer.update(cx, |input, cx| input.set_content("Call draft", cx));

			s.voice = Some(VoiceUi {
				options: Default::default(),
				media: Media,
				session: EntityId::new("call").unwrap(),
				work: EntityId::new(&owner).unwrap(),
				request: None,
				answered: true,
				signaling: true,
				connected: true,
				connection_status: "Live".into(),
				muted: false,
				captions: Vec::new(),
				matched_receipts: Default::default(),
				levels: Default::default(),
				follow: true,
			});

			assert!(s.voice_on_current_conversation());

			s.open_page("other-voice-chat", cx);

			assert_eq!(s.voice_owner(), Some(owner.as_str()));
			assert!(!s.voice_on_current_conversation());
			assert!(s.background_voice_toolbar(cx).is_some());
			assert!(s.live_chat_caption("other-voice-chat", cx).is_none());

			s.composer.update(cx, |input, cx| input.set_content("Other draft", cx));
			s.open_page(&owner, cx);

			assert!(s.voice_on_current_conversation());
			assert_eq!(s.composer.read(cx).content(), "Call draft");

			s.open_page("other-voice-chat", cx);

			assert_eq!(s.composer.read(cx).content(), "Other draft");

			let voice = s.voice.as_mut().unwrap();

			voice.captions.push(Caption {
				key: "partial".into(),
				complete: false,
				turn: "turn".into(),
				role: "user",
				text: "Before sleep".into(),
			});

			AgentSurface::voice_sleep_handler(cx.weak_entity(), voice.session.clone())
		});

		cx.update(sleep);

		surface.update(cx, |s, cx| {
			assert!(s.voice.is_none());
			assert_eq!(s.composer.read(cx).content(), "Other draft");
			assert!(!s.feedback.contains("went to sleep"));

			let tail = &s.retired_voice_captions[0].captions[0];

			assert!(tail.complete);
			assert_eq!(tail.text, "Before sleep");
		});
	}

	#[gpui::test]
	fn active_voice_replaces_the_editor_and_restores_its_draft(cx: &mut gpui::TestAppContext) {
		cx.update(crate::composer_input::bind_keys);

		let (view, visual) = cx.add_window_view(|_, cx| {
			let surface = cx.new(AgentSurface::new);

			surface.update(cx, |s, cx| {
				s.selected = Some("agent".into());

				s.composer.update(cx, |input, cx| input.set_content("Draft", cx));

				s.voice = Some(VoiceUi {
					options: Default::default(),
					media: Media,
					session: EntityId::new("call").unwrap(),
					work: EntityId::new("agent").unwrap(),
					request: None,
					answered: true,
					signaling: true,
					connected: true,
					connection_status: "Live".into(),
					muted: false,
					captions: Vec::new(),
					matched_receipts: Default::default(),
					levels: Default::default(),
					follow: true,
				});
			});

			VoiceComposerView(surface)
		});
		let surface = view.read_with(visual, |v, _| v.0.clone());
		let input = surface.read_with(visual, |s, _| s.composer.clone());

		for width in [320., 800.] {
			visual.simulate_resize(gpui::size(gpui::px(width), gpui::px(400.)));
			visual.update(|window, cx| {
				window.draw(cx).clear(cx);
				input.update(cx, |input, cx| {
					assert!(
						input.bounds_for_range(0..5, Default::default(), window, cx).is_none(),
						"Live must not render the text editor below the waveform"
					);
					assert_eq!(input.content(), "Draft");
				});
			});

			let wave = visual.debug_bounds("live-waveform").expect("waveform replaces the editor");

			assert_eq!(wave.size.height, gpui::px(crate::ui_theme::BODY_LINE_HEIGHT + 10.));
			assert!(
				wave.origin.x >= gpui::px(0.) && wave.origin.x + wave.size.width <= gpui::px(width),
				"waveform {wave:?} must fit width {width}"
			);
		}

		surface.update(visual, |s, cx| {
			let _ = s.retire_voice_media();

			cx.notify();
		});

		visual.update(|window, cx| {
			window.focus(&input.focus_handle(cx), cx);
			window.draw(cx).clear(cx);
		});
		visual.simulate_keystrokes("shift-enter");
		input.read_with(visual, |input, _| assert_eq!(input.content(), "Draft\n"));
		surface.read_with(visual, |s, _| assert!(s.voice.is_none()));
	}

	fn saved_voice_history(session: Option<&str>) -> AgentHistoryResult {
		AgentHistoryResult::Available {
			questions: vec![],
			expired_question_ids: Vec::new(),
			missing_folder: None,
			questions_truncated: false,
			questions_recovering: false,
			misalignment: None,
			usage: None,
			has_more: false,
			next_before: None,
			live: vec![],
			entries: vec![decodex_protocol::AgentHistoryEntryDto {
				native_source: None,
				turn_id: None,
				weather: Vec::new(),
				receipt: session.map(|session| decodex_protocol::AgentHistoryReceiptDto {
					voice: None,
					unsent_reason: None,
					voice_session_id: Some(session.into()),
					event_kind: "voice_user".into(),
					delivered_turn_id: None,
					disposed: true,
				}),
				activity: None,
				usage: None,
				duration_ms: None,
				id: 1,
				kind: "user".into(),
				text: "Hello".into(),
				created_at_micros: 100,
			}],
		}
	}

	#[gpui::test]
	fn completed_voice_history_stays_before_later_native_text(cx: &mut gpui::TestAppContext) {
		let (view, visual) = cx.add_window_view(voice_history_fixture);

		visual.simulate_resize(gpui::size(gpui::px(700.), gpui::px(800.)));

		let surface = view.read_with(visual, |view, _| view.0.clone());
		let message = |position, turn: &str, text: &str| AgentTimelineEntry {
			position,
			content: AgentTimelineContent::Item {
				turn_id: turn.into(),
				item_id: turn.into(),
				kind: "userMessage".into(),
				phase: None,
				text: text.into(),
				truncated: false,
				collaboration: None,
				attachments: vec![],
				activity: None,
			},
		};
		let before = message(1, "before", "Text before the call");
		let after = message(4, "after", "Text after the call");
		let selector = |entry: &AgentTimelineEntry| -> &'static str {
			Box::leak(
				format!(
					"native-history-{}",
					serde_json::json!(["agent", "thread", native_timeline::key(entry)])
				)
				.into_boxed_str(),
			)
		};
		let before_selector = selector(&before);
		let after_selector = selector(&after);
		let voice_block = "voice-history-block-saved-voice-agent-call";
		let mut history = saved_voice_history(Some("call"));
		let AgentHistoryResult::Available { entries, .. } = &mut history else { unreachable!() };

		entries[0].receipt.as_mut().unwrap().voice =
			Some(AgentVoicePresentation { spend: None, duration_ms: Some(9_000) });

		for with_handoff in [true, false] {
			surface.update(visual, |s, cx| {
				s.voice = None;
				s.history = Some(("agent".into(), history.clone()));
				s.timeline.native.entries = vec![before.clone()];

				if with_handoff {
					s.timeline.native.entries.push(message(2, "tail", "<realtime_delegation><source>transcript_tail_flush</source><input>Internal</input><transcript_delta>user: Hello</transcript_delta></realtime_delegation>"));
				}

				cx.notify();
			});

			visual.update(crate::ui_frame::draw_current_frame);

			assert!(visual.debug_bounds(voice_block).is_some());

			surface.update(visual, |s, cx| {
				if !with_handoff {
					s.timeline.native.entries.push(AgentTimelineEntry {
						position: 3,
						content: AgentTimelineContent::TurnBoundary {
							turn_id: "after".into(),
							completed: false,
							status: None,
							started_at_micros: Some(200),
							duration_ms: None,
							usage_summary: None,
							usage: None,
							timing: None,
							error: None,
						},
					});
				}

				s.timeline.native.entries.push(after.clone());
				cx.notify();
			});
			visual.update(crate::ui_frame::draw_current_frame);

			let before = visual.debug_bounds(before_selector).unwrap();
			let voice = visual.debug_bounds(voice_block).unwrap();
			let after = visual.debug_bounds(after_selector).unwrap();

			assert!(before.bottom() <= voice.top() && voice.bottom() <= after.top());
			assert!(visual.debug_bounds("live-voice-captions").is_none());
		}
	}

	#[gpui::test]
	fn saved_tail_flush_replaces_retired_captions_by_call_identity(cx: &mut gpui::TestAppContext) {
		let surface = cx.new(AgentSurface::new);

		surface.update(cx,|s,_cx| {
			s.prepare_voice_ui(Default::default(),Media,&EntityId::new("call").unwrap(),EntityId::new("agent").unwrap());

			voice::update_caption(&serde_json::json!({"type":"turn.done","turn":{"id":"speech","role":"user","transcript":"Hello"}}),&mut s.voice.as_mut().unwrap().captions);

			s.retire_voice_media();

			let mut history=saved_voice_history(Some("call"));

			if let AgentHistoryResult::Available{entries,..}=&mut history {
				entries[0].receipt.as_mut().unwrap().voice=Some(decodex_protocol::AgentVoicePresentation {spend:None,duration_ms:Some(9_000)});
			}

			s.history=Some(("agent".into(),history.clone()));
			s.timeline.native.binding=Some(crate::shell::agent_surface::native_timeline::Binding {work:"agent".into(),thread:"thread".into(),account:"account".into()});

			assert!(!completed_records(s).is_empty());

			s.timeline.native.entries.push(decodex_protocol::AgentTimelineEntry {position:0,content:decodex_protocol::AgentTimelineContent::Item {turn_id:"tail".into(),item_id:"handoff".into(),kind:"userMessage".into(),phase:None,text:"<realtime_delegation><source>transcript_tail_flush</source><input>Internal instruction</input><transcript_delta>user: Hello</transcript_delta></realtime_delegation>".into(),truncated:false,collaboration:None,attachments:vec![],activity:None}});
			s.reconcile_voice_captions("agent",&history);

			assert!(s.retired_voice_captions.is_empty(),"one complete call must render once");

            let records=completed_records(s);assert_eq!(records.len(),1);

            assert_eq!(records[0].text,"user: Hello");
            assert_eq!(records[0].presentation.as_ref().and_then(|p| p.duration_ms),Some(9_000));
            assert!(s.covered_voice_handoff("agent","<realtime_delegation><source>transcript_tail_flush</source><input>Internal</input><transcript_delta>user: Hello</transcript_delta></realtime_delegation>"));
            assert!(!s.covered_voice_handoff("agent","<realtime_delegation><source>transcript_tail_flush</source><input>Internal</input><transcript_delta>user: New words</transcript_delta></realtime_delegation>"));
        });
	}

	#[gpui::test]
	fn saved_voice_caption_and_disconnect_remain_bound_to_the_current_call(
		cx: &mut gpui::TestAppContext,
	) {
		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, cx| {
			s.voice = Some(VoiceUi {
				options: Default::default(),
				media: Media,
				session: EntityId::new("call").expect("id"),
				work: EntityId::new("agent").expect("id"),
				request: None,
				answered: true,
				signaling: true,
				connected: true,
				connection_status: "Live".into(),
				muted: false,
				matched_receipts: Default::default(),
				captions: vec![Caption {
					key: agent_surface::unique_command(),
					complete: true,
					turn: "turn".into(),
					role: "user",
					text: "Hello".into(),
				}],
				levels: Default::default(),
				follow: true,
			});

			for sample in [saved_voice_history(None), saved_voice_history(Some("other-call"))] {
				s.reconcile_voice_captions("agent", &sample);

				assert!(s.live_chat_caption("agent", cx).is_some());
			}

			s.reconcile_voice_captions("other-work", &saved_voice_history(Some("call")));

			assert!(s.live_chat_caption("agent", cx).is_some());

			s.reconcile_voice_captions("agent", &saved_voice_history(Some("call")));

			assert!(
				s.live_chat_caption("agent", cx).is_some(),
				"Saving active speech must not remove its visible bubble"
			);

			s.voice.as_mut().unwrap().captions.push(Caption {
				key: agent_surface::unique_command(),
				complete: true,
				turn: "repeat".into(),
				role: "user",
				text: "Hello".into(),
			});
			s.reconcile_voice_captions("agent", &saved_voice_history(Some("call")));

			assert!(
				s.live_chat_caption("agent", cx).is_some(),
				"One receipt must not hide two captions"
			);
			assert!(s.live_chat_caption("other-work", cx).is_none());

			s.voice.as_mut().expect("voice").captions[0].role = "assistant";

			assert!(s.live_chat_caption("agent", cx).is_some());

			s.apply_voice_response(&EntityId::new("old-call").expect("id"), None, cx);

			assert!(s.voice.is_some(), "An old request must not stop the current call");

			s.history = Some(("agent".into(), saved_voice_history(Some("call"))));

			s.apply_voice_response(&EntityId::new("call").expect("id"), None, cx);

			assert!(s.voice.is_none(), "A failed control connection must retire local media");
			assert!(
				s.live_chat_caption("agent", cx).is_some(),
				"Retired media must retain text until history arrives"
			);
			assert!(s.live_chat_caption("other-work", cx).is_none());

			let mut saved = saved_voice_history(Some("call"));

			if let AgentHistoryResult::Available { entries, .. } = &mut saved {
				entries[0].id = 2;
				entries[0].kind = "assistant".into();
				entries[0].receipt.as_mut().unwrap().event_kind = "voice_assistant".into();
			}

			s.reconcile_voice_captions("agent", &saved);

			assert!(s.retired_voice_captions.is_empty());

			s.history = None;

			assert!(
				s.live_chat_caption("agent", cx).is_none(),
				"Pagination cannot resurrect accepted captions"
			);
			assert!(s.feedback.contains("Connection lost"));
			assert!(s.poll_voice_media(cx).is_none(), "The loop must enter exact-session cleanup");
		});
	}
}
