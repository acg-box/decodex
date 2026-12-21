//! Project saved native and local speech once per call. A stable closing
//! boundary keeps the disclosure open when an older page is prepended.
use crate::{
	Client,
	composer::{button, hint, ink, muted},
	icon,
	timeline::metrics,
};
use decodex_protocol::{
	AgentHistoryEntryDto, AgentHistoryResult, AgentTimelineContent, AgentTimelineEntry,
	AgentTimelinePage, AgentVoicePresentation,
};
use nsh_base::text_view::Parser;
use nsh_core::prelude::{
	Accessible, ClipboardWrite, Element, FluentBuilder, Interactive, ParentElement, Styled, View,
	deg, dynamic, px, relative, rgb, rgba, set_clipboard_text, set_timeout, signal, spawn, text,
	view,
};
use std::{
	borrow::Borrow,
	collections::{BTreeMap, HashMap, HashSet},
	rc::Rc,
	time::Duration,
};

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Disposition {
	Normal,
	Skip,
	Show(Rc<Conversation>),
}

#[derive(Debug, PartialEq)]
pub(crate) struct Conversation {
	pub session: String,
	pub text: String,
	presentation: Option<AgentVoicePresentation>,
	failed: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Key<'a> {
	Voice(&'a str, &'a str),
	Message(&'a str, &'a str),
}

#[derive(Default)]
pub(crate) struct History<'a> {
	native: HashMap<(&'a str, Key<'a>), Disposition>,
	saved: HashMap<i64, Disposition>,
}

fn key(entry: &AgentTimelineEntry) -> Option<Key<'_>> {
	match &entry.content {
		AgentTimelineContent::VoiceBoundary { session_id, item_id, .. }
		| AgentTimelineContent::Speech { session_id, item_id, .. } =>
			Some(Key::Voice(session_id, item_id)),
		AgentTimelineContent::Item { turn_id, item_id, kind, .. } if kind == "userMessage" =>
			Some(Key::Message(turn_id, item_id)),
		_ => None,
	}
}

impl<'a> History<'a> {
	pub(crate) fn native(&self, thread: &str, entry: &AgentTimelineEntry) -> Disposition {
		key(entry)
			.and_then(|id| self.native.get(&(thread, id)))
			.cloned()
			.unwrap_or(Disposition::Normal)
	}

	pub(super) fn contains(&self, session: &str) -> bool {
		self.native.values().chain(self.saved.values()).any(|item| {
			matches!(item, Disposition::Show(call) if call.session == session && !call.text.is_empty())
		})
	}

	pub(crate) fn saved(&self, entry: &AgentHistoryEntryDto) -> Disposition {
		self.saved.get(&entry.id).cloned().unwrap_or(Disposition::Normal)
	}

	pub(crate) fn new(
		pages: &'a [AgentTimelinePage],
		history: Option<&AgentHistoryResult>,
		active: Option<&str>,
	) -> Self {
		let mut index = Self::default();
		let local: Vec<_> = match history {
			Some(AgentHistoryResult::Available { entries, .. }) => entries.iter().collect(),
			_ => Vec::new(),
		};
		let presentation = |session: &str| {
			local
				.iter()
				.filter_map(|entry| entry.receipt.as_ref())
				.filter(|receipt| receipt.voice_session_id.as_deref() == Some(session))
				.filter_map(|receipt| receipt.voice.as_ref())
				.max_by_key(|voice| voice.duration_ms.is_some())
				.cloned()
		};
		let mut native = HashSet::new();
		let mut sources = BTreeMap::<&str, Vec<&AgentTimelineEntry>>::new();
		let mut seen = HashSet::new();
		for page in pages {
			for entry in &page.entries {
				let thread =
					page.source_threads.get(&entry.position).unwrap_or(&page.thread_id).as_str();
				if let Some(id) = key(entry)
					&& seen.insert((thread, id))
				{
					sources.entry(thread).or_default().push(entry);
				}
			}
		}
		for (thread, entries) in sources {
			for group in groups(&entries) {
				let rows = &mut index.native;
				for &position in &group.indices {
					rows.insert(
						(thread, key(entries[position]).expect("voice item")),
						Disposition::Skip,
					);
				}
				if group.hidden() || active == Some(group.session.as_str()) {
					continue;
				}
				let anchor = key(entries[group.anchor_index(&entries)]).expect("voice boundary");
				native.insert(group.session.clone());
				let call = Conversation {
					presentation: presentation(&group.session),
					session: group.session,
					text: group.text,
					failed: group.failed,
				};
				rows.insert((thread, anchor), Disposition::Show(Rc::new(call)));
			}
		}
		for (indices, text) in saved_groups(&local) {
			let first = local[indices[0]];
			let Some(session) = first.receipt.as_ref().and_then(|r| r.voice_session_id.as_deref())
			else {
				continue;
			};
			for position in indices {
				index.saved.insert(local[position].id, Disposition::Skip);
			}
			if native.contains(session) || active == Some(session) || text.trim().is_empty() {
				continue;
			}
			let presentation = presentation(session);
			if !pages.is_empty()
				&& !presentation.as_ref().is_some_and(|voice| voice.duration_ms.is_some())
			{
				continue;
			}
			index.saved.insert(
				first.id,
				Disposition::Show(Rc::new(Conversation {
					session: session.into(),
					text,
					presentation,
					failed: false,
				})),
			);
		}
		index
	}
}

