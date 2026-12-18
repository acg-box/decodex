//! Provider request forms bound to the exact persisted request event.
use std::cell::Cell;

use gpui::{
	AnyElement, AppContext as _, Div, FontWeight, KeyDownEvent, prelude::FluentBuilder as _,
};
use serde_json::{Map, Value};

#[cfg(test)]
use crate::shell::agent_surface::{
	AgentPendingEventDto, AgentSnapshotResult, AgentWorkKindDto, AgentWorkStatusDto, Duration,
};
use crate::{
	shell::{
		agent_surface,
		agent_surface::{
			AgentDispatchStateDto, AgentRequestResult, AgentSnapshotDto, AgentSurface,
			AgentWorkItemDto, ComposerInput, Context, InteractiveElement, IntoElement, LoadState,
			ParentElement, Role, SharedString, SmoothControl, StatefulInteractiveElement, Styled,
			SubmitComposer, ui_theme::BLUE,
		},
	},
	ui_feedback::Feedback,
	ui_scroll::SmoothScrollArea as _,
	ui_theme::{self, BODY_LINE_HEIGHT, BODY_SIZE, PANEL_DIVIDER, PANEL_HEADER_TINT, typography},
};
use decodex_protocol::MAX_HISTORY_INLINE_BYTES;

#[derive(Default)]
pub(super) struct RequestReader {
	event: i64,
	revision: u64,
	offset: usize,
	starts: Vec<usize>,
	pub(super) details_open: bool,
	pub(super) options_open: bool,
}
impl RequestReader {
	fn reset(&mut self, event: i64) {
		*self = Self {
			event,
			revision: self.revision.wrapping_add(1),
			starts: vec![0],
			..Default::default()
		};
	}

	fn navigate(&mut self, event: i64, revision: u64, from: usize, to: usize) {
		if self.event != event || self.revision != revision || self.offset != from {
			return;
		}
		if !self.starts.contains(&to) {
			self.starts.push(to);
		}

		self.offset = to;
	}
}

/// A timer belongs to one provider request, including after selection changes.
pub(super) struct QuestionTimer {
	started: std::time::Instant,
	disabled: bool,
	caption: Cell<Option<u64>>,
}
impl QuestionTimer {
	fn new(value: &Value, now: std::time::Instant) -> Self {
		Self {
			started: now,
			disabled: value["isBlocking"].as_bool() != Some(false),
			caption: Default::default(),
		}
	}

	fn caption(&self, now: std::time::Instant) -> Option<(u64, bool)> {
		let remaining = self.remaining(now);

		if remaining.is_some() {
			self.caption.set(remaining);
		}

		self.caption.get().map(|seconds| (seconds, remaining.is_some()))
	}

	fn remaining(&self, now: std::time::Instant) -> Option<u64> {
		if self.disabled {
			return None;
		}

		let elapsed = now.saturating_duration_since(self.started).as_secs();

		// Upstream ignores deprecated autoResolutionMs: 60s grace, then 60s visible.
		(elapsed >= 60).then(|| 120_u64.saturating_sub(elapsed))
	}

	fn claim_expired(&mut self, now: std::time::Instant) -> bool {
		if self.remaining(now) != Some(0) {
			return false;
		}

		// Never retry an automatic response, including after an uncertain acknowledgment.
		self.disabled = true;

		true
	}
}

impl AgentSurface {
	pub(super) fn prepare_question_inputs(
		&mut self,
		request: &AgentRequestResult,
		cx: &mut Context<Self>,
	) {
		let event = match request {
			AgentRequestResult::Available { event_id, .. } => *event_id,
			_ => 0,
		};

		self.request_reader.reset(event);
		self.prepare_mcp_inputs(request, cx);
		self.question_inputs.clear();

		if let AgentRequestResult::Available { event_id, method, request_json, .. } = request
			&& method == "item/tool/requestUserInput"
			&& let Ok(value) = serde_json::from_str::<Value>(request_json.as_str())
		{
			self.question_timers
				.entry(*event_id)
				.or_insert_with(|| QuestionTimer::new(&value, std::time::Instant::now()));

			for question in value["questions"].as_array().into_iter().flatten() {
				if let Some(id) = question["id"].as_str() {
					self.question_inputs.insert(
						id.into(),
						cx.new(|cx| {
							let mut input = ComposerInput::with_placeholder(
								40,
								"Your answer",
								"Reply to agent",
								cx,
							);

							if question["isSecret"].as_bool() == Some(true) {
								input.obscure();
							}

							input
						}),
					);
				}
			}
		}
	}

