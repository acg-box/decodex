//! A single microphone session lives with the window, independently of
//! transient toolbar controls. Dictation edits only its originating draft.
pub(crate) mod history;

#[path = "voice/native_voice_audio.rs"] mod audio;
mod captions;
mod controls;
mod dictation;
#[path = "voice/native_dictation_capture.rs"] mod dictation_capture;
mod exchange;
mod live;
mod native_microphone_test;
mod platform;
mod preferences;
#[path = "voice/native_voice_transport.rs"] mod transport;

pub(crate) use self::{
	controls::{background_controls, controls},
	preferences::{account_preferences, preferences},
};

use std::collections::BTreeSet;

use nsh_core::prelude::{self, Signal, Stored};

use self::preferences::Overrides;
use crate::{Client, Section};
use captions::{Caption, update_caption};
use decodex_protocol::{
	AgentHistoryResult, AgentVoiceOptions, ClientProfile, EntityId, HistoryText,
};
use history::History;
use platform::Sleep;
use transport::Transport;

#[derive(Clone, Copy)]
pub(crate) struct State {
	target: Signal<Option<Target>>,
	panel: Signal<Panel>,
	levels: Signal<[f32; 7]>,
	recording: Stored<Option<dictation::Recording>>,
	call: Stored<Option<Transport>>,
	speech: Stored<Option<HistoryText>>,
	transcripts: Stored<Vec<Transcript>>,
	revision: Signal<u64>,
	overrides: Stored<Option<Overrides>>,
}
impl State {
	pub(crate) fn new() -> Self {
		Self {
			target: prelude::signal(None),
			panel: prelude::signal(Panel::default()),
			levels: prelude::signal([0.; 7]),
			recording: prelude::stored(None),
			call: prelude::stored(None),
			speech: prelude::stored(None),
			transcripts: prelude::stored(Vec::new()),
			revision: prelude::signal(0),
			overrides: prelude::stored(None),
		}
	}

	fn owns(self, id: &EntityId) -> bool {
		self.target.with_untracked(|target| target.as_ref().is_some_and(|target| &target.id == id))
	}

	fn level(self, value: f32) {
		self.levels.update(|levels| {
			levels.rotate_right(1);

			levels[0] = value.clamp(0., 1.);
		});
	}

	fn current(self, client: Client, live: bool) -> bool {
		self.target.with(|target| {
			target.as_ref().is_some_and(|target| target.live == live && target.selected(client))
		})
	}

	fn report(self, client: Client, live: bool, message: String) {
		if self.current(client, live) { client.chat_error(message) } else { client.error(message) }
	}

	fn retire(self) {
		let Some(target) = self.target.get_untracked() else { return };

		self.recording.replace(None);
		self.speech.replace(None);

		if let Some(call) = self.call.replace(None) {
			self.transcripts.with(|transcripts| {
				if let Some(transcript) = transcripts.last_mut().filter(|t| t.session == target.id)
				{
					captions::drain_caption_events(&mut transcript.rows, || call.poll());

					for caption in &mut transcript.rows {
						caption.complete = true;
					}

					transcript.rows.retain(|row| !row.text.trim().is_empty());

					if transcript.rows.is_empty() {
						transcripts.pop();
					}
				}
			});
			self.revision.update(|n| *n += 1);
		}

		self.target.set(None);
	}
}

#[derive(Clone, PartialEq)]
struct Target {
	id: EntityId,
	work: Option<String>,
	project: Option<String>,
	live: bool,
}
impl Target {
	fn selected(&self, client: Client) -> bool {
		self.work == client.selected.get()
			&& (self.work.is_some() || self.project == client.project.get())
	}
}

#[derive(Clone, Default, PartialEq)]
struct Panel {
	status: String,
	connected: bool,
	muted: bool,
	answered: bool,
	finishing: bool,
	sending: bool,
}

struct Transcript {
	work: String,
	source: Option<EntityId>,
	session: EntityId,
	rows: Vec<Caption>,
	matched: BTreeSet<i64>,
}

pub(crate) fn active_session(client: Client) -> Option<String> {
	client.composer.voice.target.with(|target| {
		let target = target.as_ref()?;

		(target.live && target.selected(client)).then(|| target.id.as_str().to_owned())
	})
}

pub(crate) fn is_live(client: Client) -> bool {
	client.composer.voice.current(client, true)
}