pub(crate) fn block(
	client: Client,
	call: Rc<Conversation>,
	expanded: impl Fn() -> bool + Copy + 'static,
	toggle: impl Fn() + 'static,
) -> View {
	let title = if call.failed {
		"Voice conversation failed"
	} else if call.text.is_empty() {
		"Voice conversation (awaiting transcript)"
	} else {
		"Voice conversation"
	};
	let divider = || view().flex_1().h(px(0.5)).bg(rgba(0x80879755));
	let header = view()
		.flex_row()
		.items_center()
		.gap(px(8.))
		.child(divider())
		.child(
			button(title)
				.h(px(24.))
				.px(px(6.))
				.gap(px(4.))
				.on_press(toggle)
				.child(text(title).text_size(px(11.5)).text_color(|| rgb(muted())))
				.label(move || {
					format!("{} voice transcript", if expanded() { "Hide" } else { "Show" })
				})
				.child(
					view()
						.size(px(10.))
						.transition_transform()
						.ease_out()
						.duration(crate::composer::motion_ms)
						.rotate(move || deg(if expanded() { 0. } else { -90. }))
						.child(icon("chevron-down", 10., muted)),
				),
		)
		.child(divider());
	let mut body = view().test_id("voice-history-block").w_full().gap(px(6.)).child(header);
	if call.text.is_empty() {
		return body;
	}
	let copied = signal(false);
	let detail = call.clone();
	let presentation = call.presentation.as_ref();
	let summary = metrics::voice(
		presentation.and_then(|v| v.duration_ms),
		presentation.and_then(|v| v.spend.as_ref()),
	);
	body = body.child(dynamic(move || {
		if !expanded() {
			return view().test_id("voice-history-preview").selectable(true).child(
				text(preview(&detail.text))
					.text_size(px(12.5))
					.line_height(px(20.))
					.text_color(|| rgb(ink())),
			);
		}
		view().test_id("voice-history-transcript").gap(px(16.)).children(
			transcript_turns(&detail.text).into_iter().map(|(role, text)| {
				let user = role == "user";
				view()
					.selectable(true)
					.when(user, |v| {
						v.self_end()
							.max_w(relative(0.78))
							.px(px(14.))
							.py(px(7.))
							.rounded(px(14.))
							.bg(rgba(if crate::dark() { 0x323e5394 } else { 0x486da015 }))
					})
					.child(crate::timeline::response(&text))
			}),
		)
	}));
	body.child(
		view().flex_row().items_center().flex_wrap().gap(px(6.)).child(summary).child(
			button("Copy voice transcript")
				.size(px(24.))
				.tooltip(hint("Copy voice transcript"))
				.on_press(move || {
					let content = call.text.clone();
					spawn(async move {
						match set_clipboard_text(content).await {
							ClipboardWrite::Written => {
								copied.set(true);
								set_timeout(Duration::from_millis(1400), move || copied.set(false));
							},
							ClipboardWrite::Failed =>
								client.error("Could not copy the transcript. Try again.".into()),
							ClipboardWrite::Requested => {},
						}
					});
				})
				.child(dynamic(move || {
					icon(if copied.get() { "confirm" } else { "copy" }, 12., muted)
				})),
		),
	)
}

