//! Keep each speaker’s partial transcript until the matching history receipt arrives.
use std::collections::BTreeSet;

use serde_json::Value;

use decodex_protocol::{AgentHistoryEntryDto, EntityId};

#[derive(Clone, Debug)]
pub(super) struct Caption {
	pub(super) key: String,
	pub(super) complete: bool,
	turn: String,
	pub(super) role: &'static str,
	pub(super) text: String,
}

pub(super) fn presentation_captions<'a>(
	captions: impl Iterator<Item = &'a Caption>,
) -> Vec<Caption> {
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

pub(super) fn reconcile_captions(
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
pub(super) fn drain_caption_events(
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

/// Keep each turn until history can replace it, including interleaved final updates.
pub(super) fn update_caption(event: &Value, captions: &mut Vec<Caption>) {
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
				key: crate::request_id(),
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
				key: crate::request_id(),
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
			key: crate::request_id(),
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

fn adopt_created_caption(id: &str, role: &'static str, captions: &mut Vec<Caption>) {
	if !captions.iter().any(|c| c.turn == id) {
		if let Some(caption) =
			captions.iter_mut().rev().find(|c| c.turn.is_empty() && c.role == role && !c.complete)
		{
			// Adopt provisional text; the creation snapshot replaces that same caption.
			caption.turn = id.into();
		} else {
			captions.push(Caption {
				key: crate::request_id(),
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
	use crate::composer::voice::captions;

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
			captions::update_caption(
				&serde_json::json!({"type":"turn.done","turn":{"id":id,"role":role,"transcript":text}}),
				&mut captions,
			);
		}

		let first = captions::presentation_captions(captions[..2].iter());
		let continued = captions::presentation_captions(captions[..3].iter());

		assert_eq!(continued.len(), 2);
		assert_eq!(first[1].key, continued[1].key);
		assert_eq!(continued[1].text, "One, two\n\nThree, four");

		let interrupted = captions::presentation_captions(captions.iter());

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

			captions::update_caption(
				&serde_json::json!({"type":kind,"item":{"text":first}}),
				&mut captions,
			);

			let key = captions.last().unwrap().key.clone();

			captions::update_caption(
				&serde_json::json!({"type":"turn.created","turn":{"id":id,"role":role,"transcript":first}}),
				&mut captions,
			);

			assert_eq!(
				captions.last().unwrap().key,
				key,
				"Turn identity must adopt its provisional caption"
			);

			captions::update_caption(
				&serde_json::json!({"type":kind,"item":{"text":rest}}),
				&mut captions,
			);
			captions::update_caption(
				&serde_json::json!({"type":"turn.delta","turn_id":id,"delta":rest}),
				&mut captions,
			);

			assert_eq!(
				captions.last().unwrap().text,
				format!("{first}{rest}"),
				"Parallel flat events must not double live text"
			);

			captions::update_caption(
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
			captions::update_caption(&event, &mut captions);
		}

		assert_eq!(
			captions.iter().map(|c| (c.role, c.text.as_str())).collect::<Vec<_>>(),
			vec![("user", "Hello, world!"), ("assistant", "Hi")]
		);

		captions::update_caption(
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
			captions::update_caption(&event, &mut captions);
		}

		assert_eq!(
			captions.iter().map(|c| (c.role, c.text.as_str(), c.complete)).collect::<Vec<_>>(),
			vec![
				("user", "Hello, world!", true),
				("assistant", "Reply.", true),
				("user", "Another sentence.", true)
			]
		);

		captions::update_caption(
			&serde_json::json!({"type":"input_transcript.added","item":{"text":"discard"}}),
			&mut captions,
		);
		captions::update_caption(
			&serde_json::json!({"type":"turn.done","turn":{"role":"user","transcript":""}}),
			&mut captions,
		);

		assert_eq!(captions.len(), 4);
		assert!(captions[3].text.is_empty() && captions[3].complete);

		captions::update_caption(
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
				captions::update_caption(
					&serde_json::json!({"type":"turn.done","turn":{"role":"user","transcript":prefix.clone()+suffix}}),
					&mut captions,
				);
			} else {
				for text in [&*prefix, suffix] {
					captions::update_caption(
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

		captions::update_caption(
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
		let failure = captions::drain_caption_events(&mut captions, || pending.pop_front());

		assert_eq!(failure.as_deref(), Some("The audio device disconnected."));
		assert!(pending.is_empty());
		assert_eq!(
			captions.iter().map(|c| (c.role, c.text.as_str(), c.complete)).collect::<Vec<_>>(),
			vec![("user", "Corrected final.", true), ("assistant", "Reply", false)]
		);

		let mut polled = 0;
		let failure = captions::drain_caption_events(&mut captions, || {
			polled += 1;

			Some(serde_json::json!({"type":"level"}))
		});

		assert!(failure.is_none());
		assert_eq!(polled, 128, "Retirement must not wait for an ongoing producer");
	}
}
