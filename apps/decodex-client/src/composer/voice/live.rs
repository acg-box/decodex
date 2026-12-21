//! Negotiate one native WebRTC connection. Signaling does not grant
//! microphone access until the peer confirms a connected transport.
use std::{
	collections::BTreeSet,
	time::{Duration, Instant},
};

use decodex_protocol::{
	AgentClient, AgentVoiceOptions, AgentVoicePhase, AgentVoiceRequest, ClientProfile, EntityId,
	VoiceSdp,
};
use nsh_core::prelude::{batch, timer};

use super::{
	Target, Transcript,
	exchange::Exchange,
	preferences,
	transport::{Command, Transport},
	update_caption,
};
use crate::Client;

const LOST: &str = "Connection lost. Voice stopped.";

pub(super) fn options(client: Client, work: Option<&str>) -> Result<AgentVoiceOptions, String> {
	let mut options = preferences::options(client, work)?;
	if work.is_none() {
		options.draft = Some(super::super::draft(client));
	}
	let existing_thread = client.snapshot.get().is_some_and(|snapshot| {
		snapshot
			.work_items
			.iter()
			.any(|item| Some(item.id.as_str()) == work && item.codex_thread_id.is_some())
	});
	if !existing_thread {
		let mut execution = super::super::execution(client);
		if work.is_none() && execution.permission_mode.is_none() {
			execution.permission_mode = Some(crate::settings::permissions());
		}
		options.execution = Some(Box::new(execution));
	}
	Ok(options)
}

pub(super) fn mute(client: Client) {
	let state = client.composer.voice;
	let panel = state.panel.get();
	if !panel.connected {
		return;
	}
	let muted = !panel.muted;
	if state.call.with(|call| call.as_ref().is_some_and(|call| call.command(Command::Mute(muted))))
	{
		state.panel.update(|panel| panel.muted = muted);
		state.levels.set([0.; 7]);
	} else {
		state.retire();
		client.error("Microphone control failed. Voice stopped.".into());
	}
}

pub(super) async fn run(
	client: Client,
	target: &Target,
	profile: ClientProfile,
	device: u32,
	options: AgentVoiceOptions,
	current: impl Fn() -> bool,
) -> Result<(), String> {
	let state = client.composer.voice;
	let work =
		target.work.clone().unwrap_or_else(|| format!("conversation-{}", crate::request_id()));
	let work_id = EntityId::new(&work).map_err(|_| "Open a conversation before starting voice.")?;
	let call = Transport::start_device(device).map_err(|error| error.message())?;
	state.call.replace(Some(call));
	let session = &target.id;
	state.transcripts.with(|transcripts| {
		transcripts.push(Transcript {
			work: work.clone(),
			source: client.snapshot.get().and_then(|snapshot| snapshot.runtime_source.clone()),
			session: session.clone(),
			rows: Vec::new(),
			matched: BTreeSet::new(),
		})
	});
	let mut service =
		Exchange::new(AgentVoiceRequest::Stop { session_id: session.clone() }, move |request| {
			let client = AgentClient::new(profile.clone());
			async move { client.voice(request).await }
		});
	let mut signaling = false;
	let mut next_poll = Instant::now();
	let mut published = target.work.is_some();
	let mut bound = published;
	while current() {
		let Some(snapshot) = client.snapshot.get() else { break };
		if snapshot.archived_work_ids.contains(&work) {
			break;
		}
		let present = snapshot.work_items.iter().any(|item| item.id == work);
		if published && !present {
			break;
		}
		published |= present;

		if !poll_media(client, session, &work_id, &options, &mut service, &mut signaling)? {
			break;
		}
		if !poll_service(client, &work, &mut bound, &mut service)? {
			break;
		}
		if signaling && Instant::now() >= next_poll {
			service
				.send(|| {
					next_poll = Instant::now() + Duration::from_millis(100);
					Some(if let Some(text) = state.speech.replace(None) {
						AgentVoiceRequest::Speak { session_id: session.clone(), text }
					} else {
						AgentVoiceRequest::Poll { session_id: session.clone() }
					})
				})
				.map_err(|_| LOST)?;
		}
		timer(Duration::from_millis(50)).await;
	}
	Ok(())
}

fn poll_media(
	client: Client,
	session: &EntityId,
	work_id: &EntityId,
	options: &AgentVoiceOptions,
	service: &mut Exchange<AgentVoiceRequest, decodex_protocol::AgentVoiceStatus>,
	signaling: &mut bool,
) -> Result<bool, String> {
	let state = client.composer.voice;
	let mut changed = false;
	for _ in 0..128 {
		let Some(event) = state.call.with(|call| call.as_ref()?.poll()) else { break };
		match event["type"].as_str() {
			Some("offer") if !*signaling => {
				let offer = event["sdp"]
					.as_str()
					.and_then(|sdp| VoiceSdp::new(sdp.into()).ok())
					.ok_or("Could not start the audio connection.")?;
				service
					.send(|| {
						Some(AgentVoiceRequest::Start {
							session_id: session.clone(),
							work_id: work_id.clone(),
							offer,
							options: options.clone(),
						})
					})
					.map_err(|_| LOST)?;
				state.panel.update(|panel| panel.status = "Connecting…".into());
				*signaling = true;
			},
			Some("connected") => state.panel.update(|panel| panel.connected = true),
			Some("status") => state.panel.update(|panel| {
				panel.status = event["message"].as_str().unwrap_or("Connecting…").into();
			}),
			Some("caption") => {
				state.transcripts.with(|transcripts| {
					if let Some(call) =
						transcripts.last_mut().filter(|call| call.session == *session)
					{
						update_caption(&event["event"], &mut call.rows);
					}
				});
				changed = true;
			},
			Some("error") => return Err(event["message"].as_str().unwrap_or(LOST).into()),
			Some("ended") => return Ok(false),
			_ => {},
		}
	}
	if changed {
		state.revision.update(|revision| *revision += 1);
	}
	if !state.panel.get_untracked().muted {
		state.level(state.call.with(|call| call.as_ref().map_or(0., Transport::level)));
	}
	Ok(true)
}

fn poll_service(
	client: Client,
	work: &str,
	bound: &mut bool,
	service: &mut Exchange<AgentVoiceRequest, decodex_protocol::AgentVoiceStatus>,
) -> Result<bool, String> {
	let state = client.composer.voice;
	if let Some(response) = service.poll().map_err(|_| LOST)? {
		match response.phase {
			AgentVoicePhase::Connecting => {},
			AgentVoicePhase::Ready => {
				if !*bound {
					*bound = true;
					// Only the untouched originating editor follows a newly reserved call.
					let follow =
						state.current(client, true) && client.section.get() == crate::Section::Chat;
					batch(|| {
						state.target.update(|target| {
							if let Some(target) = target {
								target.work = Some(work.to_owned());
							}
						});
						if follow {
							client.open(work.to_owned());
						}
					});
				}
				if !state.panel.get_untracked().answered
					&& let Some(answer) = response.answer
				{
					if !state.call.with(|call| {
						call.as_ref().is_some_and(|call| {
							call.command(Command::Answer(answer.as_str().into()))
						})
					}) {
						return Err(LOST.into());
					}
					state.panel.update(|panel| panel.answered = true);
				}
				if let Some(message) = response.message {
					client.error(message.as_str().into());
				}
			},
			AgentVoicePhase::Ended | AgentVoicePhase::Failed => {
				if let Some(message) = response.message {
					return Err(message.as_str().into());
				}
				if response.phase == AgentVoicePhase::Failed {
					return Err(LOST.into());
				}
				return Ok(false);
			},
		}
	}
	Ok(true)
}