struct Group {
	pub indices: Vec<usize>,
	pub session: String,
	pub text: String,
	pub ended: bool,
	pub failed: bool,
}
impl Group {
	pub fn anchor_index<T: Borrow<AgentTimelineEntry>>(&self, entries: &[T]) -> usize {
		// Keep the outer history anchor and disclosure state on the same stable boundary.
		self.indices.iter().rev().copied().find(|i| {
            matches!(&entries[*i].borrow().content, AgentTimelineContent::VoiceBoundary { kind, .. } if kind == "realtimeSessionClosed")
        }).unwrap_or(self.indices[0])
	}

	pub fn hidden(&self) -> bool {
		self.ended && self.text.trim().is_empty()
	}
}
fn groups<T: Borrow<AgentTimelineEntry>>(entries: &[T]) -> Vec<Group> {
	let mut result: Vec<Group> = Vec::new();
	let mut latest: Option<usize> = None;

	for (index, entry) in entries.iter().enumerate() {
		let (session, start) = match &entry.borrow().content {
			AgentTimelineContent::VoiceBoundary { session_id, kind, .. } =>
				(session_id, kind == "realtimeSessionStarted"),
			AgentTimelineContent::Speech { session_id, .. } => (session_id, false),
			AgentTimelineContent::Item { kind, text, attachments, .. } if kind == "userMessage" => {
				let current = latest.or_else(|| result.iter().rposition(|group| !group.ended));

				if attachments.is_empty()
					&& let Some(delegation) = delegation(text)
					&& let Some(group) = current.map(|i| &mut result[i])
					&& (!group.ended || delegation.source == "transcript_tail_flush")
				{
					// Native speech is the transcript. Handoff input is a task instruction;
					// it must not become a second conversation or an extra spoken sentence.
					if let Some(transcript) = delegation.transcript {
						merge_tail(&mut group.text, &unescape(transcript));
					}

					group.indices.push(index);
				} else {
					latest = None;
				}

				continue;
			},
			_ => continue,
		};
		let group = if !start { result.iter().rposition(|g| g.session == *session) } else { None };
		let group = group.unwrap_or_else(|| {
			result.push(Group {
				indices: vec![],
				session: session.clone(),
				text: String::new(),
				ended: false,
				failed: false,
			});

			result.len() - 1
		});

		latest = Some(group);

		let group = &mut result[group];

		group.indices.push(index);

		match &entry.borrow().content {
			AgentTimelineContent::Speech { role, text, truncated, .. } => {
				if text.trim().is_empty() && !truncated {
					continue;
				}
				if !group.text.is_empty() {
					group.text.push('\n');
				}

				group.text.push_str(&format!("{role}: {text}"));

				if *truncated {
					group.text.push_str(" [Transcript shortened]");
				}
			},
			AgentTimelineContent::VoiceBoundary { kind, outcome, .. }
				if kind != "realtimeSessionStarted" =>
			{
				group.ended = true;
				group.failed = outcome.as_deref() == Some("failed");
			},
			_ => {},
		}
	}

	result
}

/// Group the saved fallback with the same call boundary as native history.
/// Interleaved task output and typed messages do not split an identified call.
fn saved_groups(entries: &[&AgentHistoryEntryDto]) -> Vec<(Vec<usize>, String)> {
	let mut groups: Vec<(Vec<usize>, String)> = Vec::new();
	let mut sessions = BTreeMap::new();

	for (index, entry) in entries.iter().enumerate() {
		let voice = entry.receipt.as_ref().filter(|receipt| {
			matches!(
				(receipt.event_kind.as_str(), entry.kind.as_str()),
				("voice_user", "user") | ("voice_assistant", "assistant")
			)
		});

		if let Some(id) = voice.and_then(|receipt| receipt.voice_session_id.as_deref()) {
			let group = *sessions.entry(id).or_insert_with(|| {
				groups.push((Vec::new(), String::new()));

				groups.len() - 1
			});
			let (indices, text) = &mut groups[group];

			indices.push(index);

			if !text.is_empty() {
				text.push('\n');
			}
			if !entry.text.trim().is_empty() {
				text.push_str(&format!("{}: {}", entry.kind, entry.text));
			}
		}
	}

	groups
}