pub(crate) fn active(client: Client) -> bool {
	is_live(client) || client.composer.voice.current(client, false)
}

pub(crate) fn in_background(client: Client) -> bool {
	client.composer.voice.target.with(|target| {
		target.as_ref().is_some_and(|target| {
			target.live && (client.section.get() != Section::Chat || !target.selected(client))
		})
	})
}

pub(crate) fn cancel_dictation(client: Client) {
	let state = client.composer.voice;

	if state.current(client, false) {
		state.recording.with(|recording| {
			if let Some(recording) = recording {
				recording.restore(client);
			}
		});

		state.retire();
	}
}

pub(crate) fn dismiss(client: Client) {
	if is_live(client) {
		client.composer.voice.retire();
	} else {
		cancel_dictation(client);
	}
}

/// Closing the workspace also stops a call owned by another conversation.
pub(crate) fn stop(client: Client) {
	cancel_dictation(client);

	client.composer.voice.retire();
}

pub(crate) fn submit(client: Client) {
	dictation::finish(client, true);
}

pub(crate) fn start(client: Client) {
	begin(client, true);
}

pub(crate) fn dictate(client: Client) {
	begin(client, false);
}

pub(crate) fn can_read(client: Client) -> bool {
	is_live(client) && client.composer.voice.panel.with(|panel| panel.connected && panel.answered)
}

pub(crate) fn read(client: Client, text: &str) {
	if !can_read(client) || text.trim().is_empty() {
		return;
	}

	match HistoryText::new(text) {
		Ok(text) => client.composer.voice.speech.with(|pending| {
			if pending.is_none() {
				*pending = Some(text);
			}
		}),
		Err(_) => client.chat_error("This reply is too long to read aloud in one request.".into()),
	}
}

/// Only a matching session receipt may replace provisional text.
pub(crate) fn captions(client: Client) -> Vec<(String, &'static str, String)> {
	let state = client.composer.voice;
	let Some(work) = client.selected.get() else { return Vec::new() };
	let active = state.target.get();

	state.revision.get();

	state.transcripts.with(|transcripts| {
		if transcripts.is_empty() {
			return Vec::new();
		}

		let active_call =
			|call: &Transcript| active.as_ref().is_some_and(|target| target.id == call.session);
		let source = client.snapshot.with(|snapshot| {
			snapshot.as_ref().and_then(|snapshot| snapshot.runtime_source.clone())
		});

		transcripts.retain(|call| call.source == source);

		if transcripts.iter().any(|call| call.work == work && !active_call(call)) {
			let pages = client.timeline.get();
			let history = client.history.get();
			let index = History::new(
				&pages,
				history.as_deref(),
				active.as_ref().map(|target| target.id.as_str()),
			);

			for call in
				transcripts.iter_mut().filter(|call| call.work == work && !active_call(call))
			{
				if index.contains(call.session.as_str()) {
					call.rows.clear();
				} else if let Some(AgentHistoryResult::Available { entries, .. }) =
					history.as_deref()
					&& pages.is_empty()
				{
					captions::reconcile_captions(
						&call.session,
						&mut call.rows,
						&mut call.matched,
						entries,
					);
				}
			}

			transcripts.retain(|call| !call.rows.is_empty() || active_call(call));
		}

		transcripts
			.iter()
			.filter(|call| call.work == work)
			.flat_map(|call| captions::presentation_captions(call.rows.iter()))
			.map(|row| (row.key, row.role, row.text))
			.collect()
	})
}

fn begin(client: Client, live: bool) {
	let state = client.composer.voice;

	if state.target.get().is_some() {
		if in_background(client) {
			client.chat_error("End the current voice call before using the microphone.".into());
		}

		return;
	}

	let Some(profile) = client.profile.get().filter(|_| client.snapshot.get().is_some()) else {
		client.chat_error("Connect to the service before using voice.".into());

		return;
	};
	let work = client.selected.get();

	if let Some(work) = &work
		&& client.snapshot.with(|s| s.as_ref().is_none_or(|s| s.archived_work_ids.contains(work)))
	{
		client.chat_error("Open an active conversation before using voice.".into());

		return;
	}

	client.chat_alert.set(None);

	let options = if live {
		match live::options(client, work.as_deref()) {
			Ok(options) => Some(options),
			Err(message) => return client.chat_error(message),
		}
	} else {
		state.recording.replace(Some(dictation::Recording::new(client.draft.get())));

		None
	};
	let id = EntityId::new(crate::request_id()).expect("bounded session identity");
	let target = Target { id: id.clone(), work, project: client.project.get(), live };

	state.panel.set(Panel {
		status: if live { "Preparing audio…" } else { "Starting microphone…" }.into(),
		..Panel::default()
	});
	state.levels.set([0.; 7]);
	state.target.set(Some(target.clone()));

	client.composer.owner.run(|| {
		prelude::spawn(async move {
			let result = run(client, profile, target, options).await;

			if live {
				client.refresh();
			}
			if state.owns(&id) {
				if let Err(message) = result {
					state.report(client, live, message);
				}

				state.retire();
			}
		});
	});
}

