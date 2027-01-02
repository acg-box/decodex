//! A native one-shot answer is a hint, never an edit or a turn in the conversation.
use std::time::Duration;

use nsh_core::{
	keymap::When,
	prelude::{
		self, AccessibilityRole, Accessible as _, Element as _, ElementRef, FluentBuilder as _,
		FontWeight, Interactive as _, KeyOptions, KeyframeTiming, Memo, MotionChannel, MotionSpec,
		ParentElement as _, Placement, PressEvent, Signal, Stored, Styled as _, View,
	},
};
use serde::Deserialize;

use crate::{
	Section,
	composer::{Client, LINE_HEIGHT, TEXT_BOTTOM, TEXT_INSET, TEXT_TOP, TRANSITION, voice},
	islands::progress::Tasks,
	overlay,
	settings::{self, ConversationSource},
	timeline,
	timeline::metrics::ReplyPress,
};
use decodex_protocol::{
	AgentActionDto, AgentClient, AgentCommandResponse, AgentHistoryEntryDto, AgentSamplePhase,
	AgentSampleStatus, IdempotencyKey, WireText,
};

const AUTOMATIC: &str = "DecodexAutomaticPromptSuggestions";
const PROMPT: &str = r#"Suggest my next message in the language I have been using. Use concise, specific words from my perspective. Return only JSON. Do not execute anything or call tools.
Normally return {"message":"one useful follow-up"}.
Only if the last assistant reply explicitly asks me to make one decision with two clear alternatives, return {"question":"exact short quote of that question","replies":["first answer","second answer"]}. Copy a unique, contiguous phrase of the visible question verbatim without Markdown. Each answer must be a short, distinct message I could edit. Do not invent a decision or suggest granting permissions."#;

/// Only the current final answer may display its suggested replies. The editor owns their lifetime.
#[derive(Clone, PartialEq)]
pub(crate) struct QuestionHint {
	target: Target,
	pub(crate) question: String,
	replies: [String; 2],
}
impl QuestionHint {
	pub(crate) fn matches(&self, thread: &str, turn: &str) -> bool {
		self.target.owner.thread == thread && self.target.turn == turn
	}

	pub(crate) fn buttons(&self, client: Client) -> View {
		let press = prelude::use_context::<ReplyPress>();

		prelude::view().flex_row().flex_wrap().gap(prelude::px(6.)).pt(prelude::px(9.)).children(
			self.replies.iter().enumerate().map(|(index, reply)| {
				let hint = self.clone();

				super::button(format!("Insert reply: {reply}"))
					.max_w_full()
					.min_h(prelude::px(28.))
					.px(prelude::px(11.))
					.py(prelude::px(5.))
					.rounded(prelude::px(14.))
					.border(prelude::px(0.5))
					.border_color(|| prelude::rgb(settings::muted()).alpha(0.45))
					.bg(|| prelude::rgba(settings::tint()))
					.focus_visible(crate::overlay::focus_choice)
					.tooltip(
						nsh_base::tooltip()
							.placement(Placement::Bottom)
							.child(overlay::hint("Insert into draft")),
					)
					.child(
						prelude::text(reply.clone())
							.min_w_0()
							.text_size(prelude::px(12.))
							.line_height(prelude::px(17.))
							.text_color(|| prelude::rgb(settings::ink())),
					)
					.on_press(move |event: &PressEvent| {
						if let Some(press) = press {
							press.0.set((event.clicks > 0).then_some(event.page_position));
						}

						hint.insert(client, index);
					})
			}),
		)
	}

	fn insert(&self, client: Client, index: usize) {
		if client.composer.question_hint.with_untracked(|hint| hint.as_ref() == Some(self))
			&& settings::selected_source(client).as_ref() == Some(&self.target.owner)
			&& eligible(client)
			&& let Some(reply) = self.replies.get(index)
		{
			client.draft.set(reply.clone());
			client.composer.focus();
		}
	}
}