fn normalized(text: &str) -> String {
	text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn merge_tail(text: &mut String, tail: &str) {
	let existing: Vec<_> = text.lines().collect();
	let incoming: Vec<_> = tail.lines().collect();

	// A bounded upstream tail may contain only a suffix of the committed transcript.
	if !tail.is_empty() && normalized(text).ends_with(&normalized(tail)) {
		return;
	}

	let overlap = (0..=existing.len().min(incoming.len()))
		.rev()
		.find(|&n| {
			existing[existing.len() - n..]
				.iter()
				.zip(&incoming[..n])
				.all(|(a, b)| normalized(a) == normalized(b))
		})
		.unwrap_or(0);
	let remainder = incoming[overlap..].join("\n");

	if !text.is_empty() && !remainder.is_empty() {
		text.push('\n');
	}

	text.push_str(&remainder);
}

pub(crate) struct Delegation<'a> {
	pub source: &'a str,
	input: &'a str,
	pub transcript: Option<&'a str>,
}

pub(crate) fn delegation(text: &str) -> Option<Delegation<'_>> {
	let body = text
		.trim()
		.strip_prefix("<realtime_delegation>")?
		.strip_suffix("</realtime_delegation>")?
		.trim();
	let (source, body) = if let Some(body) = body.strip_prefix("<source>") {
		let (source, body) = body.split_once("</source>")?;

		if !matches!(source.trim(), "handoff" | "transcript_tail_flush") {
			return None;
		}

		(source.trim(), body.trim())
	} else {
		("handoff", body)
	};
	let (input, rest) = body.strip_prefix("<input>")?.split_once("</input>")?;
	let rest = rest.trim();
	let transcript = if rest.is_empty() {
		None
	} else {
		Some(rest.strip_prefix("<transcript_delta>")?.strip_suffix("</transcript_delta>")?.trim())
	};

	Some(Delegation { source, input: input.trim(), transcript })
}

pub(crate) fn handoff(text: &str) -> Option<String> {
	let Delegation { source, input, transcript } = delegation(text)?;
	let text = if source == "transcript_tail_flush" {
		transcript?.to_owned()
	} else if let Some(transcript) = transcript.filter(|t| *t != input.trim()) {
		format!("{}\n\n{}", input.trim(), transcript)
	} else {
		input.trim().to_owned()
	};

	Some(unescape(&text))
}

pub(crate) fn unescape(text: &str) -> String {
	text.replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}

/// Preview the first user utterance, or the first available speech without user input.
pub(crate) fn preview(text: &str) -> String {
	let turns = transcript_turns(text);
	let turn = turns
		.iter()
		.find(|(role, text)| *role == "user" && !text.trim().is_empty())
		.or_else(|| turns.iter().find(|(_, text)| !text.trim().is_empty()));
	let plain = turn
		.map(|(_, text)| Parser::new().markdown(text).plain_text())
		.unwrap_or_default()
		.split_whitespace()
		.collect::<Vec<_>>()
		.join(" ");
	let mut excerpt = plain.chars().take(160).collect::<String>();

	if plain.chars().count() > 160 {
		excerpt.push('…')
	}

	excerpt
}

