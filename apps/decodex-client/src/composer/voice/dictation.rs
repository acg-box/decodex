//! Revisions replace only the dictated suffix. The ordinary send action
//! submits once, after the final correction and only when requested.
use std::{collections::VecDeque, time::Duration};

use nsh_core::prelude;

use crate::{
	Client,
	composer::voice::{State, Target, dictation_capture::Capture, exchange::Exchange},
};
use decodex_protocol::{
	AgentClient, ClientProfile, DictationAudio, DictationPhase, DictationRequest, DictationStatus,
	EntityId, MAX_DICTATION_BACKLOG_BYTES,
};

const LOST: &str = "Dictation disconnected. Received text is in your draft.";
const EDITED: &str = "Dictation stopped to keep your edit.";

pub(super) struct Recording {
	original: String,
	expected: String,
	capture: Option<Capture>,
}
impl Recording {
	pub(super) fn new(original: String) -> Self {
		Self { original: original.clone(), expected: original, capture: None }
	}

	pub(super) fn restore(&self, client: Client) {
		if client.draft.with_untracked(|draft| *draft == self.expected) {
			client.draft.set(self.original.clone());
		}
	}

	fn revise(&mut self, current: &str, transcript: &str) -> Result<Option<String>, &'static str> {
		if current != self.expected {
			return Err(EDITED);
		}

		let draft = merge_draft(&self.original, transcript);

		if draft == self.expected {
			return Ok(None);
		}

		self.expected.clone_from(&draft);

		Ok(Some(draft))
	}
}

#[derive(Default)]
struct Stream {
	audio: VecDeque<DictationAudio>,
	ready: bool,
	ended: bool,
	finish_sent: bool,
}
impl Stream {
	fn drain(&mut self, state: State, recording: &Recording) -> Result<(), String> {
		let capture = recording.capture.as_ref().expect("authorized recording");

		for _ in 0..64 {
			let Some(event) = capture.poll() else { break };

			match event["type"].as_str() {
				Some("dictation_ready") => state.panel.update(|panel| {
					panel.connected = true;
					panel.status = "Listening".into();
				}),
				Some("pcm") => {
					let audio = event["audio"]
						.as_str()
						.and_then(|v| DictationAudio::from_base64(v).ok())
						.ok_or("Invalid microphone audio. Try recording again.")?;

					self.audio.push_back(audio);

					if self.audio.iter().map(|packet| packet.pcm().len()).sum::<usize>()
						> MAX_DICTATION_BACKLOG_BYTES
					{
						return Err(
							"Could not send audio fast enough. Received text is in your draft."
								.into(),
						);
					}

					state.level(event["level"].as_f64().unwrap_or_default() as f32);
				},
				Some("level") => state.level(event["value"].as_f64().unwrap_or_default() as f32),
				Some("ended") => self.ended = true,
				Some("error") =>
					return Err(event["message"]
						.as_str()
						.unwrap_or("Microphone disconnected.")
						.into()),
				_ => {},
			}
		}

		Ok(())
	}

	fn next(&mut self, session_id: EntityId) -> DictationRequest {
		if self.ready {
			if let Some(audio) = DictationAudio::take_batch(&mut self.audio) {
				return DictationRequest::Audio { session_id, audio };
			}

			if self.ended && !self.finish_sent {
				self.finish_sent = true;

				return DictationRequest::Finish { session_id };
			}
		}

		DictationRequest::Poll { session_id }
	}
}

pub(super) fn finish(client: Client, send: bool) {
	let state = client.composer.voice;

	if !state.current(client, false) || state.panel.get().finishing {
		return;
	}

	let started = state.recording.with(|recording| {
		if let Some(capture) = recording.as_ref().and_then(|r| r.capture.as_ref()) {
			capture.finish();

			true
		} else {
			false
		}
	});

	if started {
		state.panel.update(|panel| {
			panel.finishing = true;
			panel.sending = send;
			panel.status = "Finishing dictation…".into();
		});
	} else {
		// A late system permission grant must not open the microphone.
		state.retire();

		if send {
			super::super::submit(client, &client.draft.get());
		}
	}
}