#[derive(Clone, Copy)]
pub(super) struct Hint {
	editor: ElementRef,
	message: Memo<Option<String>>,
	refresh: Signal<u64>,
	pending: Signal<bool>,
}
impl Hint {
	pub fn new(client: Client, focused: Signal<bool>, editor: ElementRef) -> Self {
		let waiting = prelude::stored(None);
		let tasks = prelude::use_context::<Tasks>();
		let active =
			prelude::computed(move || target(client, waiting, tasks.is_some_and(|t| t.running())));
		let cached = prelude::signal(None::<(Target, Suggestion)>);
		let refresh = prelude::signal(0_u64);
		let pending = prelude::signal(false);
		let eligible = prelude::computed(move || eligible(client));
		let visible = prelude::computed(move || {
			if !eligible.get() {
				return None;
			}

			let owner = active.get()?;

			cached.with(|v| v.as_ref().filter(|(key, _)| key == &owner).cloned())
		});
		let message = prelude::computed(move || match visible.get() {
			Some((_, Suggestion::Message { message })) => Some(message),
			_ => None,
		});
		let question = client.composer.question_hint;

		prelude::effect(move || {
			question.set(match visible.get() {
				Some((target, Suggestion::Choice { question, replies })) =>
					Some(QuestionHint { target, question, replies }),
				_ => None,
			});
		});
		prelude::cleanup(move || {
			question.try_set(None);
		});

		let hint = Self { editor, message, refresh, pending };

		prelude::effect(move || {
			let next = active.get();

			refresh.get();
			pending.set(false);

			let Some(owner) = next else {
				cached.set(None);

				return;
			};
			// A restored draft hides a cached suggestion. Read it now so clearing
			// the draft can reveal it without another navigation or model call.
			let fresh = waiting.with(|last| can_generate(last, &owner, eligible.get_untracked()));
			let previous = message.get_untracked();

			pending.set(true);

			prelude::spawn(async move {
				if let Some(text) = sample(&owner, previous.as_deref(), fresh).await
					&& let Some(suggestion) = Suggestion::parse(&text)
					&& active.get_untracked().as_ref() == Some(&owner)
				{
					cached.set(Some((owner, suggestion)));
				}

				pending.set(false);
			});
		});

		prelude::effect(move || {
			if focused.get()
				&& hint.visible()
				&& !pending.get()
				&& !client.search.get()
				&& client.section.get() == Section::Chat
			{
				prelude::on_key_with(
					"tab",
					KeyOptions { when: When::Always, for_focus: true, ..Default::default() },
					move |_| hint.accept(),
				);
			}
		});

		hint
	}

	pub fn visible(self) -> bool {
		self.message.with(Option::is_some)
	}

	fn accept(self) {
		if !self.pending.get_untracked()
			&& let Some(text) = self.message.get_untracked()
		{
			self.editor.focus();
			self.editor.insert_text(text);
		}
	}

	fn actions(self) -> View {
		let button = move |label: &'static str, face: View| {
			prelude::view()
				.role(AccessibilityRole::Button)
				.label(label)
				.size(prelude::px(24.))
				.group()
				.items_center()
				.justify_center()
				.cursor_pointer()
				.focusable(move || !self.pending.get())
				.opacity(move || if self.pending.get() { 0.55_f32 } else { 1. })
				.child(
					face.w(prelude::px(24.))
						.h(prelude::px(16.))
						.items_center()
						.justify_center()
						.rounded(prelude::px(5.))
						.group_hover(|s| s.bg(prelude::rgba(0x8994a935)))
						.group_focus_visible(|s| s.bg(prelude::rgba(0x6991de55)))
						.group_active(|s| s.bg(prelude::rgba(0x8994a952)))
						.transition_colors()
						.duration(super::motion_ms),
				)
		};
		let key = prelude::view().child(
			prelude::text("Tab")
				.line_height(prelude::px(16.))
				.text_size(prelude::px(10.5))
				.font_weight(FontWeight::MEDIUM)
				.text_color(|| prelude::rgb(settings::muted())),
		);
		let refresh = prelude::view().child(prelude::dynamic(move || {
			let glyph = prelude::view().size(prelude::px(12.)).child(crate::icon(
				"reset-cards",
				12.,
				crate::settings::muted,
			));

			if self.pending.get() && !settings::reduced_motion() {
				glyph.animate_spin()
			} else {
				glyph
			}
		}));