fn transcript_turns(text: &str) -> Vec<(&str, String)> {
	let mut turns: Vec<(&str, String)> = Vec::new();

	for line in text.lines() {
		let speech = line
			.strip_prefix("user: ")
			.map(|text| ("user", text))
			.or_else(|| line.strip_prefix("assistant: ").map(|text| ("assistant", text)));

		if let Some((role, text)) = speech {
			if let Some(last) = turns.last_mut().filter(|last| last.0 == role) {
				last.1.push_str("\n\n");
				last.1.push_str(text);
			} else {
				turns.push((role, text.into()));
			}
		} else if let Some(last) = turns.last_mut() {
			last.1.push('\n');
			last.1.push_str(line);
		} else {
			turns.push(("assistant", line.into()));
		}
	}

	turns
}

#[cfg(test)]
mod tests {
	use super::{self as history, AgentTimelineContent, AgentTimelineEntry};
	fn entry(content: AgentTimelineContent) -> AgentTimelineEntry {
		AgentTimelineEntry { position: 0, content }
	}
	fn boundary(id: &str, start: bool) -> AgentTimelineEntry {
		entry(AgentTimelineContent::VoiceBoundary {
			item_id: id.into(),
			session_id: "call".into(),
			kind: if start { "realtimeSessionStarted" } else { "realtimeSessionClosed" }.into(),
			outcome: None,
		})
	}
	fn speech(role: &str, text: &str) -> AgentTimelineEntry {
		entry(AgentTimelineContent::Speech {
			item_id: text.into(),
			session_id: "call".into(),
			role: role.into(),
			text: text.into(),
			truncated: false,
		})
	}
	fn message(text: &str) -> AgentTimelineEntry {
		entry(AgentTimelineContent::Item {
			collaboration: None,
			turn_id: "turn".into(),
			item_id: text.into(),
			kind: "userMessage".into(),
			phase: None,
			text: text.into(),
			truncated: false,
			activity: None,

			attachments: vec![],
		})
	}
	#[test]
	fn native_projection_has_one_stable_anchor_and_ignores_repeated_pages() {
		let mut first: history::AgentTimelinePage = serde_json::from_value(serde_json::json!({
			"thread_id":"thread", "entries":[], "next_cursor":null, "weather":{},
			"active_realtime_session_at_page_start":null
		}))
		.unwrap();
		let mut last = first.clone();
		first.entries = vec![boundary("opening", true), speech("user", "Hello")];
		last.entries =
			vec![speech("user", "Hello"), speech("assistant", "Hi"), boundary("closing", false)];
		let pages = [first, last];
		let index = history::History::new(&pages, None, None);
		let disposition = |entry| index.native("thread", entry);
		assert_eq!(disposition(&pages[0].entries[0]), history::Disposition::Skip);
		assert_eq!(disposition(&pages[1].entries[0]), history::Disposition::Skip);
		let history::Disposition::Show(call) = disposition(&pages[1].entries[2]) else {
			panic!("missing group")
		};
		assert_eq!(call.text, "user: Hello\nassistant: Hi");
		assert!(index.contains("call"));
		assert_eq!(
			index.native("another thread", &pages[1].entries[2]),
			history::Disposition::Normal
		);
		let active = history::History::new(&pages, None, Some("call"));
		assert!(!active.contains("call"));
		assert_eq!(active.native("thread", &pages[1].entries[2]), history::Disposition::Skip);
	}

