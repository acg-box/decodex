//! Render native history without converting provider IDs into local inbox IDs.
use std::collections::BTreeMap;

use gpui::{
	AnyElement, Div, FontWeight, KeyDownEvent, Role, Stateful, StatefulInteractiveElement as _,
};

use crate::{
	shell::{
		agent_surface,
		agent_surface::{
			detail, native_timeline,
			native_timeline::{
				AgentHistoryResult, AgentSurface, AgentTimelineContent, AgentTimelineEntry,
				AgentWorkItemDto, Context, FluentBuilder, InteractiveElement, IntoElement,
				ParentElement, SharedString, Styled, TurnFooter, TurnNotice, TurnNoticeKind,
				groups, markdown,
				scroll::{HistoryRows, ROW_GAP},
				waits,
			},
			response_metrics::ResponseMetrics,
			text_reveal::StreamingText,
			voice::{history, history::VoiceBlock},
		},
		workspace_symbols,
		workspace_symbols::Symbol,
	},
	ui_feedback::{self, Tone},
	ui_layout,
	ui_theme::{
		self, CAPTION_LINE_HEIGHT, CAPTION_SIZE, COMPACT_BODY_LINE_HEIGHT, COMPACT_BODY_SIZE,
		ERROR, HOVER_FILL, LINE_STRONG, MESSAGE_GAP, METADATA_GAP, PROCESS_ICON_SIZE,
		PROCESS_ROW_HEIGHT, PROCESS_STEP_GAP, TEXT_MUTED, USER_MESSAGE_ACTION_SIZE,
		foreground::{BODY, METRIC_SIZE, PRIMARY, READING_LINE_HEIGHT, READING_SIZE, SECONDARY},
		typography,
	},
	ui_time,
};
use decodex_protocol::{
	AgentActivityDto, AgentCollaborationDto, AgentLiveMessageDto, AgentLiveMessageKind,
	AgentTimelineAttachment, NativeAgentDto,
};

impl AgentSurface {
	pub(super) fn deferred_turn_footer(
		&self,
		work: &AgentWorkItemDto,
		turn: &str,
		notice: TurnNotice<'_>,
		metrics: Option<&AgentTimelineEntry>,
	) -> Div {
		let identity = serde_json::json!([work.id, work.codex_thread_id, turn]).to_string();

		gpui::div()
			.debug_selector(|| "native-deferred-turn-footer".into())
			.min_w_0()
			.flex()
			.flex_col()
			.gap(gpui::px(METADATA_GAP))
			.child(terminal_notice(notice, true, &identity))
			.children(metrics.map(|entry| {
				let identity =
					serde_json::json!([work.id, work.codex_thread_id, native_timeline::key(entry)]);

				self.native_turn_metrics(&entry.content, &identity.to_string())
			}))
	}