	pub(super) fn request_panel(
		&self,
		snapshot: &AgentSnapshotDto,
		work: &AgentWorkItemDto,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let Some(AgentRequestResult::Available { work_id, event_id, method, request_json }) =
			&self.request
		else {
			return gpui::div().into_any_element();
		};

		if work_id != &work.id || !snapshot.pending_events.iter().any(|event| event.id == *event_id)
		{
			return gpui::div().into_any_element();
		}

		let large = request_json.as_str().len() > MAX_HISTORY_INLINE_BYTES;
		let value: Value = serde_json::from_str(request_json.as_str()).unwrap_or_default();

		if method == "mcpServer/elicitation/request" {
			return self.mcp_form_panel(
				*event_id,
				&value,
				large.then_some(request_json.as_str()),
				cx,
			);
		}

		let mut panel = gpui::div()
			.capture_key_down(cx.listener(|s, _, _, cx| {
				s.snooze_question_timeout();
				cx.notify();
			}))
			.capture_any_mouse_down(cx.listener(|s, _, _, cx| {
				s.snooze_question_timeout();
				cx.notify();
			}))
			.on_action(cx.listener(|s, _: &SubmitComposer, _, cx| {
				s.submit_answers(cx);
				cx.stop_propagation();
			}))
			.p_3()
			.rounded(gpui::px(8.0))
			.border_1()
			.border_color(ui_theme::rgba(PANEL_DIVIDER))
			.flex()
			.flex_col()
			.gap_2();

		if large {
			panel = panel.child(self.large_request_panel(*event_id, request_json.as_str(), cx));
		}
		if method == "item/tool/requestUserInput" {
			for question in value["questions"].as_array().into_iter().flatten() {
				panel = panel.child(self.question_form(question, cx));
			}

			panel = panel.child(
				gpui::div()
					.id("agent-answer-questions")
					.role(Role::Button)
					.tab_index(0)
					.aria_label("Send answers")
					.cursor_pointer()
					.text_color(ui_theme::rgb(BLUE))
					.on_click(cx.listener(|s, _, _, cx| s.submit_answers(cx)))
					.child("Send answers")
					.smooth(),
			);

			if let Some((remaining, visible)) = self
				.question_timers
				.get(event_id)
				.and_then(|timer| timer.caption(std::time::Instant::now()))
			{
				// Keep the pressed option still when interaction cancels the timeout.
				panel =
					panel.child(gpui::div().when(!visible, |caption| caption.invisible()).child(
						agent_surface::muted(format!(
							"Auto-skips in {remaining}s. Interact to keep open."
						)),
					));
			}
		} else {
			panel = self.approval_request_panel(panel, method, request_json.as_str(), &value, cx);
		}

		panel.into_any_element()
	}

	pub(super) fn large_request_panel(
		&self,
		event: i64,
		text: &str,
		cx: &mut Context<Self>,
	) -> Div {
		let offset = self.request_reader.offset.min(text.len());
		let mut end = offset.saturating_add(8_192).min(text.len());

		while !text.is_char_boundary(end) {
			end -= 1;
		}

		let generation = self.generation;
		let revision = self.request_reader.revision;
		let section =
			self.request_reader.starts.iter().position(|start| *start == offset).unwrap_or(0) + 1;
		let previous =
			self.request_reader.starts.iter().copied().filter(|start| *start < offset).max();
		let mut panel = gpui::div()
			.flex()
			.flex_col()
			.gap_2()
			.child(format!("Request details (section {section})"))
			.child(
				gpui::div()
					.id("large-request-detail")
					.debug_selector(|| "large-request-detail".into())
					.max_h(gpui::px(280.0))
					.font_family(typography::code_family())
					.text_size(typography::code_size(12.0))
					.child(text[offset..end].to_owned())
					.smooth_scroll(format!("large-request-{event}-{revision}-{offset}"))
					.contain_scroll(),
			);

		for (id, label, target) in [
			("large-request-previous", "Previous section", previous),
			("large-request-next", "Next section", (end < text.len()).then_some(end)),
		] {
			let Some(target) = target else { continue };

			panel = panel.child(gpui::div().id(id).debug_selector(move || id.into())
				.role(Role::Button).tab_index(0).aria_label(label).cursor_pointer().child(label)
				.on_key_down(cx.listener(move |s, key: &KeyDownEvent, _, cx| {
					if ["enter", "space"].contains(&key.keystroke.key.as_str()) && s.generation == generation
						&& matches!(&s.request, Some(AgentRequestResult::Available { event_id, .. }) if *event_id == event) {
						cx.stop_propagation();
						s.request_reader.navigate(event, revision, offset, target); cx.notify();
					}
				}))
				.on_click(cx.listener(move |s, _, _, cx| {
					if s.generation == generation && matches!(&s.request, Some(AgentRequestResult::Available { event_id, .. }) if *event_id == event) {
						s.request_reader.navigate(event, revision, offset, target); cx.notify();
					}
				})));
		}

		if end == text.len() {
			panel = panel.child(agent_surface::muted("End of request"));
		}

		panel
	}

	pub(super) fn request_summary(&self, text: String) -> String {
		if text.len() > 4_096
			&& matches!(&self.request, Some(AgentRequestResult::Available { request_json, .. }) if request_json.as_str().len() > decodex_protocol::MAX_HISTORY_INLINE_BYTES)
		{
			"Full content is in Request details.".into()
		} else {
			text
		}
	}

	fn file_approval_details(&self, mut panel: Div, value: &Value) -> Div {
		let details =
			value["changeDetails"].as_str().unwrap_or("File paths and patch details unavailable.");

		panel = panel.child(
			gpui::div()
				.id("file-approval-details")
				.debug_selector(|| "file-approval-details".into())
				.max_h(gpui::px(280.0))
				.text_size(typography::code_size(12.0))
				.font_family(typography::code_family())
				.child(
					gpui::div()
						.debug_selector(|| "file-approval-content".into())
						.child(self.request_summary(details.to_owned())),
				)
				.smooth_scroll(format!("file-approval-{}", self.request_reader.revision))
				.contain_scroll(),
		);

		if value["changeDetailsTruncated"] == true {
			panel = panel.child(agent_surface::muted("File change details shortened"));
		}

		panel
	}