		// CoreText places this single inline attachment on the current
		// line. The 24 pt hit areas extend symmetrically past the 16 pt fill.
		prelude::view()
			.align_text_top()
			.w(prelude::px(55.))
			.h(prelude::px(16.))
			.pl(prelude::px(6.))
			.child(
				prelude::view()
					.flex_row()
					.items_center()
					.flex_none()
					.h(prelude::px(16.))
					.w(prelude::px(49.))
					.rounded(prelude::px(5.))
					.bg(prelude::rgba(0x8994a931))
					.child(button("Use suggestion (Tab)", key).on_press(move || self.accept()))
					.child(
						prelude::view()
							.h(prelude::px(10.))
							.w(prelude::px(0.5))
							.bg(prelude::rgba(0x8994a96a)),
					)
					.child(button("Refresh suggestion", refresh).on_press(move || {
						if !self.pending.get_untracked() && self.message.get_untracked().is_some() {
							self.refresh.update(|n| *n += 1);
						}
					})),
			)
	}

	pub fn overlay(self, input: View) -> View {
		// One grid cell lets NSH size the editor and hint in the same layout
		// pass. A previous hint's line count must never size the next draft.
		let cell = |v: View| v.row_start(1_i16).col_start(1_i16).min_w_0();

		prelude::view().grid().grid_cols(1_u16).w_full().child(cell(input)).child(prelude::when(
			move || self.visible(),
			move || {
				cell(prelude::view())
					.px(prelude::px(TEXT_INSET))
					.pt(prelude::px(TEXT_TOP + 0.5))
					.pb(prelude::px(TEXT_BOTTOM - 0.5))
					.when(!settings::reduced_motion(), |v| {
						// The draft opens from the bottom. Fade in the hint as a
						// whole instead of flashing the final line and Tab first.
						let reveal = MotionSpec::new(KeyframeTiming::new(TRANSITION))
							.values(MotionChannel::Opacity, [0., 0., 0.8, 1.]);

						v.bind_motion(&prelude::motion().entering(reveal))
					})
					.child(
						// Keep the inline control with the final word in CoreText.
						// This joiner belongs to the hint, never the editable draft.
						prelude::text(move || {
							format!("{}\u{2060}", self.message.get().unwrap_or_default())
						})
						.font_family(settings::font_family)
						.text_size(prelude::px(12.5))
						.line_height(prelude::px(LINE_HEIGHT))
						.text_color(|| prelude::rgb(settings::muted()))
						.number_of_lines(6)
						.child(self.actions()),
					)
			},
		))
	}
}

#[derive(Clone, Copy, PartialEq)]
struct Enabled(bool);
impl Default for Enabled {
	fn default() -> Self {
		Self(!matches!(settings::preference(AUTOMATIC, None).as_deref(), Some("0" | "false")))
	}
}

#[derive(Clone, PartialEq)]
struct Target {
	owner: ConversationSource,
	turn: String,
}

#[derive(Clone, PartialEq, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Suggestion {
	Message { message: String },
	Choice { question: String, replies: [String; 2] },
}
impl Suggestion {
	fn parse(raw: &str) -> Option<Self> {
		fn visible(s: &str) -> &str {
			// Compare the rendered edges without stripping joiners inside words or emoji.
			s.trim_matches(|ch: char| {
				ch.is_whitespace()
					|| matches!(ch, '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
						| '\u{2060}'..='\u{2069}' | '\u{feff}')
			})
		}

		let raw = raw.trim();
		let json = raw.strip_prefix("```json").and_then(|s| s.strip_suffix("```")).unwrap_or(raw);
		let value: Self = serde_json::from_str(json).ok()?;
		let short = |s: &str, limit| {
			!visible(s).is_empty() && !s.contains(char::is_control) && s.chars().count() <= limit
		};

		match &value {
			Self::Message { message } if short(message, 600) => Some(value),
			Self::Choice { question, replies }
				if short(question, 180)
					&& replies.iter().all(|s| short(s, 80))
					&& visible(&replies[0]) != visible(&replies[1]) =>
				Some(value),
			_ => None,
		}
	}
}