pub(super) async fn run(
	client: Client,
	target: &Target,
	profile: ClientProfile,
	device: u32,
	current: impl Fn() -> bool,
) -> Result<(), String> {
	let state = client.composer.voice;
	let capture = Capture::start(device).map_err(|error| error.message())?;

	state.recording.with(|recording| {
		recording.as_mut().expect("current recording").capture = Some(capture);
	});

	let id = &target.id;
	let mut stream = Stream::default();
	let mut service =
		Exchange::new(DictationRequest::Cancel { session_id: id.clone() }, move |request| {
			let client = AgentClient::new(profile.clone());

			async move { client.dictation(request).await }
		});

	service.send(|| Some(DictationRequest::Start { session_id: id.clone() })).map_err(|_| LOST)?;

	while current() && target.selected(client) {
		// Drain even while a service response is pending. The subscription
		// handshake can take longer than the local audio channel can buffer.
		state.recording.with(|recording| {
			let recording = recording.as_ref().expect("current recording");

			if client.draft.with_untracked(|draft| draft != &recording.expected) {
				return Err(EDITED.into());
			}

			stream.drain(state, recording)
		})?;

		if let Some(DictationStatus { phase, text, message, .. }) =
			service.poll().map_err(|_| LOST)?
		{
			let revision = state.recording.with(|recording| {
				client.draft.with_untracked(|current| {
					recording.as_mut().expect("current recording").revise(current, text.as_str())
				})
			})?;

			if let Some(draft) = revision {
				client.draft.set(draft);
			}

			match phase {
				DictationPhase::Connecting => {},
				DictationPhase::Listening => stream.ready = true,
				DictationPhase::Finalizing => state.panel.update(|panel| {
					panel.finishing = true;
					panel.status = "Final correction…".into();
				}),
				DictationPhase::Complete => {
					let send = state.panel.get().sending;

					state.retire();

					if send {
						super::super::submit(client, &client.draft.get());
					}

					return Ok(());
				},
				DictationPhase::Failed =>
					return Err(message.as_ref().map_or("Dictation failed.", |m| m.as_str()).into()),
			}
		}

		service.send(|| Some(stream.next(id.clone()))).map_err(|_| LOST)?;

		prelude::timer(Duration::from_millis(20)).await;
	}

	Ok(())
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

#[cfg(test)]
mod tests {
	use nsh_core::element::{self, Runtime};

	use crate::composer::voice::dictation::{
		self, Client, DictationAudio, DictationRequest, EDITED, EntityId, Recording, Stream, Target,
	};

	#[test]
	fn provisional_revisions_replace_only_the_dictated_suffix() {
		let mut recording = Recording::new("Keep this draft\n".into());
		let value = recording.revise("Keep this draft\n", "partial").unwrap().unwrap();

		assert_eq!(value, "Keep this draft\npartial");

		let final_text = recording.revise(&value, "Final.").unwrap().unwrap();

		assert_eq!(final_text, "Keep this draft\nFinal.");
		assert_eq!(recording.revise(&final_text, "").unwrap().unwrap(), "Keep this draft\n");
		assert_eq!(dictation::merge_draft("Initial", "speech"), "Initial speech");
		assert_eq!(dictation::merge_draft("", "speech"), "speech");
	}

	#[test]
	fn a_manual_edit_wins_over_a_late_final() {
		let mut recording = Recording::new("Initial".into());

		recording.revise("Initial", "partial").unwrap();

		assert_eq!(recording.revise("Manual edit", "Final."), Err(EDITED));
		assert_eq!(recording.expected, "Initial partial");
	}

	#[test]
	fn finalization_waits_for_the_subscription_and_all_audio() {
		let id = EntityId::new("test").unwrap();
		let mut stream = Stream { ended: true, ..Stream::default() };

		for i in 0..2 {
			stream.audio.push_back(DictationAudio::from_pcm(vec![i; 24_000]).unwrap());
		}

		assert!(matches!(stream.next(id.clone()), DictationRequest::Poll { .. }));

		stream.ready = true;

		for i in 0..2 {
			let DictationRequest::Audio { audio, .. } = stream.next(id.clone()) else { panic!() };

			assert_eq!(audio.pcm(), vec![i; 24_000]);
		}

		assert!(matches!(stream.next(id.clone()), DictationRequest::Finish { .. }));
		assert!(matches!(stream.next(id), DictationRequest::Poll { .. }));
	}

	#[test]
	fn switching_conversations_cancels_the_original_draft_before_rebinding() {
		let runtime = Runtime::default();
		let _entered = runtime.enter();
		let (owner, client) = element::create_root(Client::new);

		client.open("other".into());
		client.draft.set("Main draft partial".into());
		client.open("main".into());

		let mut recording = Recording::new("Main draft".into());

		client.draft.set(recording.revise("Main draft", "partial").unwrap().unwrap());

		let state = client.composer.voice;

		state.recording.replace(Some(recording));
		state.target.set(Some(Target {
			id: EntityId::new("dictation").unwrap(),
			work: Some("main".into()),
			project: None,
			live: false,
		}));
		client.open("other".into());

		assert!(state.recording.with(|recording| recording.is_none()));
		assert_eq!(client.draft.get(), "Main draft partial");

		client.open("main".into());

		assert_eq!(client.draft.get(), "Main draft");
		assert!(client.pending.get().is_none());

		owner.dispose();
	}
}