	fn approval_description(&self, mut panel: Div, method: &str, value: &Value) -> Div {
		let (heading, selector) = if method == "item/fileChange/requestApproval" {
			("Allow file changes?", "approval-kind-file-change")
		} else if method == "item/permissions/requestApproval" {
			("Allow requested access for this turn?", "approval-kind-permissions")
		} else if method == "item/commandExecution/requestApproval" && value["kind"] == "writeStdin"
		{
			("Allow input to the running terminal?", "approval-kind-write-stdin")
		} else {
			("Allow this command?", "approval-kind-command")
		};

		panel = panel.child(
			gpui::div()
				.debug_selector(move || selector.into())
				.text_size(typography::text_size(13.))
				.font_weight(FontWeight::SEMIBOLD)
				.child(heading),
		);

		if let Some(reason) = value["reason"].as_str() {
			panel = panel.child(agent_surface::selectable_prose(
				"approval-reason".into(),
				self.request_summary(reason.to_owned()),
			));
		}
		if let Some(command) = value["command"].as_str() {
			panel = panel.child(
				gpui::div()
					.w_full()
					.min_w_0()
					.rounded_md()
					.bg(ui_theme::rgba(PANEL_HEADER_TINT))
					.border_1()
					.border_color(ui_theme::rgba(PANEL_DIVIDER))
					.px_2()
					.py_1p5()
					.font_family(typography::code_family())
					.text_size(typography::code_size(11.5))
					.child(agent_surface::selectable_prose(
						"approval-command".into(),
						self.request_summary(command.into()),
					)),
			);
		}

		let mut context = Vec::new();

		for (key, label) in
			[("cwd", "Directory"), ("grantRoot", "Access root"), ("environmentId", "Environment")]
		{
			if key == "environmentId"
				&& !matches!(
					method,
					"item/permissions/requestApproval" | "item/commandExecution/requestApproval"
				) {
				continue;
			}

			if let Some(text) = value[key].as_str().filter(|text| !text.is_empty()) {
				context.push(
					gpui::div()
						.flex()
						.gap_1p5()
						.items_center()
						.when(key == "environmentId", |d| {
							d.debug_selector(|| "approval-executor-environment".into())
						})
						.text_size(typography::text_size(11.))
						.child(agent_surface::muted(label))
						.child(agent_surface::selectable_prose(
							format!("approval-{key}"),
							self.request_summary(text.into()),
						)),
				);
			}
		}

		if !context.is_empty() {
			panel =
				panel.child(gpui::div().flex().flex_wrap().gap_x_4().gap_y_1().children(context));
		}
		if method == "item/fileChange/requestApproval" {
			panel = self.file_approval_details(panel, value);
		}

		panel
	}

	fn approval_request_panel(
		&self,
		mut panel: Div,
		method: &str,
		request_json: &str,
		value: &Value,
		cx: &mut Context<Self>,
	) -> Div {
		panel = self.approval_description(panel, method, value);

		let mut actions = gpui::div().flex().flex_wrap().items_center().gap_2();

		if method == "item/permissions/requestApproval" {
			panel = panel.child(
				gpui::div()
					.text_size(typography::text_size(12.0))
					.child(self.request_summary(readable_value(&value["permissions"]))),
			);
			actions = actions.child(self.request_choice(
				"decline",
				"Decline",
				serde_json::json!({"permissions":{},"scope":"turn"}),
				cx,
			));
			actions = actions.child(self.request_choice(
				"allow",
				"Allow for this turn",
				serde_json::json!({"permissions":value["permissions"],"scope":"turn"}),
				cx,
			));
			panel = panel.child(actions);
		} else {
			let decisions = if method == "item/fileChange/requestApproval" {
				vec!["decline".into(), "accept".into()]
			} else {
				agent_surface::offered_decisions(method, request_json)
			};

			for decision in decisions {
				let label = match decision.as_str() {
					"accept" => "Allow once",
					"acceptForSession" => "Allow for this session",
					"decline" => "Decline",
					"cancel" => "Stop this turn",
					_ => continue,
				};

				actions = actions.child(self.request_choice(
					&decision,
					label,
					serde_json::json!({"decision":decision}),
					cx,
				));
			}

			panel = panel.child(actions);

			for (index, decision) in value["availableDecisions"]
				.as_array()
				.into_iter()
				.flatten()
				.filter(|decision| decision.is_object())
				.enumerate()
			{
				let Some((label, scope)) = rule_option(decision) else { continue };
				let rule = gpui::div()
					.flex()
					.flex_wrap()
					.items_center()
					.gap_2()
					.pt_2()
					.border_t_1()
					.border_color(ui_theme::rgba(PANEL_DIVIDER))
					.child(agent_surface::muted("Future requests"))
					.child(
						gpui::div()
							.flex_1()
							.min_w(gpui::px(100.))
							.font_family(typography::code_family())
							.text_size(typography::code_size(11.5))
							.child(agent_surface::selectable_prose(
								format!("approval-rule-{index}"),
								self.request_summary(scope),
							)),
					)
					.child(self.request_choice(
						&format!("policy-{index}"),
						label,
						serde_json::json!({"decision":decision}),
						cx,
					));

				panel = panel.child(rule);
			}
		}

		panel
	}