pub(crate) fn preference_row() -> View {
	let enabled = prelude::global::<Enabled>();

	prelude::view().border_b(prelude::px(0.5)).border_color(prelude::rgba(0x88888830)).child(prelude::dynamic(move || {
		settings::toggle(
			"Next-message suggestions",
			"Suggest a follow-up or highlight a choice after a new reply. Uses quota. You decide what to send.",
			enabled.get().0,
			true,
			move |on| {
				settings::preference(AUTOMATIC, Some(if on { "true" } else { "false" }));

				enabled.set(Enabled(on));
			},
		)
	}))
}

// The progress list omits its own root. A Grok result returns to that root directly.
pub(super) fn awaiting_grok(client: Client) -> bool {
	let Some(snapshot) = client.snapshot.get() else { return false };

	!snapshot.assistant.pending_grok_threads.is_empty()
		&& settings::selected_source(client)
			.is_some_and(|owner| snapshot.assistant.awaiting_grok(Some(&owner.thread)))
}

fn eligible(client: Client) -> bool {
	client.draft.with(String::is_empty)
		&& !client.composer.composing.get()
		&& !client.composer.importing()
		&& !client.composer.has_attachments_or_references()
		&& !voice::active(client)
}

// An undelivered follow-up already occupies the next turn. Reopening the editor
// after a writer lock must not sample a suggestion for the preceding answer.
fn awaiting_input(history: Option<&decodex_protocol::AgentHistoryResult>) -> bool {
	let Some(decodex_protocol::AgentHistoryResult::Available { entries, .. }) = history else {
		return false;
	};

	awaiting_action(entries)
}

fn awaiting_action(entries: &[AgentHistoryEntryDto]) -> bool {
	entries
		.iter()
		.rev()
		.find(|entry| {
			matches!(
				entry.kind.as_str(),
				"assistant" | "user" | "unsent_input" | "capacity_retry_pending"
			)
		})
		.is_some_and(|entry| {
			matches!(entry.kind.as_str(), "unsent_input" | "capacity_retry_pending")
		})
}

fn target(client: Client, waiting: Stored<Option<Target>>, running: bool) -> Option<Target> {
	let selected =
		if prelude::global::<Enabled>().get().0 { settings::selected_source(client) } else { None };

	waiting.with(|last| {
		if last.as_ref().map(|v| &v.owner) != selected.as_ref() {
			*last = None;
		}
	});

	let owner = selected?;
	let snapshot = client.snapshot.get()?;
	let item = snapshot.work_items.iter().find(|w| w.id == owner.work.as_str())?;

	if item.parent_goal_id.is_some() || snapshot.archived_work_ids.contains(&item.id) {
		return None;
	}

	// The delivered user message stays pending until this turn completes. Observe
	// its native ID now, but wait for all outstanding actions before sampling.
	if let Some(turn) = &item.active_turn_id {
		waiting.with(|last| *last = Some(Target { owner, turn: turn.clone() }));

		return None;
	}

	// A dispatch acknowledgement is not the final answer. Do not spend a sample
	// suggesting the user ask again while a helper is already preparing it.
	if running || awaiting_grok(client) {
		waiting.with(|last| *last = None);

		return None;
	}
	if snapshot.pending_events.iter().any(|e| e.work_item_id == item.id)
		|| client.pending.get().is_some()
		|| client.input_preview().is_some()
		|| client.has_local_input()
		|| super::blocked(client)
		|| client.history.with(|h| awaiting_input(h.as_deref()))
	{
		return None;
	}

	// History can lag the snapshot. Never sample the previous answer in that gap.
	let turn = client.timeline.with(|pages| timeline::completed_answer(pages, &owner.thread))?;

	waiting.with(|last| {
		if last.as_ref().is_some_and(|p| p.turn != turn) {
			return None;
		}

		Some(Target { owner, turn })
	})
}