	pub(in super::super) fn native_live_rows<'a>(
		&'a self,
		work: &AgentWorkItemDto,
		mut preceding_process: Option<&'a str>,
	) -> Vec<AnyElement> {
		let saved_live = self
			.history
			.as_ref()
			.filter(|(owner, _)| owner == &work.id)
			.and_then(|(_, history)| match history {
				AgentHistoryResult::Available { live, .. } => Some(live.as_slice()),
				_ => None,
			})
			.unwrap_or_default();
		let live = self.streamed_output(work).unwrap_or(saved_live);
		let mut rows = Vec::new();

		for message in live {
			if (message.text.trim().is_empty() && !message.truncated)
				|| self.timeline.native.entries.iter().any(|entry| match &entry.content {
					AgentTimelineContent::Item { turn_id, item_id, .. } =>
						turn_id == &message.turn_id && item_id == &message.item_id,
					AgentTimelineContent::TurnBoundary { turn_id, completed: true, .. } =>
						turn_id == &message.turn_id,
					_ => false,
				}) {
				continue;
			}

			let key = output_key(work, &message.turn_id, &message.item_id);
			let follows_process = preceding_process == Some(message.turn_id.as_str());

			preceding_process = Some(message.turn_id.as_str());

			self.timeline.native.arrivals.present_live(&message.turn_id, &message.item_id);
			self.timeline.native.completions.present_live(&message.turn_id, &message.item_id);

			let streamed = if message.kind == AgentLiveMessageKind::AgentMessage {
				StreamingText::output(markdown::response_text(&message.text), key.clone(), false)
			} else {
				StreamingText::process(markdown::response_text(&message.text), key.clone(), false)
			}
			.settled(self.timeline.native.completions.output(&message.turn_id, &message.item_id))
			.into_any_element();
			let body = if message.kind == AgentLiveMessageKind::AgentMessage {
				let entry = self.native_message_entry(
					work,
					&message.turn_id,
					&message.text,
					"agentMessage",
				);

				agent_surface::history_entry_presented(
					&entry,
					&key,
					None,
					Some(streamed),
					false,
					Some(
						self.timeline.native.completions.footer(&message.turn_id, &message.item_id),
					),
					None,
				)
			} else {
				gpui::div()
					.when(message.kind == AgentLiveMessageKind::Plan, |row| {
						row.child(agent_surface::muted("Proposed plan"))
					})
					.child(streamed)
			};

			rows.push(
				gpui::div()
					.id(SharedString::from(key))
					.w_full()
					// Keep adjacent process steps compact through native acknowledgement.
					.when(follows_process, |row| row.mt(gpui::px(PROCESS_STEP_GAP - MESSAGE_GAP)))
					.child(
						body.debug_selector({
							let selector = match message.kind {
								AgentLiveMessageKind::ReasoningSummary =>
									"native-live-reasoning-summary",
								AgentLiveMessageKind::Plan => "native-live-plan",
								AgentLiveMessageKind::AgentMessage => "native-live-output",
							};

							move || selector.into()
						})
						.children(message.truncated.then(|| {
							agent_surface::muted("Preview shortened. Waiting for saved result.")
						})),
					)
					.into_any_element(),
			);
		}

		rows
	}

	pub(super) fn native_row_gap(
		&self,
		work: &AgentWorkItemDto,
		previous: &AgentTimelineEntry,
		current: &AgentTimelineEntry,
	) -> f32 {
		if let Some(turn) = groups::process_turn(previous)
			&& let AgentTimelineContent::Item { turn_id, item_id, kind, .. } = &current.content
			&& turn == turn_id
			&& self.native_item_draft(work, kind, turn_id, item_id).is_some()
		{
			// Preserve the streamed position until the completed response folds the process.
			return PROCESS_STEP_GAP;
		}

		groups::row_gap(previous, current)
	}

	pub(super) fn native_summary_exchanges(
		&self,
		work: &AgentWorkItemDto,
		voice_rows: &mut BTreeMap<usize, Vec<AnyElement>>,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let mut body = gpui::div().w_full().min_w_0().flex().flex_col().gap(gpui::px(MESSAGE_GAP));
		let mut current_turn = None;
		let mut exchange: Option<(String, Stateful<Div>)> = None;

		for (index, item) in self.timeline.native.summary.iter().enumerate() {
			if let Some(rows) = voice_rows.remove(&index) {
				if let Some((key, previous)) = exchange.take() {
					body = body.child(self.summary_exchange(key, previous, cx));
				}

				body = body.children(rows);
				current_turn = None;
			}

			let Some(row) = self.native_summary_row(work, item, cx) else { continue };
			let AgentTimelineContent::Item { turn_id, item_id, .. } = item else { continue };

			if current_turn != Some(turn_id) {
				if let Some((key, previous)) = exchange.take() {
					body = body.child(self.summary_exchange(key, previous, cx));
				}

				let identity = serde_json::json!([
					"summary-exchange",
					work.id,
					work.codex_thread_id,
					turn_id,
					item_id
				])
				.to_string();
				let selector = format!("native-summary-exchange-{turn_id}-{item_id}");

				exchange = Some((
					identity.clone(),
					gpui::div()
						.id(SharedString::from(identity))
						.debug_selector(move || selector.clone())
						.role(Role::Group)
						.aria_label("Conversation turn")
						.w_full()
						.min_w_0()
						.flex()
						.flex_col()
						.gap(gpui::px(MESSAGE_GAP)),
				));
				current_turn = Some(turn_id);
			}

			exchange = exchange.map(|(key, group)| (key, group.child(row)));
		}

		body.children(exchange.map(|(key, group)| self.summary_exchange(key, group, cx)))
			.into_any_element()
	}

	fn summary_exchange(
		&self,
		key: String,
		group: Stateful<Div>,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let focus = self
			.timeline
			.native
			.summary_focus
			.borrow_mut()
			.entry(key)
			.or_insert_with(|| cx.focus_handle())
			.clone();

		ui_layout::visible(group.track_focus(&focus), move |window, cx| {
			focus.contains_focused(window, cx)
		})
		.into_any_element()
	}

	pub(super) fn native_summary_row(
		&self,
		work: &AgentWorkItemDto,
		item: &AgentTimelineContent,
		cx: &mut Context<Self>,
	) -> Option<AnyElement> {
		let AgentTimelineContent::Item {
			turn_id, item_id, kind, text, truncated, attachments, ..
		} = item
		else {
			return None;
		};
		let label = match kind.as_str() {
			"userMessage" => "You",
			"agentInput" => "Task input",
			"agentMessage" => "Assistant",
			_ => return None,
		};

		if text.trim().is_empty() && !truncated && attachments.is_empty() {
			return None;
		}

		let identity =
			serde_json::json!(["summary", work.id, work.codex_thread_id, turn_id, item_id])
				.to_string();

		if kind == "userMessage"
			&& attachments.is_empty()
			&& self.covered_voice_handoff(&work.id, text)
		{
			return None;
		}
		if kind == "userMessage"
			&& attachments.is_empty()
			&& let Some(text) = history::handoff(text)
		{
			return Some(
				VoiceBlock {
					action: None,
					presentation: None,
					viewport: Some(self.voice_history_viewport(cx)),
					key: identity,
					title: "Voice conversation".into(),
					text,
				}
				.into_any_element(),
			);
		}

		let ask = self.side_chat_selection_action(cx);
		let rendered = if kind != "agentMessage" {
			markdown::render_user_message(text, &identity, ask)
		} else {
			markdown::render_with_selection_action(text, &identity, ask)
		};
		let mut body =
			gpui::div().min_w_0().flex().flex_col().gap(gpui::px(METADATA_GAP)).child(rendered);

		for attachment in attachments {
			body = body.child(self.native_attachment(work, turn_id, item_id, attachment, cx));
		}

		if *truncated {
			body = body.child(agent_surface::muted("History preview shortened."));
		}
		if kind == "agentMessage" && !text.is_empty() {
			let ask = self.side_chat_response_action(text, &identity, cx);

			body = body.child(
				ui_theme::inline_action_group()
					.child(markdown::copy_button(
						&format!("copy-{identity}"),
						"Copy response",
						text.clone(),
					))
					.children(ask),
			);
		}
		if kind == "agentMessage"
			&& let Some(action) = self.voice_read_action(&work.id, &identity, text, *truncated, cx)
		{
			body = body.child(action);
		}

		let message = self.native_message_entry(work, turn_id, text, kind);
		let selector = format!("native-summary-content-{turn_id}-{item_id}");
		let body = agent_surface::history_entry_presented(
			&message,
			&identity,
			None,
			Some(body.into_any_element()),
			false,
			None,
			None,
		)
		.debug_selector(move || selector.clone());

		Some(
			gpui::div()
				.id(SharedString::from(format!("summary-{identity}")))
				.debug_selector(|| "native-summary-message".into())
				.role(Role::Group)
				.aria_label(label)
				.w_full()
				.min_w_0()
				.flex()
				.child(body)
				.into_any_element(),
		)
	}

	pub(super) fn native_timeline_row_with_content(
		&self,
		work: &AgentWorkItemDto,
		entry: &AgentTimelineEntry,
		content: AnyElement,
		gap_before: f32,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let identity =
			serde_json::json!([work.id, work.codex_thread_id, native_timeline::key(entry)])
				.to_string();
		let selector = format!("native-history-{identity}");
		let gap_before = if gap_before < ROW_GAP {
			self.timeline.native.arrivals.leading_gap(entry, gap_before)
		} else {
			gap_before
		};
		let content = self.timeline.native.arrivals.wrap(entry, content);
		let content = self.anchored_native_history_entry(work, entry, content);
		let content = self.native_scroll_row(work, entry, content, cx);

		gpui::div()
			.debug_selector(move || selector)
			.id(SharedString::from(match &entry.content {
				AgentTimelineContent::Item { kind, turn_id, item_id, .. }
					if kind == "agentMessage" =>
					output_key(work, turn_id, item_id),
				_ => identity.clone(),
			}))
			.w_full()
			.min_w_0()
			.mt(gpui::px(gap_before - ROW_GAP))
			.child(content)
			.into_any_element()
	}

	pub(super) fn native_offscreen_height(
		&self,
		work: &AgentWorkItemDto,
		entry: &AgentTimelineEntry,
		process_group: Option<&AgentTimelineEntry>,
	) -> Option<f32> {
		let can_window = match &entry.content {
			AgentTimelineContent::Item {
				turn_id, item_id, attachments, text, activity, ..
			} if attachments.is_empty()
				&& (activity.is_none() || self.activity_detail.value.is_none())
				&& !text.contains("![")
				&& work.active_turn_id.as_deref() != Some(turn_id)
				&& !self.timeline.native.weather.contains_key(turn_id)
				&& self.native_live_message(work, turn_id, item_id).is_none() =>
				true,
			AgentTimelineContent::TurnBoundary { completed: true, turn_id, .. }
				if work.active_turn_id.as_deref() != Some(turn_id) =>
				true,
			_ => false,
		};

		can_window
			.then(|| {
				self.timeline.scroll.get(&work.id).and_then(|scroll| {
					let viewport = &self.timeline.native.viewport;
					let offset = scroll.offset().y.into();
					let height = scroll.bounds().size.height.into();

					if let Some(group) = process_group {
						viewport.offscreen_process_height(group, entry, offset, height)
					} else {
						viewport.offscreen_height(entry, offset, height, HistoryRows::Transcript)
					}
				})
			})
			.flatten()
	}

	fn native_live_message(
		&self,
		work: &AgentWorkItemDto,
		turn: &str,
		item: &str,
	) -> Option<&AgentLiveMessageDto> {
		let message = self
			.native_live_messages(work)?
			.iter()
			.find(|message| message.turn_id == turn && message.item_id == item)?;

		// Historical rows have no live draft. Do not scan the entire timeline
		// for every such row on every scroll frame.
		if self.timeline.native.entries.iter().any(|entry| {
			matches!(&entry.content,
			AgentTimelineContent::TurnBoundary { turn_id, completed: true, .. } if turn_id == turn)
		}) {
			return None;
		}

		Some(message)
	}

	pub(super) fn native_live_messages(
		&self,
		work: &AgentWorkItemDto,
	) -> Option<&[AgentLiveMessageDto]> {
		let (_, AgentHistoryResult::Available { live, .. }) =
			self.history.as_ref().filter(|(id, _)| id == &work.id)?
		else {
			return None;
		};

		Some(self.streamed_output(work).unwrap_or(live.as_slice()))
	}

	fn native_message_entry(
		&self,
		work: &AgentWorkItemDto,
		turn_id: &str,
		text: &str,
		kind: &str,
	) -> decodex_protocol::AgentHistoryEntryDto {
		let saved =
			self.history.as_ref().filter(|(id, _)| id == &work.id).and_then(|(_, history)| {
				match history {
					AgentHistoryResult::Available { entries, .. } => entries.iter().find(|entry| {
						matches!(
							(kind, entry.kind.as_str()),
							("userMessage", "user" | "instruction") | ("agentMessage", "assistant")
						) && entry.turn_id.as_deref() == Some(turn_id)
							&& entry.text == text
					}),
					_ => None,
				}
			});
		let mut message =
			saved.cloned().unwrap_or_else(|| decodex_protocol::AgentHistoryEntryDto {
				native_source: None,
				id: 0,
				kind: match kind {
					"userMessage" => "user",
					"agentInput" => "instruction",
					_ => "assistant",
				}
				.into(),
				text: text.into(),
				created_at_micros: 0,
				duration_ms: None,
				usage: None,
				activity: None,
				receipt: None,
				turn_id: Some(turn_id.into()),
				weather: Vec::new(),
			});

		message.text = text.into();

		if kind == "agentMessage"
			&& let Some(forecasts) = self.timeline.native.weather.get(turn_id)
		{
			message.weather = forecasts
				.iter()
				.filter(|f| {
					["weather", "forecast"].iter().any(|kind| {
						text.contains(&format!("\u{e200}{kind}\u{e202}{}\u{e201}", f.reference))
					})
				})
				.cloned()
				.collect();
		}

		message
	}

	pub(super) fn native_timeline_content(
		&self,
		work: &AgentWorkItemDto,
		entry: &AgentTimelineEntry,
		archived: bool,
		footer: Option<TurnFooter<'_>>,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let identity =
			&serde_json::json!([work.id, work.codex_thread_id, native_timeline::key(entry)])
				.to_string();
		let origin = self
			.timeline
			.native
			.source_threads
			.get(&entry.position)
			.filter(|thread| Some(*thread) != work.codex_thread_id.as_ref())
			.map(|thread| {
				let mut origin = work.clone();

				origin.codex_thread_id = Some(thread.clone());

				origin
			});
		let archived = archived || origin.is_some();
		let work = origin.as_ref().unwrap_or(work);
		let row = gpui::div().w_full().min_w_0().flex().flex_col().gap_1();
		let body = match &entry.content {
			content @ AgentTimelineContent::Item { .. } =>
				self.native_item_content(work, content, identity, archived, cx),
			AgentTimelineContent::Speech { role, text, truncated, .. } => row
				.child(speaker(if role == "user" { "You" } else { "Assistant" }))
				.child(markdown::render(text, identity))
				.when(*truncated, |r| r.child(agent_surface::muted("Voice transcript shortened.")))
				.into_any_element(),
			AgentTimelineContent::VoiceBoundary { kind, outcome, .. } => row
				.child(agent_surface::muted(if kind == "realtimeSessionStarted" {
					"Voice conversation started"
				} else if outcome.as_deref() == Some("failed") {
					"Voice conversation failed"
				} else {
					"Voice conversation ended"
				}))
				.into_any_element(),
			AgentTimelineContent::TurnBoundary { .. } => row
				.children(
					footer
						.and_then(|f| f.notice)
						.map(|notice| terminal_notice(notice, false, identity)),
				)
				.when(footer.is_some_and(|f| f.metrics), |row| {
					row.child(self.native_turn_metrics(&entry.content, identity))
				})
				.into_any_element(),
			content @ AgentTimelineContent::Promotion { .. } =>
				self.native_promotion(work, content, identity, cx),
		};

		self.find_result_row(
			entry,
			self.located_item_row(work.codex_thread_id.as_deref(), &entry.content, body),
		)
	}

	fn native_turn_metrics(&self, boundary: &AgentTimelineContent, identity: &str) -> AnyElement {
		let AgentTimelineContent::TurnBoundary { duration_ms, status, usage, timing, .. } =
			boundary
		else {
			return gpui::div().into_any_element();
		};

		gpui::div()
			.debug_selector(|| "native-turn-metrics".into())
			.child(ResponseMetrics {
				spend: usage.as_ref().and_then(|u| u.details.as_ref()?.spend.clone()),
				key: identity.into(),
				duration_ms: *duration_ms,
				status: status.clone(),
				usage: usage.clone(),
				timing: timing.clone(),
			})
			.into_any_element()
	}

	fn native_reply_metrics(&self, turn: &str, item: &str, identity: &str) -> Option<AnyElement> {
		let last_reply =
			self.timeline.native.entries.iter().rev().find_map(|entry| match &entry.content {
				AgentTimelineContent::Item { turn_id, item_id, kind, .. }
					if turn_id == turn && kind == "agentMessage" =>
					Some(item_id.as_str()),
				_ => None,
			});

		if last_reply != Some(item) {
			return None;
		}

		let boundary = self.timeline.native.entries.iter().find(|entry|
			matches!(&entry.content, AgentTimelineContent::TurnBoundary { turn_id, completed: true, .. } if turn_id == turn))?;

		Some(self.native_turn_metrics(&boundary.content, identity))
	}

	pub(in super::super) fn native_item_content(
		&self,
		work: &AgentWorkItemDto,
		content: &AgentTimelineContent,
		identity: &str,
		archived: bool,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let AgentTimelineContent::Item {
			text,
			kind,
			truncated,
			activity,
			turn_id,
			item_id,
			phase,
			attachments,
			..
		} = content
		else {
			unreachable!("item renderer")
		};
		let draft = self.native_item_draft(work, kind, turn_id, item_id);
		let (text, truncated) = self.find_retained_text(turn_id, item_id).unwrap_or_else(|| {
			draft.map_or((text.as_str(), *truncated), |message| {
				(message.text.as_str(), message.truncated)
			})
		});

		if kind == "agentMessage"
			&& !truncated
			&& attachments.is_empty()
			&& let Some(panel) = self
				.async_question_item_text(work, item_id)
				.or_else(|| text.is_empty().then(|| gpui::div().into_any_element()))
		{
			self.timeline.native.completions.output(turn_id, item_id).set(true);

			return panel;
		}
		if kind == "userMessage"
			&& attachments.is_empty()
			&& let Some(panel) = self.native_voice_handoff(work, text, identity, cx)
		{
			return panel;
		}
		if archived
			&& (kind == "reasoning"
				|| (kind == "agentMessage" && phase.as_deref() == Some("commentary")))
			&& attachments.is_empty()
		{
			return self.native_archived_message(
				work,
				kind,
				text,
				identity,
				(truncated, draft.is_some()),
				cx,
			);
		}
		if matches!(kind.as_str(), "userMessage" | "agentInput" | "agentMessage") {
			let message = self.native_message_entry(work, turn_id, text, kind);
			let mut body = gpui::div().debug_selector(|| "native-promotion-content".into());

			for attachment in attachments {
				body = body.child(self.native_attachment(work, turn_id, item_id, attachment, cx));
			}

			let metrics =
				(!archived && kind == "agentMessage" && phase.as_deref() != Some("commentary"))
					.then(|| self.native_reply_metrics(turn_id, item_id, identity))
					.flatten();
			let complete = metrics.is_some();
			let streamed = (kind == "agentMessage").then(|| {
				StreamingText::output(
					markdown::response_text(text),
					output_key(work, turn_id, item_id),
					draft.is_none(),
				)
				.settled(self.timeline.native.completions.output(turn_id, item_id))
				.on_ask(self.side_chat_selection_action(cx))
				.into_any_element()
			});

			body = body.child(agent_surface::history_entry_presented(
				&message,
				identity,
				metrics,
				streamed,
				complete,
				(kind == "agentMessage")
					.then(|| self.timeline.native.completions.footer(turn_id, item_id)),
				if kind == "userMessage" {
					self.native_prompt_action(work, content, identity, cx)
				} else if complete {
					self.side_chat_response_action(text, identity, cx)
				} else {
					None
				},
			));

			if kind == "agentMessage"
				&& let Some(action) = self.voice_read_action(
					&work.id,
					identity,
					text,
					truncated || draft.is_some(),
					cx,
				) {
				body = body.child(action);
			}
			if truncated {
				body = body.child(agent_surface::muted("History preview shortened."));
			}

			return body.into_any_element();
		}
		if activity.is_some() && attachments.is_empty() {
			return self.native_activity_content(work, content, identity, true, cx);
		}

		self.native_item_text(work, content, identity, text, truncated, cx)
	}

	fn native_voice_handoff(
		&self,
		work: &AgentWorkItemDto,
		text: &str,
		identity: &str,
		cx: &mut Context<Self>,
	) -> Option<AnyElement> {
		if self.covered_voice_handoff(&work.id, text) {
			return Some(gpui::div().into_any_element());
		}

		let text = history::handoff(text)?;

		Some(
			VoiceBlock {
				action: None,
				presentation: None,
				viewport: Some(self.voice_history_viewport(cx)),
				key: identity.into(),
				title: "Voice conversation".into(),
				text,
			}
			.into_any_element(),
		)
	}

	pub(super) fn native_item_draft(
		&self,
		work: &AgentWorkItemDto,
		kind: &str,
		turn_id: &str,
		item_id: &str,
	) -> Option<&AgentLiveMessageDto> {
		if matches!(kind, "agentMessage" | "plan" | "reasoning") {
			self.native_live_message(work, turn_id, item_id)
		} else {
			None
		}
	}

	fn native_archived_message(
		&self,
		work: &AgentWorkItemDto,
		kind: &str,
		text: &str,
		identity: &str,
		completion: (bool, bool),
		cx: &mut Context<Self>,
	) -> AnyElement {
		let body = process_text(kind, text, identity, completion.0);

		if kind == "agentMessage"
			&& let Some(action) =
				self.voice_read_action(&work.id, identity, text, completion.0 || completion.1, cx)
		{
			gpui::div().child(body).child(action).into_any_element()
		} else {
			body
		}
	}

	fn native_item_text(
		&self,
		work: &AgentWorkItemDto,
		content: &AgentTimelineContent,
		identity: &str,
		text: &str,
		truncated: bool,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let AgentTimelineContent::Item { kind, turn_id, item_id, attachments, activity, .. } =
			content
		else {
			unreachable!("item text renderer")
		};
		let row = gpui::div().w_full().min_w_0().flex().flex_col().gap_1();
		let label = match kind.as_str() {
			"userMessage" => "You",
			"agentMessage" => "Assistant",
			"plan" => "Proposed plan",
			"reasoning" => "Thinking",
			"sleep" => "Wait",
			"functionCallOutput" => "Tool result",
			_ => kind,
		};
		let mut row = row.when(kind != "reasoning", |row| {
			if kind == "sleep" {
				// Older cached pages have no activity projection for this native item.
				row.child(
					gpui::div()
						.flex()
						.items_center()
						.gap(gpui::px(8.))
						.py(gpui::px(5.))
						.text_size(typography::text_size(12.))
						.line_height(typography::text_size(18.))
						.text_color(ui_theme::rgb(TEXT_MUTED))
						.child(ui_feedback::execution_icon(format!("wait-{identity}"), "recorded"))
						.child(label.to_owned()),
				)
			} else {
				row.child(speaker(label.to_owned()))
			}
		});

		for attachment in attachments {
			row = row.child(self.native_attachment(work, turn_id, item_id, attachment, cx));
		}

		if !text.is_empty() {
			let selector = match kind.as_str() {
				"plan" => "native-plan-content",
				"reasoning" => "native-reasoning-summary",
				_ => "native-promotion-content",
			};

			row = row.child(gpui::div().debug_selector(move || selector.into()).child(
				if kind == "reasoning" {
					markdown::render_process(text, identity)
				} else {
					markdown::render(text, identity)
				},
			));
		}
		if truncated {
			row = row.child(agent_surface::muted("History preview shortened."));
		}

		if let Some(activity) = activity {
			return self.detail_row(
				work,
				activity,
				None,
				row.child(
					gpui::div()
						.flex()
						.items_center()
						.gap(gpui::px(8.))
						.child(ui_feedback::execution_icon(
							format!("execution-status-{identity}"),
							&activity.status,
						))
						.child(activity.label.clone()),
				),
				cx,
			);
		}

		row.into_any_element()
	}

	fn native_prompt_action(
		&self,
		work: &AgentWorkItemDto,
		content: &AgentTimelineContent,
		identity: &str,
		cx: &mut Context<Self>,
	) -> Option<AnyElement> {
		if self.native_agents.selected.is_some() {
			return None;
		}

		let AgentTimelineContent::Item { turn_id, item_id, .. } = content else {
			unreachable!("prompt renderer")
		};
		let thread = work.codex_thread_id.as_ref()?;
		let (owner, thread, turn, item) =
			(work.id.clone(), thread.clone(), turn_id.clone(), item_id.clone());
		let group: SharedString = format!("history-input-{identity}").into();
		let keyboard_source = (owner.clone(), thread.clone(), turn.clone(), item.clone());
		let edit = gpui::div()
			.debug_selector(|| "edit-message-action".into())
			.id(SharedString::from(format!("review-prompt-{identity}")))
			.role(Role::Button)
			.tab_index(0)
			.aria_label("Edit message")
			.size(gpui::px(USER_MESSAGE_ACTION_SIZE))
			.flex()
			.items_center()
			.justify_center()
			.rounded(gpui::px(6.))
			.opacity(0.)
			.group_hover(group.clone(), |style| style.opacity(1.))
			.focus(|style| style.opacity(1.))
			.cursor_pointer()
			.hover(|style| style.bg(ui_theme::rgba(HOVER_FILL)))
			.on_click(cx.listener(move |s, _, _, cx| {
				s.review_prompt(&owner, &thread, &turn, &item, cx);
			}))
			.on_key_down(cx.listener(move |s, event: &KeyDownEvent, _, cx| {
				if ["enter", "space"].contains(&event.keystroke.key.as_str()) {
					let (owner, thread, turn, item) = &keyboard_source;

					s.review_prompt(owner, thread, turn, item, cx);
					cx.stop_propagation();
				}
			}))
			.child(
				gpui::svg()
					.data(br#"<svg xmlns="http://www.w3.org/2000/svg" width="14" height="14"><path d="M2 9L9 2L12 5L5 12L1 13ZM7 4L10 7" fill="none" stroke="white" stroke-width="1.1"/></svg>"#)
					.text_color(ui_theme::rgb(TEXT_MUTED))
					.size(gpui::px(14.)),
			);

		Some(edit.into_any_element())
	}

	pub(super) fn observed_activity_content(
		&self,
		work: &AgentWorkItemDto,
		activity: &AgentActivityDto,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let content = AgentTimelineContent::Item {
			turn_id: activity.turn_id.clone(),
			item_id: activity.item_id.clone(),
			kind: activity.kind.clone(),
			phase: None,
			text: String::new(),
			truncated: false,
			activity: Some(activity.clone()),
			attachments: vec![],
			collaboration: None,
		};
		let identity = format!("observed-{}-{}-{}", work.id, activity.turn_id, activity.item_id);

		self.native_activity_content(work, &content, &identity, false, cx)
	}

	fn native_activity_content(
		&self,
		work: &AgentWorkItemDto,
		content: &AgentTimelineContent,
		identity: &str,
		native: bool,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let AgentTimelineContent::Item { activity: Some(activity), kind, collaboration, .. } =
			content
		else {
			unreachable!("activity renderer")
		};
		let label = activity_label(
			activity,
			collaboration.as_ref(),
			self.native_agents.lists.get(&work.id).map(Vec::as_slice).unwrap_or_default(),
		);
		let show_detail = !native
			&& activity.status != "unreported"
			&& !activity.detail.is_empty()
			&& activity.detail != label;
		let label = with_live_progress(
			activity,
			label,
			work.active_turn_id.as_deref(),
			activity.mcp_progress.is_some()
				&& self.read_connection_ready()
				&& !self.current_turn_completed(work),
		);
		let detail = native.then(|| self.activity_detail_control(work, activity)).flatten();
		let expanded = detail.as_ref().is_some_and(|(_, key)| {
			self.activity_detail.value.as_ref().is_some_and(|(current, _)| current == key)
		});
		let operation = match (kind.as_str(), activity.label.as_str()) {
			("commandExecution", "File read" | "File listing") => Symbol::Document,
			("commandExecution", "File search") | ("webSearch", _) => Symbol::ActivitySearch,
			("commandExecution", _) => Symbol::ActivityCommand,
			("fileChange", _) => Symbol::ActivityEdit,
			("mcpToolCall" | "dynamicToolCall" | "collabAgentToolCall", _) => Symbol::Agents,
			_ => Symbol::Document,
		};
		let row = gpui::div()
			.w_full()
			.min_w_0()
			.flex()
			.items_center()
			.gap(gpui::px(8.))
			.min_h(gpui::px(PROCESS_ROW_HEIGHT))
			.py(gpui::px(3.))
			.rounded(gpui::px(6.))
			.text_size(typography::text_size(12.))
			.line_height(typography::text_size(18.))
			.text_color(ui_theme::rgb(TEXT_MUTED))
			.child(ui_feedback::operation_icon(
				format!("execution-status-{identity}"),
				&activity.status,
				operation,
			))
			.child(
				gpui::div()
					.flex_1()
					.min_w_0()
					.text_ellipsis()
					.text_color(ui_theme::rgb(BODY))
					.child(label),
			)
			.when(show_detail, |row| {
				row.child(
					gpui::div()
						.text_size(typography::text_size(CAPTION_SIZE))
						.child(activity.detail.clone()),
				)
			})
			.when_some((kind == "sleep").then(|| waits::timing(activity)).flatten(), |d, time| {
				d.child(time)
			})
			.when_some(activity.duration_ms.filter(|_| kind != "sleep"), |d, ms| {
				d.child(
					gpui::div()
						.text_size(typography::text_size(CAPTION_SIZE))
						.child(ui_time::activity_elapsed(ms)),
				)
			})
			.when_some(
				(!expanded && kind == "commandExecution")
					.then_some(activity.retained_output_lines)
					.flatten()
					.filter(|count| *count > 0),
				|row, count| {
					row.child(
						gpui::div()
							.text_size(typography::text_size(CAPTION_SIZE))
							.debug_selector(|| "hidden-output-lines".into())
							.child(format!(
								"{count} output {}",
								if count == 1 { "line" } else { "lines" }
							)),
					)
				},
			)
			.when(detail.is_some() && detail::supports_activity_detail(kind), |row| {
				row.child(
					gpui::div()
						.debug_selector(|| "tool-chevron-bounds".into())
						.flex_none()
						.size(gpui::px(12.))
						.child(workspace_symbols::process_chevron(
							SharedString::from(format!("tool-chevron-{identity}")),
							expanded,
						)),
				)
			});

		if let Some((ids, key)) = detail {
			self.detail_row_with_control(activity, collaboration.as_ref(), row, ids, key, cx)
		} else {
			row.into_any_element()
		}
	}

	fn native_promotion(
		&self,
		work: &AgentWorkItemDto,
		content: &AgentTimelineContent,
		identity: &str,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let AgentTimelineContent::Promotion {
			turn_id,
			agent_item_id,
			presentation,
			index,
			resolved,
			..
		} = content
		else {
			unreachable!("promotion renderer")
		};
		let row = gpui::div().w_full().min_w_0().flex().flex_col().gap_1();
		let target = resolved
			.as_ref()
			.map(|item| {
				(
					item.text.as_str(),
					item.truncated,
					item.activity.as_ref(),
					item.attachments.as_slice(),
				)
			})
			.or_else(|| {
				let mut matches =
					self.timeline.native.entries.iter().filter_map(|entry| match &entry.content {
						AgentTimelineContent::Item {
							turn_id: turn,
							item_id,
							text,
							truncated,
							activity,
							attachments,
							..
						} if turn == turn_id && item_id == agent_item_id => Some((
							text.as_str(),
							*truncated,
							activity.as_ref(),
							attachments.as_slice(),
						)),
						_ => None,
					});
				let first = matches.next()?;

				matches.next().is_none().then_some(first)
			});
		let mut row = row.child(agent_surface::muted("Shared during voice conversation"));

		match target {
			Some((text, truncated, activity, attachments)) => {
				for attachment in attachments {
					row = row.child(self.native_attachment(
						work,
						turn_id,
						agent_item_id,
						attachment,
						cx,
					));
				}

				if presentation == "inlineVisualization" {
					row = row.child(agent_surface::muted(&format!(
						"Visualization {} is in the referenced message.",
						u64::from(index.unwrap_or_default()) + 1
					)));
				} else if !text.is_empty() {
					row = row.child(
						gpui::div()
							.debug_selector(|| "native-promotion-content".into())
							.child(markdown::render(text, identity)),
					);
				}
				if truncated {
					row = row.child(agent_surface::muted("Shared content preview shortened."));
				}

				if let Some(activity) = activity {
					return self.detail_row(
						work,
						activity,
						None,
						row.child(activity.label.clone()),
						cx,
					);
				}
			},
			_ =>
				row = row.child(
					gpui::div().debug_selector(|| "native-promotion-unavailable".into()).child(
						agent_surface::muted(
							"Result unavailable. Decodex will check again when history refreshes.",
						),
					),
				),
		}

		row.into_any_element()
	}
}

