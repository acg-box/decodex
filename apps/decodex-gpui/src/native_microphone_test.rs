//! Sample the shared microphone's input level without retaining or sending audio.
use gpui::Window;

#[cfg(all(target_os = "macos", not(test)))]
use {
	super::{
		Media,
		audio::owner::{AudioError, Mode, Session, State},
	},
	std::{
		sync::{
			Arc,
			atomic::{AtomicBool, Ordering},
			mpsc::{self, Receiver, TryRecvError},
		},
		thread,
		time::{Duration, Instant},
	},
};

pub(crate) enum MicrophoneTestUpdate {
	Level(u8),
	Failed(String),
}

pub(crate) struct MicrophoneTest {
	#[cfg(all(target_os = "macos", not(test)))]
	authorization: Option<Media>,
	#[cfg(all(target_os = "macos", not(test)))]
	capture: Option<LevelCapture>,
	#[cfg(test)]
	pub(crate) updates: std::collections::VecDeque<MicrophoneTestUpdate>,
}

#[cfg(all(target_os = "macos", not(test)))]
impl MicrophoneTest {
	pub(crate) fn start(window: &Window, input: &str) -> Result<Self, &'static str> {
		let mut media = Media::new(window)
			.map_err(|()| "Microphone testing requires the packaged Decodex app.")?;

		// Reuse the native host's input-only permission and device resolution. The
		// authorization event goes to LevelCapture instead of subscription dictation.
		if !media.command(serde_json::json!({"operation":"dictate","input":input})) {
			return Err("Could not start the microphone test.");
		}

		Ok(Self { authorization: Some(media), capture: None })
	}

	pub(crate) fn capturing(&self) -> bool {
		self.capture.is_some()
	}

	pub(crate) fn poll(&mut self) -> Option<MicrophoneTestUpdate> {
		if let Some(capture) = &mut self.capture {
			return capture.poll();
		}

		let event = self.authorization.as_mut()?.poll_platform()?;

		self.authorization = None;

		if event["type"] == "error" {
			let message =
				event["message"].as_str().unwrap_or("Could not start the microphone test.");

			return Some(MicrophoneTestUpdate::Failed(message.to_owned()));
		}

		let result = event["device"]
			.as_u64()
			.filter(|_| event["type"] == "dictation_authorized")
			.and_then(|id| u32::try_from(id).ok())
			.ok_or(AudioError::Prepare)
			.and_then(LevelCapture::start);

		match result {
			Ok(capture) => {
				self.capture = Some(capture);

				None
			},
			Err(error) => Some(MicrophoneTestUpdate::Failed(error.message().to_owned())),
		}
	}
}

#[cfg(not(all(target_os = "macos", not(test))))]
impl MicrophoneTest {
	pub(crate) fn start(_: &Window, _: &str) -> Result<Self, &'static str> {
		Err("Microphone testing requires the packaged Decodex app.")
	}

	pub(crate) fn capturing(&self) -> bool {
		#[cfg(test)]
		return true;

		#[cfg(not(test))]
		false
	}

	pub(crate) fn poll(&mut self) -> Option<MicrophoneTestUpdate> {
		#[cfg(test)]
		return self.updates.pop_front();

		#[cfg(not(test))]
		None
	}
}

#[cfg(all(target_os = "macos", not(test)))]
struct LevelCapture {
	cancelled: Arc<AtomicBool>,
	events: Receiver<Result<Arc<State>, &'static str>>,
	state: Option<Arc<State>>,
}

#[cfg(all(target_os = "macos", not(test)))]
impl LevelCapture {
	fn start(device: u32) -> Result<Self, AudioError> {
		let (events, receive) = mpsc::sync_channel(2);
		let cancelled = Arc::new(AtomicBool::new(false));
		let stop = cancelled.clone();

		thread::Builder::new()
			.name("microphone-test".into())
			.spawn(move || {
				let mut session = match Session::start(device, Mode::Dictation, stop.clone()) {
					Ok(session) => session,
					Err(error) => {
						let message = if error == AudioError::Busy {
							"The microphone is in use."
						} else {
							error.message()
						};

						let _ = events.try_send(Err(message));

						return;
					},
				};
				let (state, pcm) = session.parts();
				let mut listening = false;
				let mut last_samples = Instant::now();

				while !stop.load(Ordering::Acquire) && state.running() {
					let available = pcm.captured.slots();

					if available > 0 {
						if let Ok(chunk) = pcm.captured.read_chunk(available) {
							chunk.commit_all();
						}

						last_samples = Instant::now();

						if !listening {
							if events.try_send(Ok(state.clone())).is_err() {
								return;
							}

							listening = true;
						}
					} else if last_samples.elapsed() >= Duration::from_secs(3) {
						let _ = events.try_send(Err(
							"No audio from this microphone. Check its connection or select another input.",
						));

						return;
					}

					thread::sleep(Duration::from_millis(10));
				}
			})
			.map_err(|_| AudioError::Worker)?;

		Ok(Self { cancelled, events: receive, state: None })
	}

	fn poll(&mut self) -> Option<MicrophoneTestUpdate> {
		match self.events.try_recv() {
			Ok(Ok(state)) => self.state = Some(state),
			Ok(Err(message)) => return Some(MicrophoneTestUpdate::Failed(message.to_owned())),
			Err(TryRecvError::Disconnected) =>
				return Some(MicrophoneTestUpdate::Failed("The microphone stopped.".into())),
			Err(TryRecvError::Empty) => {},
		}

		self.state.as_ref().map(|state| {
			MicrophoneTestUpdate::Level((state.level() * 500.).clamp(0., 100.).round() as u8)
		})
	}
}

#[cfg(all(target_os = "macos", not(test)))]
impl Drop for LevelCapture {
	fn drop(&mut self) {
		self.cancelled.store(true, Ordering::Release);
	}
}