	#[test]
	fn speech_received_after_close_stays_in_the_same_complete_call() {
		let calls = history::groups(&[
			boundary("start", true),
			speech("user", "Question"),
			boundary("end", false),
			speech("assistant", "Late final words"),
			boundary("end", false),
		]);

		assert_eq!(calls.len(), 1);
		assert!(calls[0].ended);
		assert_eq!(calls[0].text, "user: Question\nassistant: Late final words");

		let repeated = history::groups(&[
			boundary("start", true),
			speech("user", "First"),
			boundary("end", false),
			boundary("start-again", true),
			speech("user", "Second"),
			boundary("end-again", false),
		]);

		assert_eq!(
			repeated.len(),
			2,
			"a new start is a new call even when a provider reuses its session ID"
		);
	}
	#[test]
	fn saved_voice_groups_keep_calls_separate_without_grouping_normal_messages() {
		let make = |id, kind: &str, session: Option<&str>| decodex_protocol::AgentHistoryEntryDto {
			id,
			kind: kind.into(),
			text: format!("message {id}"),
			created_at_micros: id,
			native_source: None,
			turn_id: None,
			weather: vec![],
			activity: None,
			usage: None,
			duration_ms: None,
			receipt: session.map(|session| decodex_protocol::AgentHistoryReceiptDto {
				voice: None,
				unsent_reason: None,
				voice_session_id: Some(session.into()),
				event_kind: format!("voice_{kind}"),
				delivered_turn_id: None,
				disposed: true,
			}),
		};
		let entries = [
			make(1, "user", Some("a")),
			make(2, "system", None),
			make(3, "assistant", Some("a")),
			make(4, "user", None),
			make(5, "assistant", Some("a")),
			make(6, "user", Some("b")),
			make(7, "assistant", Some("b")),
		];
		let groups = history::saved_groups(&entries.iter().collect::<Vec<_>>());

		assert_eq!(
			groups,
			vec![
				(
					vec![0, 2, 4],
					"user: message 1\nassistant: message 3\nassistant: message 5".into()
				),
				(vec![5, 6], "user: message 6\nassistant: message 7".into())
			]
		);
	}
	#[test]
	fn loading_earlier_speech_preserves_the_conversation_identity() {
		let entries = vec![
			boundary("start", true),
			speech("user", "Hi"),
			speech("assistant", "Hello"),
			boundary("end", false),
		];
		let initial = &entries[2..];

		assert_eq!(identity(initial), identity(&entries));

		let later = vec![
			boundary("start-again", true),
			speech("user", "Again"),
			boundary("end-again", false),
		];

		assert_ne!(identity(&entries), identity(&later));
	}

	#[test]
	fn ended_empty_calls_are_hidden_including_failures() {
		let empty = history::groups(&[
			boundary("start", true),
			speech("user", "   "),
			boundary("end", false),
		]);

		assert!(empty[0].hidden());

		let pending = history::groups(&[boundary("start", true)]);

		assert!(!pending[0].hidden());
		assert!(!pending[0].failed);

		let mut failure = boundary("failure", false);

		if let AgentTimelineContent::VoiceBoundary { outcome, .. } = &mut failure.content {
			*outcome = Some("failed".into());
		}

		let failed = history::groups(&[boundary("start", true), failure]);

		assert!(failed[0].hidden(), "An empty failed call is not retained in history");
		assert!(failed[0].failed);

		let spoken = history::groups(&[speech("user", "Hello"), boundary("end", false)]);

		assert!(!spoken[0].hidden());
	}

	#[test]
	fn one_group_per_call_preserves_speakers_and_keeps_typed_messages_outside() {
		let entries = vec![
			boundary("start", true),
			speech("user", "Hi"),
			message("Typed message"),
			speech("assistant", "Hello"),
			boundary("end", false),
			boundary("second", true),
			speech("user", "Again"),
		];
		let groups = history::groups(&entries);

		assert_eq!(groups.len(), 2);
		assert_eq!(groups[0].indices, vec![0, 1, 3, 4]);
		assert_eq!(groups[0].text, "user: Hi\nassistant: Hello");
		assert!(groups[0].ended);
		assert!(!groups[1].ended);
	}
	#[test]
	fn tail_is_merged_once_and_new_text_is_preserved() {
		let tail = "<realtime_delegation><source>transcript_tail_flush</source><input>Internal instruction</input><transcript_delta>user: Hi\nassistant: Hello</transcript_delta></realtime_delegation>";
		let entries = vec![
			boundary("start", true),
			speech("user", "Hi"),
			speech("assistant", "Hello"),
			boundary("end", false),
			message(tail),
		];
		let groups = history::groups(&entries);

		assert_eq!(groups.len(), 1);
		assert_eq!(groups[0].indices, vec![0, 1, 2, 3, 4]);
		assert_eq!(groups[0].text, "user: Hi\nassistant: Hello");

		let mut text = "user: Hi".into();

		history::merge_tail(&mut text, "user: Hi\nassistant: Hello");

		assert_eq!(text, "user: Hi\nassistant: Hello");
	}