fn can_generate(waiting: &mut Option<Target>, target: &Target, editor_empty: bool) -> bool {
	// Clearing a draft later must not turn an earlier completion into a new request.
	waiting.take().as_ref() == Some(target) && editor_empty
}

fn prompt(previous: Option<&str>) -> Option<WireText> {
	let value = if let Some(previous) = previous {
		let text = previous.chars().take(600).collect::<String>();
		let quoted = serde_json::to_string(&text).ok()?;

		format!(
			"{PROMPT}\n\nThe user requested a different suggestion. Choose another useful follow-up instead of repeating this previous suggestion: {quoted}"
		)
	} else {
		PROMPT.to_owned()
	};

	WireText::new(value).ok()
}

fn answer(
	status: AgentSampleStatus,
	turn: &str,
	request: &str,
	prompt: &WireText,
) -> Option<String> {
	if status.phase != AgentSamplePhase::Ready
		|| status.request_id.as_ref()?.as_str() != request
		|| status.prompt.as_ref()? != prompt
	{
		return None;
	}

	let result = status.answer?;

	if result.source_turn_id.as_str() != turn {
		return None;
	}

	let text = result.text?.trim().to_owned();

	(!text.is_empty()).then_some(text)
}

fn owns(status: &AgentSampleStatus, target: &Target) -> bool {
	status.work_id == target.owner.work
		&& status.thread_id.as_ref().map(WireText::as_str) == Some(target.owner.thread.as_str())
}

async fn read_sample(target: &Target) -> Option<AgentSampleStatus> {
	let api = AgentClient::new(target.owner.profile.clone());
	let id = target.owner.work.clone();

	crate::background(async move { api.sample(id).await }).await.ok()?.ok()
}

async fn sample(target: &Target, previous: Option<&str>, fresh: bool) -> Option<String> {
	let prompt = prompt(previous)?;
	let request = crate::request_id();
	let key = IdempotencyKey::new(&request).ok()?;
	let work = &target.owner.work;

	if previous.is_none() {
		// Reopening an idle chat should reuse a current sample. The runtime
		// invalidates it after a change to history, settings or account.
		let current = read_sample(target).await?;

		if owns(&current, target)
			&& let Some(original) =
				current.prompt.as_ref().filter(|p| p.as_str().starts_with(PROMPT))
		{
			let id = current.request_id.as_ref()?.clone();
			let question = original.clone();

			if current.phase == AgentSamplePhase::Pending {
				return wait_for_answer(target, id.as_str(), &question).await;
			}

			if let Some(text) = answer(current, &target.turn, id.as_str(), &question) {
				return Some(text);
			}
		}
		// A history read must not resume a dormant native thread, start its external
		// connections or spend quota just to populate a suggestion.
		if !fresh {
			return None;
		}
	}

	let action = AgentActionDto::GenerateSample {
		work_id: work.clone(),
		thread_id: WireText::new(&target.owner.thread).ok()?,
		prompt: prompt.clone(),
	};
	let sender = AgentClient::new(target.owner.profile.clone());
	let response =
		crate::background(async move { sender.execute(action, key).await }).await.ok()?;

	match response {
		Ok(AgentCommandResponse::Accepted { work_id }) if &work_id == work =>
			wait_for_answer(target, &request, &prompt).await,
		_ => None,
	}
}

async fn wait_for_answer(target: &Target, request: &str, prompt: &WireText) -> Option<String> {
	loop {
		let status = read_sample(target).await?;

		if !owns(&status, target) || status.request_id.as_ref()?.as_str() != request {
			return None;
		}
		if status.phase != AgentSamplePhase::Pending {
			return answer(status, &target.turn, request, prompt);
		}

		prelude::timer(Duration::from_millis(500)).await;
	}
}