async fn run(
	client: Client,
	profile: ClientProfile,
	target: Target,
	options: Option<AgentVoiceOptions>,
) -> Result<(), String> {
	let state = client.composer.voice;
	let sleep = Sleep::observe();
	let source = client.snapshot.get().and_then(|s| s.runtime_source.clone());
	let current = || {
		if !state.owns(&target.id) {
			return false;
		}
		if !target.live && client.section.get() != Section::Chat {
			cancel_dictation(client);

			return false;
		}

		!sleep.detected()
			&& client.profile.with(|p| p.as_ref() == Some(&profile))
			&& client.snapshot.with(|s| {
				s.as_ref().is_some_and(|snapshot| {
					snapshot.runtime_source == source
						&& target.work.as_ref().is_none_or(|work| {
							!snapshot.archived_work_ids.contains(work)
								&& snapshot.work_items.iter().any(|item| item.id == *work)
						})
				})
			})
	};

	if !current() {
		return Ok(());
	}

	let input = preferences::microphone_input();

	if let Some(device) = platform::authorize(input, target.live, current).await? {
		if let Some(options) = options {
			live::run(client, &target, profile.clone(), device, options, current).await?;
		} else {
			dictation::run(client, &target, profile.clone(), device, current).await?;
		}
	}

	if sleep.detected() {
		return Err("Voice stopped because your Mac went to sleep.".into());
	}

	Ok(())
}

#[cfg(test)]
mod tests {
	use nsh_core::element::{self, Runtime};

	use crate::composer::voice::{self, Client, EntityId, HistoryText, State, Target};

	#[test]
	fn retiring_a_session_discards_its_pending_speech_and_rejects_late_results() {
		let runtime = Runtime::default();
		let _entered = runtime.enter();
		let (owner, state) = element::create_root(State::new);
		let first = EntityId::new("first").unwrap();
		let second = EntityId::new("second").unwrap();
		let target =
			|id| Target { id, work: Some("conversation".into()), project: None, live: true };

		state.target.set(Some(target(first.clone())));
		state.speech.replace(Some(HistoryText::new("read me").unwrap()));

		assert!(state.owns(&first));

		state.retire();
		state.target.set(Some(target(second.clone())));

		assert!(!state.owns(&first));
		assert!(state.owns(&second));
		assert!(state.speech.get().is_none());

		owner.dispose();
	}

	#[test]
	fn live_conversation_follows_its_owner_across_sections_and_return_navigation() {
		let runtime = Runtime::default();
		let _entered = runtime.enter();
		let (owner, client) = element::create_root(Client::new);

		client.open("first".into());
		client.draft.set("Keep the first draft".into());

		let state = client.composer.voice;

		state.target.set(Some(Target {
			id: EntityId::new("live").unwrap(),
			work: Some("first".into()),
			project: None,
			live: true,
		}));

		assert!(voice::is_live(client));
		assert!(!voice::can_read(client));

		state.panel.update(|panel| {
			panel.connected = true;
			panel.answered = true;
		});

		client.section.set(crate::Section::Work);

		assert!(voice::in_background(client));

		client.open("second".into());

		assert!(!voice::is_live(client));
		assert!(!voice::can_read(client));

		voice::read(client, "do not speak the other conversation");

		assert!(state.speech.get().is_none());

		client.open("first".into());

		assert!(voice::can_read(client));

		voice::read(client, "speak this");

		assert_eq!(state.speech.get().unwrap().as_str(), "speak this");
		assert_eq!(client.draft.get(), "Keep the first draft");

		client.open("second".into());

		voice::stop(client);

		assert!(!voice::in_background(client));
		assert!(!voice::is_live(client));

		owner.dispose();
	}
}