pub(super) fn scheduled_followup_source() -> Div {
	ui_theme::metric_text()
		.debug_selector(|| "native-scheduled-followup-source".into())
		.flex()
		.flex_none()
		.items_center()
		.gap(gpui::px(4.))
		.text_color(ui_theme::rgb(TEXT_MUTED))
		.child(
			gpui::svg()
				.data(br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 11 11"><g fill="none" stroke="white" stroke-width="1"><circle cx="5.5" cy="5.5" r="4.25"/><path d="M5.5 2.5V5.5L7.5 6.5"/></g></svg>"#)
				.size(gpui::px(PROCESS_ICON_SIZE))
				.flex_none()
				.text_color(ui_theme::rgb(TEXT_MUTED)),
		)
		.child("Scheduled follow-up")
}

/// Only expanded, completed process records use the guide gutter.
pub(super) fn process_indent(content: impl IntoElement) -> AnyElement {
	gpui::div()
		.debug_selector(|| "archived-process-content".into())
		.w_full()
		.min_w_0()
		.pl(gpui::px(8.))
		.child(
			gpui::div()
				.w_full()
				.min_w_0()
				.border_l_1()
				.border_color(ui_theme::rgb(LINE_STRONG).opacity(0.45))
				.pl(gpui::px(14.))
				.child(content),
		)
		.into_any_element()
}

pub(super) fn attachment_caption(attachment: &AgentTimelineAttachment) -> String {
	let kind = match attachment.kind.as_str() {
		"image" | "localImage" | "imageView" | "imageGeneration" | "inputImage" => "Image",
		"audio" | "localAudio" | "inputAudio" => "Audio",
		"skill" => "Skill",
		"mention" => "Mention",
		"resource" | "resource_link" => "Resource",
		_ => "Attachment",
	};

	if attachment.label == kind { kind.into() } else { format!("{kind}: {}", attachment.label) }
}

fn with_live_progress(
	activity: &AgentActivityDto,
	label: String,
	turn: Option<&str>,
	live: bool,
) -> String {
	if live
		&& activity.kind == "mcpToolCall"
		&& activity.status == "running"
		&& turn == Some(activity.turn_id.as_str())
		&& let Some(progress) = &activity.mcp_progress
	{
		return format!("{label} ({progress})");
	}

	label
}

/// Use source identities for names; keep unknown tool names available verbatim.
pub(in crate::shell::agent_surface) fn activity_label(
	activity: &AgentActivityDto,
	collaboration: Option<&AgentCollaborationDto>,
	agents: &[NativeAgentDto],
) -> String {
	if let Some(call) = collaboration {
		let target = match call.receiver_thread_ids.as_slice() {
			[thread] => agents
				.iter()
				.find(|agent| &agent.thread_id == thread)
				.map(|agent| agent.title.clone()),
			threads if threads.len() > 1 => Some(format!("{} agents", threads.len())),
			_ => None,
		};
		let target = target.unwrap_or_else(|| {
			if activity.kind == "subAgentActivity" && !activity.detail.is_empty() {
				activity.detail.rsplit('/').next().unwrap_or("Agent").replace('_', " ")
			} else {
				"agents".into()
			}
		});
		let label = match call.tool.as_str() {
			"wait" => Some(format!("Wait for {target}")),
			"spawnAgent" => Some(format!("Start {target}")),
			"subAgentActivity/started" => Some(format!("Started {target}")),
			"sendInput" => Some(format!("Message {target}")),
			"subAgentActivity/interacted" => Some(format!("Sent message to {target}")),
			"resumeAgent" => Some(format!("Resume {target}")),
			"closeAgent" => Some(format!("Stop {target}")),
			"subAgentActivity/interrupted" => Some(format!("Stopped {target}")),
			"subAgentActivity/completed" => Some(format!("{target} finished the turn")),
			_ => None,
		};

		if let Some(label) = label {
			return label;
		}
	}

	if matches!(activity.kind.as_str(), "dynamicToolCall" | "mcpToolCall")
		&& !activity.detail.is_empty()
	{
		// Keep authentication errors and other actionable source labels visible.
		if activity.label != "Using tool" {
			return activity.label.clone();
		}

		let tool = activity.detail.rsplit('/').next().unwrap_or(&activity.detail);

		return match tool {
			"agent_list_work" => "Checking tasks",
			"agent_read_work" => "Reading task history",
			"agent_create_work" => "Creating task",
			"agent_continue_worker" => "Continuing agent",
			"agent_disposition" => "Recording task assessment",
			"agent_resolve_goal" => "Recording goal completion",
			"agent_resolve_decision" => "Recording decision",
			"agent_add_dependency" => "Connecting tasks",
			"agent_create_goal" => "Creating goal",
			"agent_create_manager" => "Creating coordinator",
			_ => return activity.detail.clone(),
		}
		.into();
	}

	activity.label.clone()
}

fn terminal_notice(notice: TurnNotice<'_>, deferred: bool, identity: &str) -> Div {
	let selector = match (notice.reason.is_some(), deferred) {
		(true, true) => "native-deferred-turn-error",
		(true, false) => "native-physical-turn-error",
		(false, true) => "native-deferred-turn-status",
		(false, false) => "native-physical-turn-status",
	};
	let row = gpui::div().debug_selector(move || selector.into()).min_w_0();
	let label = notice.kind.label();

	if notice.kind == TurnNoticeKind::Interrupted {
		return row
			.text_size(typography::text_size(COMPACT_BODY_SIZE))
			.line_height(typography::text_size(COMPACT_BODY_LINE_HEIGHT))
			.text_color(ui_theme::rgb(TEXT_MUTED))
			.child(label)
			.children(
				notice.reason.map(|error| gpui::div().min_w_0().child(error.message.clone())),
			);
	}

	let (message, body) = failed_turn_text(notice);

	failed_turn_notice(row, identity, message, body)
}

fn failed_turn_text(notice: TurnNotice<'_>) -> (&str, gpui::StyledText) {
	let message = notice.reason.map_or(notice.kind.label(), |error| error.message.as_str());
	// Reserve the icon and its gap only on the first line. Join the space to the message.
	let body = gpui::StyledText::new(format!("\u{200e}\u{2003}\u{2002}\u{2060}{message}"));

	(message, body)
}

fn failed_turn_notice(row: Div, identity: &str, message: &str, body: gpui::StyledText) -> Div {
	let tone = Tone::Error;
	let horizontal_padding = gpui::px(8.);
	let vertical_padding = gpui::px(4.);

	row.relative()
		.w_full()
		.px(horizontal_padding)
		.py(vertical_padding)
		.rounded(gpui::px(4.))
		.bg(ui_theme::rgb(ERROR).opacity(0.19))
		.text_size(typography::text_size(READING_SIZE))
		.font_weight(FontWeight::NORMAL)
		.line_height(typography::text_size(READING_LINE_HEIGHT))
		.text_color(ui_theme::rgb(PRIMARY))
		.child(
			gpui::div()
				.debug_selector(|| "native-turn-failure-indicator".into())
				.absolute()
				.left(horizontal_padding)
				.top(vertical_padding)
				.flex()
				.h(gpui::px(READING_LINE_HEIGHT))
				.items_center()
				.child(tone.icon()),
		)
		.child(
			gpui::div()
				.id(SharedString::from(format!("native-turn-failure-{identity}")))
				.role(Role::Label)
				.aria_label(message.to_owned())
				.child(body),
		)
}

fn output_key(work: &AgentWorkItemDto, turn: &str, item: &str) -> String {
	serde_json::json!(["output", work.id, work.codex_thread_id, turn, item]).to_string()
}

fn speaker(text: impl Into<SharedString>) -> Div {
	gpui::div()
		.text_size(typography::text_size(METRIC_SIZE))
		.line_height(typography::text_size(CAPTION_LINE_HEIGHT))
		.font_weight(FontWeight::MEDIUM)
		.text_color(ui_theme::rgb(SECONDARY))
		.child(text.into())
}

fn process_text(kind: &str, text: &str, identity: &str, truncated: bool) -> AnyElement {
	gpui::div()
		.when(kind == "reasoning", |row| row.debug_selector(|| "native-reasoning-summary".into()))
		.child(markdown::render_process(text, identity))
		.when(truncated, |row| row.child(agent_surface::muted("History preview shortened.")))
		.into_any_element()
}

#[cfg(test)]
mod tests {
	use std::thread;

	use gpui::{
		self, AppContext, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
	};

	use crate::{
		shell::agent_surface::native_timeline::{
			self, Binding, Timeline,
			render::{AgentSurface, AgentTimelineContent, AgentTimelineEntry, Context},
		},
		ui_frame, ui_theme,
	};
	use decodex_protocol::{
		AgentHistoryResult, AgentLiveMessageDto, AgentLiveMessageKind, AgentTimelineError,
		AgentTimelinePage,
	};

	struct FailureCard {
		error: AgentTimelineError,
		layout: Option<gpui::TextLayout>,
	}
	impl gpui::Render for FailureCard {
		fn render(
			&mut self,
			_: &mut gpui::Window,
			_: &mut gpui::Context<Self>,
		) -> impl IntoElement {
			let notice = native_timeline::TurnNotice::new(Some("failed"), Some(&self.error));
			let (message, text) = super::failed_turn_text(notice.unwrap());

			self.layout = Some(text.layout().clone());

			gpui::div().p(gpui::px(20.)).child(
				gpui::div().debug_selector(|| "test-reply-lane".into()).w(gpui::px(210.)).child(
					super::failed_turn_notice(
						gpui::div().debug_selector(|| "test-failure-surface".into()),
						"test-turn",
						message,
						text,
					),
				),
			)
		}
	}

	fn assert_accessible_body(window: &gpui::Window, expected: &str) {
		let tree = window.debug_a11y_tree_json().expect("rendered accessibility tree");
		let tree: serde_json::Value = serde_json::from_str(&tree).unwrap();
		let nodes = tree["nodes"].as_object().unwrap();
		let mut labels = nodes.values().filter(|node| node["aria"]["role"] == "Label");

		assert_eq!(labels.next().expect("failure body")["aria"]["label"], expected);
		assert!(labels.next().is_none());
	}

	#[gpui::test]
	fn terminal_notice_uses_one_reading_body_with_an_inline_failure_icon(
		cx: &mut gpui::TestAppContext,
	) {
		let message = "The provider could not complete this response within the current usage limit.\n\nPlease try again after the limit resets.";
		let (fixture, visual) = cx.add_window_view(|_, _| FailureCard {
			error: AgentTimelineError { message: message.into(), truncated: false },
			layout: None,
		});

		visual.simulate_accessibility_activation();

		let layout = visual.update(|window, cx| {
			ui_frame::draw_current_frame(window, cx);

			assert_accessible_body(window, message);

			fixture.read(cx).layout.clone().unwrap()
		});
		let rendered = layout.text();
		let provider_start = rendered.find(message).expect("the full provider error");

		assert!(!rendered.contains("Response failed"));

		let bounds = layout.bounds();
		let lane = visual.debug_bounds("test-reply-lane").expect("reply lane");
		let card = visual.debug_bounds("test-failure-surface").expect("failure surface");

		assert_eq!(card.left(), lane.left());
		assert_eq!(card.right(), lane.right());
		assert_eq!(bounds.left(), card.left() + gpui::px(8.));
		assert_eq!(bounds.right(), card.right() - gpui::px(8.));
		assert_eq!(card.top(), bounds.top() - gpui::px(4.));
		assert_eq!(card.bottom(), bounds.bottom() + gpui::px(4.));

		visual.update(|window, _| {
			let red = ui_theme::rgb(crate::ui_theme::ERROR);
			let scale = window.scale_factor();
			let bounds = card.scale(scale);
			let quads = window.painted_quads();
			let mut surface = quads.iter().filter(|quad| quad.bounds == bounds);

			// GPUI paints the rectangular interior and masks separate rounded edge strips.
			assert!(surface.clone().any(|quad| {
				quad.corner_radii == gpui::Corners::all(gpui::px(4.).scale(scale))
			}));
			assert!(surface.all(|quad| {
				quad.background == gpui::Background::from(red.opacity(0.19))
					&& quad.border_widths == gpui::Edges::all(gpui::px(0.).scale(scale))
			}));
		});

		let line_height = gpui::px(super::READING_LINE_HEIGHT);

		assert_eq!(layout.line_height(), line_height);

		let first = layout.position_for_index(provider_start).expect("first glyph");

		assert_eq!(first.y, bounds.top());

		let icon = visual.debug_bounds("native-turn-failure-indicator").expect("inline icon");

		assert_eq!(icon.origin, bounds.origin);
		assert_eq!(icon.size.width, gpui::px(14.));
		assert!(first.x > icon.right(), "the first glyph clears the icon");

		let wrapped_start = layout.wrapped_text().split_once('\n').unwrap().0.len();

		assert!(wrapped_start < provider_start + message.find('\n').unwrap());

		let wrapped_line =
			gpui::point(bounds.left() + gpui::px(1.), bounds.top() + line_height + gpui::px(3.));

		assert_eq!(layout.index_for_position(wrapped_line), Ok(wrapped_start));

		let explicit_start = rendered.find("Please").unwrap();
		let explicit = layout.position_for_index(explicit_start).expect("explicit line start");
		let before_break = layout.position_for_index(rendered.find(".\n\n").unwrap()).unwrap();

		assert_eq!(explicit.x, bounds.left());
		assert_eq!(explicit.y - before_break.y, line_height * 2.);

		let short_message = "Usage limit reached.";

		fixture.update(visual, |fixture, cx| {
			fixture.error.message = short_message.into();

			cx.notify();
		});

		let short_layout = visual.update(|window, cx| {
			ui_frame::draw_current_frame(window, cx);

			assert_accessible_body(window, short_message);

			fixture.read(cx).layout.clone().unwrap()
		});
		let short_card = visual.debug_bounds("test-failure-surface").expect("short surface");

		assert_eq!(short_card.left(), card.left());
		assert_eq!(short_card.right(), card.right());
		assert_eq!(short_card.size.height, line_height + gpui::px(8.));
		assert_eq!(short_layout.bounds().left(), short_card.left() + gpui::px(8.));

		let short_end = short_layout.position_for_index(short_layout.len()).unwrap();

		assert!(short_end.x < lane.right());

		fixture.update(visual, |fixture, cx| {
			fixture.error.message = "\n ".into();

			cx.notify();
		});

		visual.update(|window, cx| {
			ui_frame::draw_current_frame(window, cx);

			assert_accessible_body(window, "Response failed");

			assert!(fixture.read(cx).layout.as_ref().unwrap().text().ends_with("Response failed"));
		});
	}

	#[test]
	fn activity_labels_name_agents_and_actions_without_masking_errors_or_unknown_tools() {
		let agents = vec![decodex_protocol::NativeAgentDto {
			model: None,
			reasoning_effort: None,
			thread_id: "child".into(),
			parent_thread_id: "parent".into(),
			title: "Mia".into(),
			task: String::new(),
			status: "idle".into(),
		}];
		let mut activity: decodex_protocol::AgentActivityDto =
			serde_json::from_value(serde_json::json!({
				"turn_id":"turn", "item_id":"item", "kind":"subAgentActivity", "status":"completed",
				"label":"Subagent completed a turn", "detail":"/root/reviewer", "duration_ms":null
			}))
			.unwrap();
		let mut call = decodex_protocol::AgentCollaborationDto {
			model: None,
			reasoning_effort: None,
			results: vec![],
			sender_thread_id: "parent".into(),
			receiver_thread_ids: vec!["child".into()],
			tool: "subAgentActivity/completed".into(),
			status: "completed".into(),
			prompt: String::new(),
		};

		assert_eq!(super::activity_label(&activity, Some(&call), &agents), "Mia finished the turn");

		call.tool = "wait".into();

		assert_eq!(super::activity_label(&activity, Some(&call), &agents), "Wait for Mia");

		activity.kind = "dynamicToolCall".into();
		activity.label = "Using tool".into();
		activity.detail = "agent_list_work".into();

		assert_eq!(super::activity_label(&activity, None, &[]), "Checking tasks");

		activity.detail = "decodex/agent_read_work".into();

		assert_eq!(super::activity_label(&activity, None, &[]), "Reading task history");

		activity.detail = "docs/search".into();

		assert_eq!(super::activity_label(&activity, None, &[]), "docs/search");

		activity.kind = "mcpToolCall".into();
		activity.status = "running".into();
		activity.mcp_progress = Some("Scanning 12 of 30 partitions".into());

		let render = |turn, live| {
			super::with_live_progress(
				&activity,
				super::activity_label(&activity, None, &[]),
				turn,
				live,
			)
		};

		assert_eq!(
			render(Some(&activity.turn_id), true),
			"docs/search (Scanning 12 of 30 partitions)"
		);
		assert_eq!(render(Some(&activity.turn_id), false), "docs/search");
		assert_eq!(render(Some("other"), true), "docs/search");

		activity.status = "failed".into();
		activity.label = "Sign-in required".into();

		assert_eq!(
			super::with_live_progress(
				&activity,
				activity.label.clone(),
				Some(&activity.turn_id),
				true
			),
			"Sign-in required"
		);

		assert_eq!(super::activity_label(&activity, None, &[]), "Sign-in required");
	}

	#[gpui::test]
	fn native_weather_does_not_require_a_duplicate_local_message(cx: &mut gpui::TestAppContext) {
		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, cx| {
			s.visual_workspace_fixture(cx);

			let work = s.snapshot.as_ref().unwrap().work_items[0].clone();

			s.history = None;

			let forecast = decodex_protocol::WeatherForecast::parse(include_str!(
				"../examples/fixtures/singapore-weather.txt"
			))
			.unwrap();

			s.timeline.native.weather.insert("weather-turn".into(), vec![forecast.clone()]);

			for kind in ["weather", "forecast"] {
				let text = format!("Cloudy. \u{e200}{kind}\u{e202}{}\u{e201}", forecast.reference);

				assert_eq!(
					s.native_message_entry(&work, "weather-turn", &text, "agentMessage").weather,
					vec![forecast.clone()]
				);
				assert!(
					s.native_message_entry(&work, "different-turn", &text, "agentMessage")
						.weather
						.is_empty()
				);
				assert!(
					s.native_message_entry(&work, "weather-turn", &text, "userMessage")
						.weather
						.is_empty()
				);
			}
		});
	}

	#[gpui::test]
	fn native_message_metadata_preserves_the_provider_role(cx: &mut gpui::TestAppContext) {
		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, cx| {
			s.visual_workspace_fixture(cx);

			let work = s
				.snapshot
				.as_ref()
				.unwrap()
				.work_items
				.iter()
				.find(|work| Some(&work.id) == s.selected.as_ref())
				.unwrap()
				.clone();
			let mut user = s.native_message_entry(&work, "same-turn", "Echo", "userMessage");

			user.id = 91;
			user.kind = "user".into();

			let mut assistant = user.clone();

			assistant.id = 92;
			assistant.kind = "assistant".into();
			assistant.duration_ms = Some(500);

			for rows in
				[vec![user.clone(), assistant.clone()], vec![assistant.clone(), user.clone()]]
			{
				let (_, super::super::AgentHistoryResult::Available { entries, .. }) =
					s.history.as_mut().unwrap()
				else {
					panic!("fixture history")
				};

				*entries = rows;

				let reply = s.native_message_entry(&work, "same-turn", "Echo", "agentMessage");

				assert_eq!(reply.kind, "assistant");
				assert_eq!(reply.id, 92);
				assert_eq!(reply.duration_ms, Some(500));

				let prompt = s.native_message_entry(&work, "same-turn", "Echo", "userMessage");

				assert_eq!(prompt.kind, "user");
				assert_eq!(prompt.id, 91);
				assert_eq!(prompt.duration_ms, None);
			}

			let (_, super::super::AgentHistoryResult::Available { entries, .. }) =
				s.history.as_mut().unwrap()
			else {
				panic!("fixture history")
			};

			user.kind = "instruction".into();
			*entries = vec![user];

			let prompt = s.native_message_entry(&work, "same-turn", "Echo", "userMessage");

			assert_eq!(prompt.kind, "instruction");

			let reply = s.native_message_entry(&work, "same-turn", "Echo", "agentMessage");

			assert_eq!(reply.kind, "assistant");
			assert_eq!(reply.id, 0);
			assert_eq!(reply.text, "Echo");
		});
	}

	#[gpui::test]
	fn live_step_keeps_its_position_when_native_history_acknowledges_it(
		cx: &mut gpui::TestAppContext,
	) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		visual.simulate_resize(gpui::size(gpui::px(1_400.), gpui::px(1_400.)));

		let message = surface.update(visual, |s, cx| {
			prepare_footer_history(
				s,
				cx,
				"The first command is complete. Checking the next result.",
			);

			let mut message = s.timeline.native.entries[0].clone();

			if let AgentTimelineContent::Item { phase, .. } = &mut message.content {
				*phase = Some("commentary".into());
			}

			let mut command = message.clone();

			command.position = 0;

			if let AgentTimelineContent::Item { kind, item_id, text, phase, activity, .. } =
				&mut command.content
			{
				*kind = "commandExecution".into();
				*item_id = "first-command".into();

				text.clear();

				*phase = None;
				*activity = Some(
					serde_json::from_value(serde_json::json!({
						"turn_id":"turn", "item_id":"first-command", "kind":"commandExecution",
						"status":"completed", "label":"Command", "detail":"Exit code 0"
					}))
					.unwrap(),
				);
			}

			s.timeline.native.entries = vec![command];

			cx.notify();

			message
		});

		visual.update(crate::ui_frame::draw_current_frame);

		thread::sleep(std::time::Duration::from_millis(750));

		visual.update(crate::ui_frame::draw_current_frame);

		thread::sleep(std::time::Duration::from_millis(240));

		visual.update(crate::ui_frame::draw_current_frame);

		let streamed = visual.debug_bounds("native-live-output").unwrap();

		surface.update(visual, |s, cx| {
			s.timeline.native.entries.push(message);
			cx.notify();
		});
		visual.update(crate::ui_frame::draw_current_frame);

		let retained = visual.debug_bounds("native-promotion-content").unwrap();

		assert_eq!(retained, streamed, "acknowledging a streamed step must not move it");

		surface.update(visual, |s, cx| {
			if let AgentTimelineContent::Item { phase, .. } =
				&mut s.timeline.native.entries[1].content
			{
				*phase = Some("final_answer".into());
			}

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert_eq!(
			visual.debug_bounds("native-promotion-content").unwrap(),
			streamed,
			"a final answer must keep its streaming position before the completion transition"
		);
	}

	#[gpui::test]
	fn live_answer_keeps_its_bounds_when_saved_and_completed(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		visual.simulate_resize(gpui::size(gpui::px(1_400.), gpui::px(1_400.)));

		let text = "One received paragraph.\n\nAnother received paragraph.";
		let entry = surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);

			s.workspace.graph_visible = false;

			let work = s
				.snapshot
				.as_mut()
				.unwrap()
				.work_items
				.iter_mut()
				.find(|work| Some(&work.id) == s.selected.as_ref())
				.unwrap();

			work.codex_thread_id = Some("native-thread".into());

			s.timeline.native.replace(
				Binding {
					work: work.id.clone(),
					thread: "native-thread".into(),
					account: "account".into(),
				},
				AgentTimelinePage {
					terminal_turns: Default::default(),
					scheduled_followup_turns: Default::default(),
					source_threads: Default::default(),
					thread_id: "native-thread".into(),
					entries: vec![],
					next_cursor: None,
					weather: Default::default(),
					thread_token_total: None,
					thread_token_breakdown: None,
					thread_metrics: None,
					safety_buffering_turn_id: None,
					observed_activities: Vec::new(),
					active_realtime_session_at_page_start: None,
				},
			);

			let (_, AgentHistoryResult::Available { entries, live, .. }) =
				s.history.as_mut().unwrap()
			else {
				panic!("fixture history")
			};

			entries.clear();

			*live = vec![AgentLiveMessageDto {
				kind: AgentLiveMessageKind::AgentMessage,
				turn_id: "turn".into(),
				item_id: "message".into(),
				text: text.into(),
				truncated: false,
			}];

			let mut entry = rendered_entries()[1].clone();

			if let AgentTimelineContent::Item { text: saved, truncated, .. } = &mut entry.content {
				*saved = text.into();
				*truncated = false;
			}

			cx.notify();

			entry
		});

		visual.update(crate::ui_frame::draw_frame);

		thread::sleep(std::time::Duration::from_millis(750));

		visual.update(crate::ui_frame::draw_frame);

		// The text's final line was measured in that frame. Let its height settle
		// before comparing the live and saved representations of the same output.
		thread::sleep(std::time::Duration::from_millis(240));

		visual.update(crate::ui_frame::draw_frame);

		let live = visual.debug_bounds("native-live-output").unwrap();

		surface.update(visual, |s, cx| {
			s.timeline.native.entries.push(entry);
			cx.notify();
		});
		visual.update(crate::ui_frame::draw_frame);

		assert!(visual.debug_bounds("native-live-output").is_none());
		assert_eq!(
			visual.debug_bounds("native-promotion-content").unwrap(),
			live,
			"saving must not replay text or change the response footprint"
		);

		surface.update(visual, |s, cx| {
			let (_, AgentHistoryResult::Available { live, .. }) = s.history.as_mut().unwrap()
			else {
				panic!("fixture history")
			};

			live.clear();
			cx.notify();
		});

		visual.update(crate::ui_frame::draw_frame);

		assert_eq!(
			visual.debug_bounds("native-promotion-content").unwrap(),
			live,
			"the response footer must not change height on completion"
		);
	}

	#[gpui::test]
	fn native_answer_footer_appears_only_after_completion(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		visual.simulate_resize(gpui::size(gpui::px(1_400.), gpui::px(1_400.)));

		let original = "Draft response\n\n$$\n\\frac{a}{b}";
		let selector = surface.update(visual, |s, cx| prepare_footer_history(s, cx, original));
		let selector = Box::leak(selector.into_boxed_str());

		for completed in [false, true] {
			if completed {
				surface.update(visual, |s, cx| {
					let (_, super::super::AgentHistoryResult::Available { live, .. }) =
						s.history.as_mut().unwrap()
					else {
						panic!("fixture history")
					};

					live.clear();
					s.timeline.native.entries.push(AgentTimelineEntry {
						position: 2,
						content: AgentTimelineContent::TurnBoundary {
							started_at_micros: None,
							turn_id: "turn".into(),
							completed: true,
							status: Some("completed".into()),
							duration_ms: Some(1_200),
							usage: None,
							timing: None,
							usage_summary: None,
							error: None,
						},
					});
					cx.notify();
				});
			}

			visual.update(|window, cx| {
				ui_frame::draw_frame(window, cx);
			});

			// Present received text over frames before reading the copy control bounds.
			if completed {
				let initial = visual.debug_bounds("response-footer").expect("mounted footer slot");

				assert!(
					initial.size.height < gpui::px(24.),
					"new metadata must grow without jumping"
				);
			}

			for _ in 0..32 {
				thread::sleep(std::time::Duration::from_millis(16));

				visual.update(crate::ui_frame::draw_frame);
			}

			if !completed {
				assert!(
					visual.debug_bounds(selector).is_none(),
					"streaming output has no response action"
				);

				continue;
			}

			let copy = visual.debug_bounds(selector).expect("completed response is copyable");

			assert!(visual.debug_bounds("turn-metrics-hover").is_some());
			assert!(visual.debug_bounds("response-footer").unwrap().size.height >= gpui::px(24.));

			visual.simulate_mouse_down(copy.center(), gpui::MouseButton::Left, Default::default());
			visual.update(crate::ui_frame::draw_frame);

			assert_eq!(visual.debug_bounds(selector), Some(copy));

			visual.simulate_mouse_up(copy.center(), gpui::MouseButton::Left, Default::default());
			visual.update(|_, cx| {
				assert_eq!(
					cx.read_from_clipboard().and_then(|item| item.text()),
					Some(original.into())
				);
			});
		}
	}

	fn prepare_footer_history(
		s: &mut AgentSurface,
		cx: &mut gpui::Context<AgentSurface>,
		original: &str,
	) -> String {
		s.visual_workspace_fixture(cx);

		s.workspace.graph_visible = false;

		let work = s
			.snapshot
			.as_mut()
			.unwrap()
			.work_items
			.iter_mut()
			.find(|work| Some(&work.id) == s.selected.as_ref())
			.unwrap();

		work.codex_thread_id = Some("native-thread".into());

		let work = work.clone();
		let mut entry = rendered_entries()[1].clone();

		if let AgentTimelineContent::Item { text, truncated, .. } = &mut entry.content {
			*text = original.into();
			*truncated = false;
		}

		let identity =
			serde_json::json!([work.id, work.codex_thread_id, native_timeline::key(&entry)])
				.to_string();

		s.timeline.native.replace(
			Binding {
				work: work.id.clone(),
				thread: "native-thread".into(),
				account: "account".into(),
			},
			AgentTimelinePage {
				terminal_turns: Default::default(),
				scheduled_followup_turns: Default::default(),
				source_threads: Default::default(),
				thread_id: "native-thread".into(),
				entries: vec![entry],
				next_cursor: None,
				weather: Default::default(),
				thread_token_total: None,
				thread_token_breakdown: None,
				thread_metrics: None,
				safety_buffering_turn_id: None,
				observed_activities: Vec::new(),
				active_realtime_session_at_page_start: None,
			},
		);

		let (_, super::super::AgentHistoryResult::Available { entries, live, .. }) =
			s.history.as_mut().unwrap()
		else {
			panic!("fixture history")
		};

		entries.clear();

		*live = vec![decodex_protocol::AgentLiveMessageDto {
			kind: decodex_protocol::AgentLiveMessageKind::AgentMessage,
			turn_id: "turn".into(),
			item_id: "message".into(),
			text: original.into(),
			truncated: false,
		}];

		cx.notify();

		format!("copy-response-{identity}")
	}

	fn plan_entry() -> AgentTimelineEntry {
		AgentTimelineEntry {
			position: 6,
			content: AgentTimelineContent::Item {
				collaboration: None,
				phase: None,

				turn_id: "plan-turn".into(),
				item_id: "plan-item".into(),
				kind: "plan".into(),
				text: "## Proposed work\n1. Inspect source\n2. Verify changes".into(),
				truncated: false,
				activity: None,
				attachments: vec![],
			},
		}
	}

	fn rendered_entries() -> Vec<AgentTimelineEntry> {
		vec![
			AgentTimelineEntry {
				position: 0,
				content: AgentTimelineContent::Item { collaboration: None,
phase: None,
					turn_id: "turn".into(),
					item_id: "input".into(),
					kind: "userMessage".into(),
					text: "Describe this image.".into(),
					truncated: false,
					activity: None,
					attachments: vec![decodex_protocol::AgentTimelineAttachment {
						index: 1,
						kind: "localImage".into(),
						label: "photo.png".into(),
						source: decodex_protocol::AgentTimelineAttachmentSource::Local,
					}],
				},
			},
			AgentTimelineEntry {
				position: 1,
				content: AgentTimelineContent::Item { collaboration: None,
phase: None,
					turn_id: "turn".into(),
					item_id: "message".into(),
					kind: "agentMessage".into(),
					text: "**Native result**\n\n```rust\nlet value = 1;\n```".into(),
					truncated: true,
					activity: None,
					attachments: vec![],
				},
			},
			AgentTimelineEntry {
				position: 2,
				content: AgentTimelineContent::Speech {
					item_id: "speech".into(),
					session_id: "voice".into(),
					role: "user".into(),
					text: "Explain the result.".into(),
					truncated: false,
				},
			},
			AgentTimelineEntry {
				position: 3,
				content: AgentTimelineContent::Promotion {
					item_id: "promotion".into(),
					session_id: "voice".into(),
					turn_id: "turn".into(),
					agent_item_id: "message".into(),
					presentation: "inlineVisualization".into(),
					resolved: None,
					index: Some(u32::MAX),
				},
			},
			AgentTimelineEntry {
				position: 4,
				content: AgentTimelineContent::Promotion {
					item_id: "off-page-promotion".into(),
					session_id: "voice".into(),
					turn_id: "older-turn".into(),
					agent_item_id: "off-page-message".into(),
					presentation: "inlineMarkdown".into(),
					index: None,
					resolved: Some(decodex_protocol::AgentTimelinePromotedContent {
						text: "**Resolved older message**".into(),
						truncated: false,
						activity: None,
						attachments: vec![],
					}),
				},
			},
			AgentTimelineEntry {
				position: 5,
				content: AgentTimelineContent::TurnBoundary { started_at_micros: None,
					turn_id: "turn".into(),
					completed: true,
					status: Some("failed".into()),
					duration_ms: Some(100),
					usage: Some(decodex_protocol::AgentTurnUsageDto { input_tokens: 120, output_tokens: 30, details: None }), timing: None, usage_summary: Some(
						"Turn tokens: input 120, output 30.\nThread total tokens: 900.\nObserved responses: 1. Showing 1 recorded amounts; units are provider-defined.\nResponse fixture: 0.12345678901234567890.".into(),
					),
					error: Some(decodex_protocol::AgentTimelineError {
						message: "Model is overloaded. Try again.".into(),
						truncated: true,
					}),
				},
			},
			plan_entry(),
		]
	}

	#[gpui::test]
	fn live_plan_and_reasoning_wait_for_exact_native_items(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		visual.simulate_resize(gpui::size(gpui::px(1_400.), gpui::px(1_400.)));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);

			s.workspace.graph_visible = false;

			let work = s
				.snapshot
				.as_mut()
				.unwrap()
				.work_items
				.iter_mut()
				.find(|work| Some(&work.id) == s.selected.as_ref())
				.unwrap();

			work.codex_thread_id = Some("native-thread".into());

			let mut history = Timeline::default();

			assert!(history.replace(
				Binding {
					work: work.id.clone(),
					thread: "native-thread".into(),
					account: "account".into()
				},
				AgentTimelinePage {
					terminal_turns: Default::default(),
					scheduled_followup_turns: Default::default(),
					source_threads: Default::default(),
					thread_id: "native-thread".into(),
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

			s.timeline.native = history;

			let Some((_, decodex_protocol::AgentHistoryResult::Available { live, .. })) =
				&mut s.history
			else {
				panic!("fixture history")
			};

			live.push(decodex_protocol::AgentLiveMessageDto {
				kind: decodex_protocol::AgentLiveMessageKind::Plan,
				turn_id: "plan-turn".into(),
				item_id: "plan-item".into(),
				text: "Draft proposal".into(),
				truncated: false,
			});
			live.push(decodex_protocol::AgentLiveMessageDto {
				kind: decodex_protocol::AgentLiveMessageKind::ReasoningSummary,
				turn_id: "reasoning-turn".into(),
				item_id: "plan-item".into(),
				text: "Public summary in progress".into(),
				truncated: false,
			});
			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("native-live-plan").is_some());
		assert!(visual.debug_bounds("native-live-reasoning-summary").is_some());

		surface.update(visual, |s, cx| {
			s.timeline.native.entries.push(plan_entry());
			cx.notify();
		});
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("native-live-plan").is_none());
		assert!(visual.debug_bounds("native-plan-content").is_some());
		assert!(visual.debug_bounds("native-live-reasoning-summary").is_some());

		surface.update(visual, |s, cx| {
			let mut entry = plan_entry();

			entry.position += 1;

			if let AgentTimelineContent::Item { turn_id, kind, text, .. } = &mut entry.content {
				*turn_id = "reasoning-turn".into();
				*kind = "reasoning".into();
				*text = "Final public summary".into();
			}

			s.timeline.native.entries.push(entry);
			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("native-live-reasoning-summary").is_none());
		assert!(visual.debug_bounds("native-reasoning-summary").is_some());
	}

	fn prepare_rendered_history(
		s: &mut AgentSurface,
		cx: &mut Context<AgentSurface>,
	) -> Vec<String> {
		s.visual_workspace_fixture(cx);

		s.workspace.graph_visible = false;

		let work = s
			.snapshot
			.as_mut()
			.unwrap()
			.work_items
			.iter_mut()
			.find(|work| Some(&work.id) == s.selected.as_ref())
			.unwrap();

		work.codex_thread_id = Some("native-thread".into());

		let mut entries = rendered_entries();

		entries.push(AgentTimelineEntry {
			position: 100,
			content: AgentTimelineContent::Item {
				collaboration: None,
				phase: None,

				turn_id: "summary-turn".into(),
				item_id: "summary-item".into(),
				kind: "reasoning".into(),
				text: "Checking the request.".into(),
				truncated: false,
				activity: None,
				attachments: vec![],
			},
		});

		let selectors = entries
			.iter()
			.map(|entry| {
				if matches!(entry.content, AgentTimelineContent::Speech { .. }) {
					return "voice-history-block".into();
				}

				format!(
					"native-history-{}",
					serde_json::json!([work.id, work.codex_thread_id, native_timeline::key(entry)])
				)
			})
			.collect::<Vec<_>>();
		let mut history = Timeline::default();

		assert!(history.replace(
			Binding {
				work: work.id.clone(),
				thread: "native-thread".into(),
				account: "account".into()
			},
			AgentTimelinePage {
				terminal_turns: Default::default(),
				scheduled_followup_turns: Default::default(),
				source_threads: Default::default(),
				thread_id: "native-thread".into(),
				entries,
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

		s.timeline.native = history;

		cx.notify();

		selectors
	}

	fn advance_metrics_hover(visual: &mut gpui::VisualTestContext, delay: std::time::Duration) {
		visual.run_until_parked();
		visual.executor().advance_clock(delay);
		visual.run_until_parked();
		visual.update(crate::ui_frame::draw_current_frame);
	}

	fn assert_turn_metrics_hover(visual: &mut gpui::VisualTestContext) {
		let dwell = crate::ui_motion::HOVER_OPEN_DELAY;
		let tick = std::time::Duration::from_millis(1);
		let details = visual.debug_bounds("turn-metrics-hover").expect("compact details control");

		visual.simulate_mouse_move(details.center(), gpui::MouseButton::Left, Default::default());
		visual.update(crate::ui_frame::draw_current_frame);
		visual.run_until_parked();

		assert!(visual.debug_bounds("native-turn-usage").is_none(), "passing over is not intent");

		visual.executor().advance_clock(dwell / 2);

		let away = gpui::point(gpui::px(1_390.), gpui::px(1_390.));

		visual.simulate_mouse_move(away, gpui::MouseButton::Left, Default::default());
		visual.update(crate::ui_frame::draw_current_frame);

		advance_metrics_hover(visual, dwell);

		assert!(
			visual.debug_bounds("native-turn-usage").is_none(),
			"leaving cancels pending details"
		);

		let details = visual.debug_bounds("turn-metrics-hover").unwrap();

		visual.simulate_mouse_move(details.center(), gpui::MouseButton::Left, Default::default());
		visual.update(crate::ui_frame::draw_current_frame);

		advance_metrics_hover(visual, dwell - tick);

		assert!(
			visual.debug_bounds("native-turn-usage").is_none(),
			"details wait for a steady hover"
		);

		visual.executor().advance_clock(tick);
		visual.run_until_parked();
		visual.update(crate::ui_frame::draw_current_frame);

		assert_eq!(
			details,
			visual.debug_bounds("turn-metrics-hover").unwrap(),
			"details must not shift the transcript"
		);
		assert!(visual.debug_bounds("native-turn-usage").is_some());
		assert!(
			visual.debug_bounds("observed-timing-details").is_none(),
			"missing activity does not add filler rows"
		);

		let card = visual.debug_bounds("popover-surface").unwrap();
		let gap = gpui::point(
			(details.left().max(card.left()) + details.right().min(card.right())) / 2.,
			if card.top() >= details.bottom() {
				(card.top() + details.bottom()) / 2.
			} else {
				(card.bottom() + details.top()) / 2.
			},
		);

		assert!(!card.contains(&gap) && !details.contains(&gap));

		visual.simulate_mouse_move(gap, gpui::MouseButton::Left, Default::default());

		advance_metrics_hover(visual, dwell * 4);

		let panel = visual.debug_bounds("native-turn-usage").unwrap();

		visual.simulate_mouse_move(panel.center(), gpui::MouseButton::Left, Default::default());
		visual.update(crate::ui_frame::draw_current_frame);
		visual.run_until_parked();
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(
			visual.debug_bounds("native-turn-usage").is_some(),
			"the pointer can enter details"
		);

		visual.simulate_mouse_move(away, gpui::MouseButton::Left, Default::default());
		visual.update(crate::ui_frame::draw_current_frame);
		visual.run_until_parked();
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("native-turn-usage").is_none(), "moving away closes details");

		visual.simulate_click(details.center(), Default::default());
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(
			visual.debug_bounds("native-turn-usage").is_some(),
			"click opens without waiting for hover"
		);

		visual.simulate_mouse_move(away, gpui::MouseButton::Left, Default::default());
		visual.run_until_parked();
		visual.executor().advance_clock(std::time::Duration::from_millis(600));
		visual.run_until_parked();
		visual.update(crate::ui_frame::draw_frame);

		assert!(
			visual.debug_bounds("native-turn-usage").is_some(),
			"clicked details stay open for inspection"
		);

		visual.simulate_click(away, Default::default());
		visual.update(crate::ui_frame::draw_current_frame);

		thread::sleep(std::time::Duration::from_millis(180));

		visual.update(crate::ui_frame::draw_frame);

		assert!(
			visual.debug_bounds("native-turn-usage").is_none(),
			"outside click dismisses details"
		);
		assert_eq!(details, visual.debug_bounds("turn-metrics-hover").unwrap());
	}

	#[gpui::test]
	fn native_messages_and_promotions_render_with_distinct_provider_identities(
		cx: &mut gpui::TestAppContext,
	) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		visual.simulate_resize(gpui::size(gpui::px(1_400.), gpui::px(1_400.)));

		let selectors = surface.update(visual, prepare_rendered_history);

		visual.update(crate::ui_frame::draw_current_frame);

		// Settle the workspace's sidebar entrance before measuring the footer.
		thread::sleep(std::time::Duration::from_millis(240));

		visual.update(crate::ui_frame::draw_current_frame);

		let bounds = selectors
			.into_iter()
			.map(|selector| {
				visual
					.debug_bounds(Box::leak(selector.clone().into_boxed_str()))
					.unwrap_or_else(|| panic!("missing {selector}"))
			})
			.collect::<Vec<_>>();

		assert!(bounds.iter().all(|bounds| bounds.size.height > gpui::px(0.)));
		assert!(bounds.windows(2).all(|pair| pair[0].bottom() <= pair[1].top()));
		assert!(visual.debug_bounds("native-turn-usage").is_none());

		assert_turn_metrics_hover(visual);

		assert!(visual.debug_bounds("native-plan-content").is_some());
		assert!(visual.debug_bounds("native-promotion-content").is_some());
		assert!(visual.debug_bounds("native-reasoning-summary").is_some());
		assert!(visual.debug_bounds("saved-local-history").is_none());

		surface.update(visual, |s, cx| {
			s.workspace.details_visible = true;

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		thread::sleep(std::time::Duration::from_millis(250));

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("native-history-source-toggle").is_none());
		assert!(visual.debug_bounds("saved-local-history").is_none());

		surface.update(visual, |s, cx| {
			let mut duplicate = s.timeline.native.entries[1].clone();

			duplicate.position = 7;

			s.timeline.native.entries.push(duplicate);
			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("native-promotion-unavailable").is_some());
	}

	#[gpui::test]
	fn unfinished_plan_stays_readable_without_response_actions(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		visual.simulate_resize(gpui::size(gpui::px(1_400.), gpui::px(1_400.)));

		let original = "## Draft\n\n$$\n\\frac{a}{b}";

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);

			s.workspace.graph_visible = false;

			let work = s
				.snapshot
				.as_mut()
				.unwrap()
				.work_items
				.iter_mut()
				.find(|work| Some(&work.id) == s.selected.as_ref())
				.unwrap();

			work.codex_thread_id = Some("native-thread".into());

			let work = work.clone();
			let mut partial = s.native_message_entry(&work, "plan-turn", original, "agentMessage");

			partial.id = 991;
			partial.kind = "partial_plan".into();
			partial.native_source = Some(decodex_protocol::AgentHistorySourceDto {
				thread_id: "native-thread".into(),
				turn_id: "plan-turn".into(),
				item_id: "plan-item".into(),
			});

			let (_, super::super::AgentHistoryResult::Available { entries, .. }) =
				s.history.as_mut().unwrap()
			else {
				panic!("fixture history");
			};

			*entries = vec![partial];

			let mut history = Timeline::default();

			assert!(history.replace(
				Binding {
					work: work.id.clone(),
					thread: "native-thread".into(),
					account: "account".into()
				},
				AgentTimelinePage {
					terminal_turns: Default::default(),
					scheduled_followup_turns: Default::default(),
					source_threads: Default::default(),
					thread_id: "native-thread".into(),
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

			s.timeline.native = history;

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("partial-receipt-991").is_some());
		assert!(visual.debug_bounds("copy-partial-991").is_none());

		for truncated in [true, false] {
			surface.update(visual, |s, cx| {
				let mut entry = plan_entry();

				if let AgentTimelineContent::Item { truncated: value, .. } = &mut entry.content {
					*value = truncated;
				}

				s.timeline.native.entries = vec![entry];

				cx.notify();
			});

			visual.update(crate::ui_frame::draw_current_frame);

			assert_eq!(visual.debug_bounds("partial-receipt-991").is_some(), truncated);
			assert!(visual.debug_bounds("copy-partial-991").is_none());
			assert!(visual.debug_bounds("native-plan-content").is_some());
		}
	}
}