#[cfg(test)]
mod tests {
	use nsh_core::{
		Core, MountItem, TextEngine,
		element::{Root, Styled},
		prelude::{self, IntoElement},
	};
	use nsh_platform_macos::CoreTextEngine;

	use crate::{
		client::tests,
		composer::suggestions::{
			self, AgentSamplePhase, AgentSampleStatus, Client, Hint, QuestionHint, Suggestion,
			Target, WireText, settings,
		},
	};
	use decodex_core::{DecodexClientConfig, DecodexRoot};
	use decodex_protocol::{AgentSampleAnswer, ClientProfile, EntityId};

	#[test]
	fn suggestion_actions_share_the_last_text_line() {
		#[nsh_core::prelude::component]
		fn Sample() -> impl IntoElement {
			let hint = Hint {
				editor: prelude::element_ref(),
				message: prelude::computed(|| Some("收尾".into())),
				refresh: prelude::signal(0),
				pending: prelude::signal(false),
			};

			hint.overlay(prelude::view().h(prelude::px(66.)))
		}

		for width in [340., 84.] {
			let mut core = Core::new(
				CoreTextEngine::default(),
				prelude::size(prelude::px(width), prelude::px(90.)),
			);

			core.mount_root(&Root::of::<Sample>());

			let batch = core.commit().unwrap();
			let lines = batch
				.items
				.iter()
				.find_map(|item| match item {
					MountItem::Text { text, layout, .. } if text.text.starts_with("收尾") =>
						Some(CoreTextEngine::default().lines(layout)),
					_ => None,
				})
				.unwrap();
			let slot = batch
				.items
				.iter()
				.find_map(|item| match item {
					MountItem::Frame { frame, .. }
						if frame.size == prelude::size(prelude::px(55.), prelude::px(16.)) =>
						Some(frame),
					_ => None,
				})
				.unwrap();
			let last = lines.last().unwrap();

			assert_eq!(lines.len(), if width > 100. { 1 } else { 2 });
			assert!(slot.origin.x.0 > 8., "orphaned control at {width}: {slot:?} {last:?}");
			assert!((last.height.0 - super::super::LINE_HEIGHT).abs() < 0.51);
			assert!(
				(slot.origin.y.0 + 8. - (last.y.0 + last.height.0 / 2.)).abs() < 0.75,
				"{slot:?} {last:?}"
			);
			assert_eq!(
				batch
					.items
					.iter()
					.filter(
						|item| matches!(item, MountItem::Frame{frame,..} if frame.size==prelude::size(prelude::px(24.),prelude::px(24.)))
					)
					.count(),
				2
			);
			assert_eq!(
				batch
					.items
					.iter()
					.filter(|item| matches!(
						item, MountItem::Frame{frame,..} if frame.size==prelude::size(prelude::px(24.),prelude::px(16.))
					))
					.count(),
				2
			);
		}
	}