	fn snooze_question_timeout(&mut self) {
		if let Some(AgentRequestResult::Available { event_id, .. }) = &self.request
			&& let Some(timer) = self.question_timers.get_mut(event_id)
		{
			timer.disabled = true;
		}
	}

	pub(super) fn tick_question_timeout(&mut self, cx: &mut Context<Self>) {
		if self.sending
			|| self.uncertain
			|| self.state != LoadState::Ready
			|| self.profile.is_none()
		{
			return;
		}

		let Some(AgentRequestResult::Available { event_id, work_id, method, .. }) = &self.request
		else {
			return;
		};

		if method != "item/tool/requestUserInput"
			|| self.selected.as_ref() != Some(work_id)
			|| !self.snapshot.as_ref().is_some_and(|snapshot| {
				snapshot
					.pending_events
					.iter()
					.any(|event| event.id == *event_id && &event.work_item_id == work_id)
					&& snapshot.work_items.iter().any(|work| {
						&work.id == work_id
							&& work.dispatch_state == AgentDispatchStateDto::Running
							&& work.active_turn_id.is_some()
					})
			}) {
			return;
		}
		if self.question_inputs.values().any(|input| !input.read(cx).content().is_empty()) {
			self.snooze_question_timeout();

			return;
		}
		if self
			.question_timers
			.get_mut(event_id)
			.is_some_and(|timer| timer.claim_expired(std::time::Instant::now()))
		{
			self.respond(serde_json::json!({"answers":{}}).to_string(), cx);
		}
	}

	fn submit_answers(&mut self, cx: &mut Context<Self>) {
		self.snooze_question_timeout();

		let mut answers = Map::new();

		for (id, input) in &self.question_inputs {
			let text = input.read(cx).content().trim();

			if text.is_empty() {
				self.feedback = Feedback::warning("Answer each question before sending.");

				cx.notify();

				return;
			}

			answers.insert(id.clone(), serde_json::json!({"answers":[text]}));
		}

		if !answers.is_empty() {
			self.respond(serde_json::json!({"answers":answers}).to_string(), cx);
		}
	}

	pub(super) fn sync_request(&mut self, cx: &mut Context<Self>) {
		if self.request_task.is_some() {
			return;
		}

		if let Some(AgentRequestResult::Available { event_id, work_id, .. }) = &self.request
			&& self.selected.as_ref() == Some(work_id)
			&& self.snapshot.as_ref().is_some_and(|snapshot| {
				snapshot.pending_events.iter().any(|event| event.id == *event_id)
			}) {
			return;
		}

		let event = self
			.snapshot
			.as_ref()
			.and_then(|snapshot| {
				snapshot.pending_events.iter().find(|event| {
					Some(&event.work_item_id) == self.selected.as_ref()
						&& event.event_kind.ends_with("_pending")
				})
			})
			.map(|event| event.id);

		match event {
			Some(id) if !matches!(&self.request,Some(AgentRequestResult::Available {event_id,..}) if *event_id==id) =>
				self.load_request(id, cx),
			None => {
				self.request = None;

				self.question_inputs.clear();
			},
			_ => {},
		}
	}

	fn question_form(&self, question: &Value, cx: &mut Context<Self>) -> AnyElement {
		let id = question["id"].as_str().unwrap_or_default();
		let mut row = gpui::div().flex().flex_col().gap_2().child(agent_surface::selectable_prose(
			format!("request-question-{id}"),
			question["question"].as_str().unwrap_or_default().to_owned(),
		));
		let Some(input) = self.question_inputs.get(id) else {
			return row.into_any_element();
		};

		for (index, option) in question["options"].as_array().into_iter().flatten().enumerate() {
			let Some(label) = option["label"].as_str() else {
				continue;
			};
			let input = input.clone();
			let label = label.to_owned();
			let selected = input.read(cx).content() == label;
			let answer = label.clone();
			let selector = format!("question-{id}-{index}");

			row = row.child(
				gpui::div()
					.id(SharedString::from(format!("question-{id}-{index}")))
					.debug_selector(move || selector)
					.role(Role::Button)
					.tab_index(0)
					.aria_label(label.clone())
					.p_2()
					.rounded(gpui::px(6.0))
					.bg(ui_theme::rgba(if selected { 0xffffff18 } else { 0xffffff06 }))
					.cursor_pointer()
					.on_click(cx.listener(move |_, _, _, cx| {
						input.update(cx, |input, cx| input.set_content(&answer, cx));
						cx.notify();
					}))
					.child(label)
					// An option has one hit target. Selectable text inside it
					// would consume the click before the option can be chosen.
					.child(
						gpui::div()
							.text_size(typography::text_size(BODY_SIZE))
							.line_height(typography::text_size(BODY_LINE_HEIGHT))
							.child(option["description"].as_str().unwrap_or_default().to_owned()),
					)
					.smooth(),
			);
		}

		row.child(gpui::div().h(gpui::px(36.0)).child(input.clone())).into_any_element()
	}

	fn request_choice(
		&self,
		id: &str,
		label: &'static str,
		response: Value,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let event = match &self.request {
			Some(AgentRequestResult::Available { event_id, .. }) => *event_id,
			_ => 0,
		};
		let generation = self.generation;
		let revision = self.request_reader.revision;
		let response = response.to_string();
		let selector = format!("request-{id}");
		let button = if matches!(id, "accept" | "allow") {
			ui_theme::settings_primary_button(selector.clone(), label)
		} else {
			ui_theme::settings_button(selector.clone(), label)
		};

		button
			.on_click(cx.listener(move |s, _, _, cx| {
				if s.generation == generation && s.request_reader.revision == revision
					&& matches!(&s.request, Some(AgentRequestResult::Available { event_id, .. }) if *event_id == event) {
					s.respond(response.clone(), cx);
				}
			}))
			.smooth()
			.into_any_element()
	}
}

