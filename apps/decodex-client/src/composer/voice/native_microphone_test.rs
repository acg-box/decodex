//! Sample the shared microphone's input level without retaining or sending audio.
use std::{
	sync::{
		Arc,
		atomic::{AtomicBool, Ordering},
		mpsc::{self, Receiver, TryRecvError},
	},
	thread::{self, Builder},
	time::{Duration, Instant},
};

use crate::composer::voice::audio::owner::{AudioError, Mode, Session, State};

pub(crate) enum MicrophoneTestUpdate {
	Level(u8),
	Failed(String),
}

pub(super) struct LevelCapture {
	cancelled: Arc<AtomicBool>,
	events: Receiver<Result<Arc<State>, &'static str>>,
	state: Option<Arc<State>>,
}
impl LevelCapture {
	pub(super) fn start(device: u32) -> Result<Self, AudioError> {
		let (events, receive) = mpsc::sync_channel(2);
		let cancelled = Arc::new(AtomicBool::new(false));
		let stop = cancelled.clone();

		Builder::new()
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

	pub(super) fn poll(&mut self) -> Option<MicrophoneTestUpdate> {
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

impl Drop for LevelCapture {
	fn drop(&mut self) {
		self.cancelled.store(true, Ordering::Release);
	}
}