	#[test]
	fn a_suggestion_is_one_draft_or_two_distinct_choices_never_raw_model_output() {
		assert!(matches!(
			Suggestion::parse(r#"{"message":"Shorten the sign."}"#),
			Some(Suggestion::Message { message }) if message == "Shorten the sign."
		));
		assert!(matches!(
			Suggestion::parse(r#"{"question":"中文还是双语？","replies":["用中文","用双语"]}"#),
			Some(Suggestion::Choice { .. })
		));

		for bad in [
			"call tools now",
			r#"{"question":"Which?","replies":["Yes","Yes "]}"#,
			r#"{"question":"Which?","replies":["Yes","No","Sometimes"]}"#,
			r#"{"question":"Which?","replies":["Yes","No"],"send":true}"#,
			r#"{"message":" "}"#,
			r#"{"question":"Which?","replies":["One","Two\nmore"]}"#,
			r#"{"question":"Which?","replies":["\u200b","Two"]}"#,
			r#"{"question":"Which?","replies":["是","\u200b是\u200b"]}"#,
		] {
			assert!(Suggestion::parse(bad).is_none());
		}
	}

	#[test]
	fn a_claimed_message_still_identifies_the_turn_until_its_answer_arrives() {
		with_chat(|client| {
			let mut snapshot = tests::snapshot(&["museum"]);
			let item = &mut snapshot.work_items[0];

			item.active_turn_id = Some("live".into());
			item.dispatch_state = decodex_protocol::AgentDispatchStateDto::Running;

			snapshot.pending_events.push(decodex_protocol::AgentPendingEventDto {
				id: 1,
				source_event_id: "ask".into(),
				work_item_id: "museum".into(),
				event_kind: "user_message".into(),
				is_blocking: None,
				created_at_micros: 1,
				delivery_claimed: true,
			});
			client.snapshot.set(Some(snapshot.into()));

			let waiting = prelude::stored(None);
			let active = prelude::computed(move || suggestions::target(client, waiting, false));

			assert!(active.get().is_none());

			let answer =
				Target { owner: settings::selected_source(client).unwrap(), turn: "live".into() };

			waiting.with(|pending| {
				assert!(suggestions::can_generate(pending, &answer, true));
				assert!(!suggestions::can_generate(pending, &answer, true));

				*pending = Some(answer);
			});

			client.selected.set(None);

			assert!(active.get().is_none());
			assert!(waiting.with(|pending| pending.is_none()));
		});
	}

	#[test]
	fn a_running_helper_defers_suggestions_until_the_delivery_turn() {
		with_chat(|client| {
			let owner = settings::selected_source(client).unwrap();
			let waiting = prelude::stored(Some(Target { owner, turn: "dispatch".into() }));

			assert!(suggestions::target(client, waiting, true).is_none());
			assert!(waiting.with(|last| last.is_none()));
		});
	}

	#[test]
	fn an_approved_grok_request_defers_suggestions_only_in_its_own_chat() {
		with_chat(|client| {
			let owner = settings::selected_source(client).unwrap();
			let mut snapshot = tests::snapshot(&["museum", "other"]);

			snapshot.assistant.pending_grok_threads.insert(owner.thread.clone());
			client.snapshot.set(Some(snapshot.into()));

			let waiting = prelude::stored(Some(Target { owner, turn: "request".into() }));

			assert!(suggestions::awaiting_grok(client));
			assert!(suggestions::target(client, waiting, false).is_none());
			assert!(waiting.with(|last| last.is_none()));

			client.selected.set(Some("other".into()));

			assert!(!suggestions::awaiting_grok(client));

			client.selected.set(Some("museum".into()));
			client.snapshot.set(Some(tests::snapshot(&["museum", "other"]).into()));

			assert!(!suggestions::awaiting_grok(client));
		});
	}

	fn with_chat(check: impl FnOnce(Client)) {
		tests::run(|client| {
			let home = tempfile::TempDir::new_in("/private/tmp").unwrap();
			let root = DecodexRoot::from_home(home.path()).unwrap();

			DecodexClientConfig::load_or_initialize_local(&root.paths()).unwrap();

			client.profile.set(Some(ClientProfile::load(root.as_path(), None).unwrap()));
			client.connected.set(true);
			client.snapshot.set(Some(tests::snapshot(&["museum", "other"]).into()));
			client.selected.set(Some("museum".into()));

			check(client);
		});
	}

	#[test]
	fn revisiting_history_is_cache_only_and_quick_replies_never_replace_text_or_send() {
		with_chat(|client| {
			let owner = settings::selected_source(client).unwrap();
			let target = Target { owner: owner.clone(), turn: "last".into() };
			let mut waiting = Some(target.clone());

			assert!(suggestions::can_generate(&mut waiting, &target, true));
			assert!(!suggestions::can_generate(&mut waiting, &target, true));

			let earlier = Target { owner, turn: "previous".into() };

			assert!(!suggestions::can_generate(&mut Some(earlier), &target, true));

			let hint = QuestionHint {
				target,
				question: "Which sign?".into(),
				replies: ["Local".into(), "Bilingual".into()],
			};

			client.composer.question_hint.set(Some(hint.clone()));
			client.selected.set(Some("other".into()));
			hint.insert(client, 0);

			assert!(client.draft.get().is_empty());

			client.selected.set(Some("museum".into()));
			client.composer.composing.set(true);
			hint.insert(client, 0);

			assert!(client.draft.get().is_empty());

			client.composer.composing.set(false);
			hint.insert(client, 1);
			hint.insert(client, 0);

			assert_eq!(client.draft.get(), "Bilingual");
			assert!(client.pending.get().is_none());

			client.composer.question_hint.set(None);
			client.draft.set(String::new());
			hint.insert(client, 0);

			assert!(client.draft.get().is_empty());
		});
	}

	#[test]
	fn restoring_and_clearing_a_draft_never_requests_another_sample() {
		with_chat(|client| {
			let owner = settings::selected_source(client).unwrap();
			let current = Target { owner, turn: "last".into() };
			let mut waiting = Some(current.clone());

			client.draft.set("Bilingual, Chinese first".into());

			assert!(!suggestions::can_generate(
				&mut waiting,
				&current,
				suggestions::eligible(client)
			));
			assert!(waiting.is_none());

			client.draft.set(String::new());

			assert!(suggestions::eligible(client));
			assert!(!suggestions::can_generate(
				&mut waiting,
				&current,
				suggestions::eligible(client)
			));
		});
	}

	#[test]
	fn a_system_notice_after_unsent_input_does_not_request_a_suggestion() {
		let message = |kind: &str| decodex_protocol::AgentHistoryEntryDto {
			answers: vec![],
			id: 1,
			native_source: None,
			turn_id: None,
			weather: vec![],
			receipt: None,
			activity: None,
			usage: None,
			duration_ms: None,
			kind: kind.into(),
			text: "read".into(),
			created_at_micros: 1,
		};
		let mut entries = vec![message("assistant"), message("unsent_input"), message("system")];

		assert!(super::awaiting_action(&entries));

		entries.push(message("assistant"));

		assert!(!super::awaiting_action(&entries));

		entries.push(message("capacity_retry_pending"));

		assert!(super::awaiting_action(&entries));
	}

	#[test]
	fn refresh_bounds_and_quotes_the_previous_suggestion() {
		let prompt =
			suggestions::prompt(Some(&format!("a \"line\"\n{}", "字".repeat(601)))).unwrap();
		let quoted = prompt.as_str().split_once("previous suggestion: ").unwrap().1;
		let original = serde_json::from_str::<String>(quoted).unwrap();

		assert!(original.starts_with("a \"line\"\n"));
		assert_eq!(original.chars().count(), 600);
	}

	#[test]
	fn a_late_or_unrelated_answer_never_enters_the_editor() {
		let current = suggestions::prompt(None).unwrap();
		let status = AgentSampleStatus {
			work_id: EntityId::new("work").unwrap(),
			thread_id: Some(WireText::new("thread").unwrap()),
			request_id: Some(WireText::new("latest").unwrap()),
			prompt: Some(current.clone()),
			phase: AgentSamplePhase::Ready,
			answer: Some(AgentSampleAnswer {
				source_turn_id: WireText::new("t").unwrap(),
				response_id: WireText::new("r").unwrap(),
				text: Some(" Use this. ".into()),
				input_tokens: None,
				cached_input_tokens: None,
				output_tokens: None,
			}),
		};

		assert_eq!(
			suggestions::answer(status.clone(), "t", "latest", &current).as_deref(),
			Some("Use this.")
		);
		assert!(suggestions::answer(status.clone(), "other", "latest", &current).is_none());
		assert!(suggestions::answer(status.clone(), "t", "old", &current).is_none());
		assert!(
			suggestions::answer(
				status,
				"t",
				"latest",
				&suggestions::prompt(Some("Different")).unwrap()
			)
			.is_none()
		);
	}
}