pub(super) fn parameter_label(s: &str) -> String {
	if s.contains(' ') {
		return s.into();
	}

	let mut text = String::new();
	let mut lower = false;

	for ch in s.chars() {
		if ch == '_' || ch == '-' {
			text.push(' ');

			lower = false;

			continue;
		}
		if lower && ch.is_uppercase() {
			text.push(' ');
		}
		if text.is_empty() {
			text.extend(ch.to_uppercase());
		} else {
			text.push(ch);
		}

		lower = ch.is_lowercase();
	}

	text.split_whitespace()
		.map(|w| if w.eq_ignore_ascii_case("id") { "ID" } else { w })
		.collect::<Vec<_>>()
		.join(" ")
}

/// Present provider values as labeled lines. Keep nested entries and their order intact.
pub(super) fn readable_value(value: &Value) -> String {
	match value {
		Value::String(s) => s.clone(),
		Value::Null => "None".into(),
		Value::Object(fields) if fields.is_empty() => "No fields".into(),
		Value::Array(items) if items.is_empty() => "No items".into(),
		Value::Object(fields) => fields
			.iter()
			.map(|(key, value)| {
				let name = parameter_label(key);
				let text = readable_value(value);

				if value.is_object() || value.is_array() {
					format!("{name}\n  {}", text.replace('\n', "\n  "))
				} else {
					format!("{name}  {text}")
				}
			})
			.collect::<Vec<_>>()
			.join("\n"),
		Value::Array(items) => items
			.iter()
			.map(|v| format!("• {}", readable_value(v).replace('\n', "\n  ")))
			.collect::<Vec<_>>()
			.join("\n"),
		_ => value.to_string(),
	}
}

fn rule_option(decision: &Value) -> Option<(&'static str, String)> {
	if let Some(rule) = decision.get("acceptWithExecpolicyAmendment") {
		let args = rule["execpolicy_amendment"].as_array()?;
		let tokens = args
			.iter()
			.map(|v| {
				let arg = v.as_str()?;

				Some(
					if !arg.is_empty()
						&& arg
							.bytes()
							.all(|b| b.is_ascii_alphanumeric() || b"-_./+:=@".contains(&b))
					{
						arg.to_owned()
					} else {
						serde_json::to_string(arg).ok()?
					},
				)
			})
			.collect::<Option<Vec<_>>>()?;

		if tokens.is_empty() {
			return None;
		}

		return Some((
			"Allow and save rule",
			format!("Commands starting with {}", tokens.join(" ")),
		));
	}

	let rule = decision.pointer("/applyNetworkPolicyAmendment/network_policy_amendment")?;
	let host = rule["host"].as_str()?;

	match rule["action"].as_str()? {
		"allow" => Some(("Save allow rule", format!("Allow connections to {host}"))),
		"deny" => Some(("Save deny rule", format!("Deny connections to {host}"))),
		_ => None,
	}
}

#[cfg(test)]
mod timing_tests {
	use std::{
		thread,
		time::{Duration, Instant},
	};

	#[cfg(test)]
	#[cfg(not(test))]
	use gpui::AppContext as _;
	#[cfg(test)]
	#[cfg(not(test))]
	use gpui::px;

	use crate::{
		shell::agent_surface::requests::{self, AgentRequestResult, AgentSurface, QuestionTimer},
		ui_frame,
	};
	use decodex_protocol::AgentPendingEventDto;