	#[test]
	fn handoffs_remain_in_one_complete_call_without_internal_instructions() {
		let handoff = "<realtime_delegation><input>Internal task instruction</input><transcript_delta>user: Hi\nassistant: Hello</transcript_delta></realtime_delegation>";
		let next = "<realtime_delegation><input>Another task instruction</input><transcript_delta>assistant: Hello\nuser: Check the tests</transcript_delta></realtime_delegation>";
		let entries = vec![
			boundary("start", true),
			speech("user", "Hi"),
			speech("assistant", "Hello"),
			message(handoff),
			message("Typed message outside the transcript"),
			message(next),
			speech("assistant", "Tests passed"),
			boundary("end", false),
		];
		let groups = history::groups(&entries);

		assert_eq!(groups.len(), 1);
		assert_eq!(groups[0].indices, vec![0, 1, 2, 3, 5, 6, 7]);
		assert_eq!(
			groups[0].text,
			"user: Hi\nassistant: Hello\nuser: Check the tests\nassistant: Tests passed"
		);
		assert_eq!(groups[0].anchor_index(&entries), 7);
	}
	#[test]
	fn partial_pages_and_reused_session_ids_remain_separate() {
		let groups = history::groups(&[
			speech("user", "Earlier page"),
			boundary("end", false),
			boundary("new", true),
			speech("user", "New call"),
		]);

		assert_eq!(groups.len(), 2);
		assert_eq!(groups[0].text, "user: Earlier page");
		assert_eq!(groups[1].text, "user: New call");
	}
	fn identity(entries: &[AgentTimelineEntry]) -> &str {
		let group = &history::groups(entries)[0];
		let super::Key::Voice(_, id) = super::key(&entries[group.anchor_index(entries)]).unwrap()
		else {
			panic!("native voice anchor")
		};
		id
	}
	#[test]
	fn preview_uses_first_user_speech_or_original_acknowledgement() {
		assert_eq!(
			history::preview("user: Check **the tests**\nassistant: Working"),
			"Check the tests"
		);
		assert_eq!(history::preview("assistant: Mm-hmm."), "Mm-hmm.");
		assert_eq!(
			history::preview("assistant: Hello\nuser: Explain the metrics\nassistant: Sure"),
			"Explain the metrics"
		);
		assert!(history::preview(" \nuser: \nassistant:   ").is_empty());
		assert_eq!(
			history::preview(&format!("assistant: {}", "字".repeat(161))),
			format!("{}…", "字".repeat(160))
		);
	}

	#[test]
	fn transcript_turns_preserve_multiline_speech_and_merge_adjacent_speakers() {
		assert_eq!(
			history::transcript_turns(
				"user: Hello\nsecond line\nassistant: Hi\nassistant: More\nuser: Stop"
			),
			vec![
				("user", "Hello\nsecond line".into()),
				("assistant", "Hi\n\nMore".into()),
				("user", "Stop".into()),
			]
		);
		assert_eq!(
			history::transcript_turns("Unlabelled text"),
			vec![("assistant", "Unlabelled text".into())]
		);
	}

	#[test]
	fn handoff_preserves_transcripts_and_leaves_ordinary_text_untouched() {
		let tail = "<realtime_delegation><source>transcript_tail_flush</source><input>Internal handoff instruction</input><transcript_delta>user: 你好\nassistant: Hello</transcript_delta></realtime_delegation>";

		assert_eq!(history::handoff(tail).as_deref(), Some("user: 你好\nassistant: Hello"));
		assert_eq!(
			history::handoff("<realtime_delegation><input>Say hello</input></realtime_delegation>")
				.as_deref(),
			Some("Say hello")
		);
		assert_eq!(
			history::handoff(
				"<realtime_delegation><input>a &lt; b &amp; c &gt; d &amp;lt;</input></realtime_delegation>"
			)
			.as_deref(),
			Some("a < b & c > d &lt;")
		);

		for plain in [
			"Discuss </transcript_delta>",
			"<realtime_delegation>broken",
			"<realtime_delegation><source>other</source><input>Keep me</input></realtime_delegation>",
		] {
			assert!(history::handoff(plain).is_none());
		}
	}
}