	#[test]
	fn rule_labels_keep_the_exact_offered_scope_readable() {
		let rule = |args: serde_json::Value| serde_json::json!({"acceptWithExecpolicyAmendment":{"execpolicy_amendment":args}});

		assert_eq!(
			requests::rule_option(&rule(serde_json::json!(["docker", "ps"]))),
			Some(("Allow and save rule", "Commands starting with docker ps".into()))
		);
		assert_eq!(
			requests::rule_option(&rule(serde_json::json!(["tool", "two words", ""]))),
			Some(("Allow and save rule", r#"Commands starting with tool "two words" """#.into()))
		);
		assert!(requests::rule_option(&rule(serde_json::json!([]))).is_none());

		let deny = serde_json::json!({"applyNetworkPolicyAmendment":{"network_policy_amendment":{"action":"deny","host":"example.org"}}});

		assert_eq!(
			requests::rule_option(&deny),
			Some(("Save deny rule", "Deny connections to example.org".into()))
		);
	}

	#[test]
	fn nonblocking_timeout_has_grace_countdown_and_single_empty_response_claim() {
		let start = Instant::now();
		let mut timer = QuestionTimer::new(
			&serde_json::json!({"isBlocking":false,"autoResolutionMs":1}),
			start,
		);

		assert_eq!(timer.remaining(start + Duration::from_secs(59)), None);
		assert_eq!(timer.remaining(start + Duration::from_secs(60)), Some(60));
		assert_eq!(timer.remaining(start + Duration::from_secs(119)), Some(1));
		assert!(!timer.claim_expired(start + Duration::from_secs(119)));
		assert!(timer.claim_expired(start + Duration::from_secs(120)));
		assert!(!timer.claim_expired(start + Duration::from_secs(121)));
	}

	#[test]
	fn blocking_missing_malformed_and_snoozed_requests_do_not_auto_resolve() {
		let start = Instant::now();

		for value in [
			serde_json::json!({}),
			serde_json::json!({"isBlocking":true}),
			serde_json::json!({"isBlocking":"false"}),
			serde_json::json!({"autoResolutionMs":1}),
		] {
			assert!(
				!QuestionTimer::new(&value, start).claim_expired(start + Duration::from_secs(500))
			);
		}

		let mut timer = QuestionTimer::new(&serde_json::json!({"isBlocking":false}), start);

		timer.disabled = true;

		assert!(!timer.claim_expired(start + Duration::from_secs(500)));
	}
	#[gpui::test]
	fn file_approval_scroll_does_not_move_or_pause_the_transcript(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		visual.simulate_resize(gpui::size(gpui::px(1_180.), gpui::px(1_600.)));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);

			s.workspace.graph_visible = false;

			let work = s.selected.clone().unwrap();

			s.snapshot.as_mut().unwrap().pending_events = vec![AgentPendingEventDto {
				id: 906,
				source_event_id: "patch-scroll".into(),
				work_item_id: work.clone(),
				event_kind: "permission_pending".into(),
				created_at_micros: 1,
				delivery_claimed: false,
			}];

			let request = AgentRequestResult::Available {
				event_id: 906, work_id: work.clone(), method: "item/fileChange/requestApproval".into(),
				request_json: decodex_protocol::AgentRequestText::new(
					serde_json::json!({"changeDetails": "A complete review finding.\n".repeat(120)}).to_string()
				).unwrap(),
			};

			s.prepare_question_inputs(&request, cx);

			s.request = Some(request);

			s.timeline.follow_paused.remove(&work);

			s.timeline.latest_follow_work = Some(work);
		});

		visual.update(crate::ui_frame::draw_current_frame);

		thread::sleep(Duration::from_millis(240));

		visual.update(crate::ui_frame::draw_current_frame);
		visual.update(crate::ui_frame::draw_current_frame);

		let reader = visual.debug_bounds("file-approval-details").unwrap();
		let scroll = surface.read_with(visual, |s, _| s.timeline.scroll["agent"].clone());
		let before = visual
			.debug_bounds("file-approval-content")
			.unwrap_or_else(|| {
				panic!(
					"patch content missing: reader {reader:?}, viewport {:?}, offset {:?}",
					scroll.bounds(),
					scroll.offset()
				)
			})
			.top();
		let outer = scroll.offset();

		for delta in [-80., -10_000., -80., 10_000., 80.] {
			visual.simulate_event(gpui::ScrollEvent {
				position: reader.center(),
				delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(delta))),
				..Default::default()
			});
			visual.update(crate::ui_frame::draw_current_frame);

			assert_eq!(scroll.offset(), outer, "patch scrolling must not move its parent");

			surface.read_with(visual, |s, _| {
				assert!(!s.timeline.follow_paused.contains("agent"));
				assert_eq!(s.timeline.latest_follow_work.as_deref(), Some("agent"));
			});

			if delta == -80. {
				assert!(visual.debug_bounds("file-approval-content").unwrap().top() < before);
			}
		}
	}

	#[gpui::test]
	fn large_request_reader_navigates_and_rejects_stale_sections(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx); s.workspace.graph_visible = false;

			let work = s.selected.clone().unwrap();

			s.snapshot.as_mut().unwrap().pending_events = vec![decodex_protocol::AgentPendingEventDto { id:902, source_event_id:"large".into(),work_item_id:work.clone(),event_kind:"permission_pending".into(),created_at_micros:1,delivery_claimed:false }];

			let request = AgentRequestResult::Available { event_id:902,work_id:work,method:"item/commandExecution/requestApproval".into(),request_json:decodex_protocol::AgentRequestText::new(serde_json::json!({"command":"echo 界🙂".repeat(2_000),"availableDecisions":["accept","decline"]}).to_string()).unwrap() };

			s.prepare_question_inputs(&request,cx); s.request = Some(request);
		});

		visual.update(|window, cx| {
			window.resize(gpui::size(gpui::px(1_180.), gpui::px(1_200.)));
			window.draw(cx).clear(cx);
		});

		// Let the fixture's dock-close animation settle before choosing a
		// scroll offset and clicking the request pagination control.
		thread::sleep(std::time::Duration::from_millis(240));

		visual.update(crate::ui_frame::draw_current_frame);
		surface.update(visual, |s, cx| {
			s.timeline.scroll.get(s.selected.as_ref().unwrap()).unwrap().scroll_to_bottom();
			cx.notify();
		});
		visual.update(crate::ui_frame::draw_current_frame);

		let next = visual.debug_bounds("large-request-next").expect("next section");

		visual.simulate_click(next.center(), gpui::Modifiers::default());
		surface.read_with(visual, |s, _| {
			assert!(s.request_reader.offset > 0);
			assert!(s.submission.command.is_none());
		});
		visual.update(crate::ui_frame::draw_current_frame);

		let first_offset = surface.read_with(visual, |s, _| s.request_reader.offset);

		visual.simulate_keystrokes("space");
		surface.read_with(visual, |s, _| {
			assert!(
				s.request_reader.offset > first_offset,
				"Space advances the focused section control"
			)
		});
		visual.update(crate::ui_frame::draw_current_frame);

		let previous = visual.debug_bounds("large-request-previous").expect("previous section");

		visual.simulate_click(previous.center(), gpui::Modifiers::default());

		surface.update(visual, |s, cx| {
			assert_eq!(s.request_reader.offset, first_offset);

			let revision = s.request_reader.revision;
			let request = s.request.clone().unwrap();

			s.prepare_question_inputs(&request, cx);
			s.request_reader.navigate(902, revision, 0, 8_192);

			assert_eq!(
				s.request_reader.offset, 0,
				"a control from the previous request rendering cannot move the new reader"
			);
			assert!(s.submission.command.is_none());
		});
	}

	#[gpui::test]
	fn large_permission_grant_reaches_dispatch_without_copying_reply(
		cx: &mut gpui::TestAppContext,
	) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);

			s.workspace.graph_visible = false;

			let work = s.selected.clone().unwrap();

			s.snapshot.as_mut().unwrap().pending_events =
				vec![decodex_protocol::AgentPendingEventDto {
					id: 904,
					source_event_id: "large-permissions".into(),
					work_item_id: work.clone(),
					event_kind: "permission_pending".into(),
					created_at_micros: 1,
					delivery_claimed: false,
				}];

			let request = AgentRequestResult::Available {
				event_id: 904,
				work_id: work,
				method: "item/permissions/requestApproval".into(),
				request_json: decodex_protocol::AgentRequestText::new(
					serde_json::json!({"permissions":{"fileSystem":{"write":["/tmp/界".repeat(10_000)]}}})
						.to_string(),
				)
				.unwrap(),
			};

			s.prepare_question_inputs(&request, cx);

			s.request = Some(request);
		});

		for _ in 0..32 {
			visual.update(|window, cx| {
				window.resize(gpui::size(gpui::px(1_180.), gpui::px(1_200.)));
				window.draw(cx).clear(cx);
			});
			surface.update(visual, |s, cx| {
				s.timeline.scroll.get(s.selected.as_ref().unwrap()).unwrap().scroll_to_bottom();
				cx.notify();
			});
			visual.update(crate::ui_frame::draw_current_frame);

			if visual.debug_bounds("request-allow").is_some() {
				surface.update(visual, |s, cx| {
					s.timeline.scroll.get(s.selected.as_ref().unwrap()).unwrap().scroll_to_bottom();
					cx.notify();
				});
				visual.update(crate::ui_frame::draw_current_frame);

				let allow = visual.debug_bounds("request-allow").unwrap();

				visual.simulate_click(allow.center(), gpui::Modifiers::default());
				surface.read_with(visual, |s, _| {
					assert_eq!(
						s.feedback.message, "No service profile is configured.",
						"must reach dispatch, not reject the full grant as oversized"
					);
				});

				return;
			}

			let next =
				visual.debug_bounds("large-request-next").expect("complete permission detail");

			visual.simulate_click(next.center(), gpui::Modifiers::default());
		}

		panic!("permission approval did not become available");
	}

	#[gpui::test]
	fn question_option_interaction_snoozes_only_its_request(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| requests::AgentSurface::new(cx));

		surface.update(visual, |s, cx| {
            s.apply_result(Ok(requests::AgentSnapshotResult::Available(requests::AgentSnapshotDto {
		agents: Default::default(),
		assistant: Default::default(),
		guardian: Default::default(),
		portfolio: Default::default(),
                archived_work_ids: Default::default(),
                side_chat_sources: Default::default(),
                agent_slots: Default::default(),
                conversation_titles: Default::default(),
                assignment_previews: Default::default(),
                context_references: vec![],
connection_initializing: false,
                runtime_source: None,
                projects: vec![], dependencies: vec![],
                work_items: vec![requests::AgentWorkItemDto {
                    id:"root".into(), parent_goal_id:None, kind:requests::AgentWorkKindDto::Goal,
                    title:"Agent".into(),codex_thread_id:Some("thread".into()),active_turn_id:Some("turn".into()),
                    dispatch_state:requests::AgentDispatchStateDto::Running,status:requests::AgentWorkStatusDto::Open,
                    next_check_at_micros:None,created_at_micros:1,updated_at_micros:1
                }],
                pending_events:vec![requests::AgentPendingEventDto { id:7, source_event_id:"question".into(), work_item_id:"root".into(),event_kind:"user_input_pending".into(),created_at_micros:1,delivery_claimed:false }]
            })));

            let request=requests::AgentRequestResult::Available {event_id:7,work_id:"root".into(),method:"item/tool/requestUserInput".into(),request_json:decodex_protocol::AgentRequestText::new(serde_json::json!({"isBlocking":false,"questions":[{"id":"format","question":"Which format?","options":[{"label":"PDF","description":"Document"}]}]}).to_string()).unwrap()};

            s.prepare_question_inputs(&request,cx);

            s.question_timers.get_mut(&7).unwrap().started = Instant::now() - requests::Duration::from_secs(61);

            s.question_timers.insert(8, requests::QuestionTimer::new(&serde_json::json!({"isBlocking":false}),Instant::now()));

            s.request=Some(request);
        });

		visual.update(|window, cx| {
			window.resize(gpui::size(gpui::px(1_180.0), gpui::px(1_200.0)));

			ui_frame::draw_frame(window, cx);
		});

		for _ in 0..20 {
			thread::sleep(std::time::Duration::from_millis(16));

			visual.update(crate::ui_frame::draw_frame);
		}

		let bounds = visual.debug_bounds("question-format-0").expect("visible option");

		surface.read_with(visual, |s, cx| {
			assert!(s.question_inputs["format"].read(cx).content().is_empty());
			assert!(!s.question_timers[&7].disabled);
		});
		visual.simulate_mouse_down(bounds.center(), gpui::MouseButton::Left, Default::default());
		visual.update(crate::ui_frame::draw_frame);

		assert_eq!(visual.debug_bounds("question-format-0"), Some(bounds));

		visual.simulate_mouse_up(bounds.center(), gpui::MouseButton::Left, Default::default());

		surface.update(visual, |s, cx| {
			assert!(s.question_timers[&7].disabled);
			assert!(!s.question_timers[&8].disabled);
			assert_eq!(s.question_inputs["format"].read(cx).content(), "PDF");

			let request = s.request.clone().unwrap();

			s.prepare_question_inputs(&request, cx);

			assert!(s.question_timers[&7].disabled, "reloading must not rearm the same event");

			// JSON escaping exceeds the wire limit even though the editable answer fits.
			let answer = "\"".repeat(9_000);

			s.question_inputs["format"].update(cx, |input, cx| input.set_content(&answer, cx));
			s.submit_answers(cx);

			assert!(s.feedback.starts_with("Response exceeds"));
			assert_eq!(s.question_inputs["format"].read(cx).content(), answer);
			assert!(s.submission.command.is_none() && !s.sending);
			assert_eq!(s.request, Some(request));

			s.question_inputs["format"].update(cx, |input, cx| input.set_content("PDF", cx));
			s.submit_answers(cx);

			assert_eq!(s.feedback.message, "No service profile is configured.");
			assert_eq!(s.question_inputs["format"].read(cx).content(), "PDF");
		});
	}
	#[gpui::test]
	fn approval_panels_show_only_the_native_executor(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		for method in ["item/permissions/requestApproval", "item/commandExecution/requestApproval"]
		{
			for (environment, cwd) in [
				(Some("remote/工作"), r"C:\工作\repo"),
				(None, "/workspace"),
				(Some(""), r"\\server\share\repo"),
			] {
				surface.update(visual, |s, cx| {
				s.visual_workspace_fixture(cx);

				s.workspace.graph_visible = false;

				let work = s.selected.clone().unwrap();

				s.snapshot.as_mut().unwrap().pending_events = vec![decodex_protocol::AgentPendingEventDto {
					id:902, source_event_id:"executor-request".into(), work_item_id:work.clone(), event_kind:"permission_pending".into(), created_at_micros:1, delivery_claimed:false,
				}];
				s.request = Some(AgentRequestResult::Available {
					event_id:902, work_id:work, method:method.into(),
					request_json:decodex_protocol::AgentRequestText::new(serde_json::json!({"environmentId":environment,"cwd":cwd,"permissions":{"network":{"enabled":true}}}).to_string()).unwrap(),
				});

				cx.notify();
			});

				visual.update(|window, cx| {
					window.resize(gpui::size(gpui::px(1_180.), gpui::px(1_200.)));
					window.draw(cx).clear(cx);
				});

				assert!(
					visual
						.debug_bounds(if method == "item/permissions/requestApproval" {
							"approval-kind-permissions"
						} else {
							"approval-kind-command"
						})
						.is_some()
				);
				assert_eq!(
					visual.debug_bounds("approval-executor-environment").is_some(),
					environment.is_some_and(|id| !id.is_empty())
				);
			}
		}
	}
	#[gpui::test]
	fn terminal_input_approval_is_distinct_from_new_and_legacy_commands(
		cx: &mut gpui::TestAppContext,
	) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		for kind in [Some("writeStdin"), Some("command"), None] {
			surface.update(visual, |s, cx| {
				s.visual_workspace_fixture(cx);

				s.workspace.graph_visible = false;

				let work = s.selected.clone().unwrap();

				s.snapshot.as_mut().unwrap().pending_events = vec![decodex_protocol::AgentPendingEventDto {
					id: 901, source_event_id: "stdin-request".into(), work_item_id: work.clone(),
					event_kind: "permission_pending".into(), created_at_micros: 1, delivery_claimed: false,
				}];

				let mut value = serde_json::json!({"command":"confirm\n", "cwd":"/workspace", "availableDecisions":["accept","decline"]});

				if let Some(kind) = kind { value["kind"] = serde_json::json!(kind); }

				s.request = Some(AgentRequestResult::Available {
					event_id: 901, work_id: work, method: "item/commandExecution/requestApproval".into(),
					request_json: decodex_protocol::AgentRequestText::new(value.to_string()).unwrap(),
				});

				cx.notify();
			});

			visual.update(|window, cx| {
				window.resize(gpui::size(gpui::px(1_180.), gpui::px(1_200.)));
				window.draw(cx).clear(cx);
			});

			assert_eq!(
				visual.debug_bounds("approval-kind-write-stdin").is_some(),
				kind == Some("writeStdin")
			);
			assert_eq!(
				visual.debug_bounds("approval-kind-command").is_some(),
				kind != Some("writeStdin")
			);
		}
	}
}
