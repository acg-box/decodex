//! Display only pending native requests for the selected conversation.
mod approvals;
mod forms;
mod history;
pub(crate) use history::{
	Answer, Question, pending_question, reconcile_answers, selected as question,
};
mod recovery;
mod reviews;
pub(crate) use recovery::recovery;
#[cfg(test)] mod tests;
mod timeout;

use std::rc::Rc;

use crate::motion::scroll;
use decodex_protocol::{
	AgentActionDto, AgentPendingEventDto, AgentRequestResult, AgentRequestedDecision,
	ClientProfile, EntityId, HistoryText,
};
use nsh_base::{ButtonElement, button, input};
use nsh_core::prelude::{
	Accessible, ComponentBuilder, FluentBuilder, FontWeight, Input, IntoElement, ParentElement,
	Signal, Styled, Text, View, computed, dynamic, effect, px, rgb, rgba, signal, text, view, when,
};
use serde_json::Value;

use crate::{
	Client,
	settings::{self, ink, tint},
};

const COMMAND: &str = "item/commandExecution/requestApproval";
const FILE: &str = "item/fileChange/requestApproval";
const PERMISSIONS: &str = "item/permissions/requestApproval";
const QUESTION: &str = "item/tool/requestUserInput";
const MCP: &str = "mcpServer/elicitation/request";

pub(crate) use timeout::Timers;

#[derive(Clone, PartialEq)]
pub(crate) struct Pending {
	event: AgentPendingEventDto,
	profile: ClientProfile,
	source: Option<EntityId>,
	thread: Option<String>,
	turn: Option<String>,
}

pub(crate) fn selected_request(client: Client) -> Option<Pending> {
	if !client.connected.get() {
		return None;
	}
	let selected = client.selected.get()?;
	let snapshot = client.snapshot.get()?;
	if snapshot.connection_initializing {
		return None;
	}
	let work = snapshot.work_items.iter().find(|work| work.id == selected)?;
	if snapshot.archived_work_ids.contains(&selected) {
		return None;
	}
	let (event, _) = crate::attention::first(&snapshot, &selected)?;
	Some(Pending {
		event: event.clone(),
		profile: client.profile.get()?,
		source: snapshot.runtime_source.clone(),
		thread: work.codex_thread_id.clone(),
		turn: work.active_turn_id.clone(),
	})
}

fn matches_event(event: &AgentPendingEventDto, details: &AgentRequestResult) -> bool {
	let AgentRequestResult::Available { event_id, work_id, method, .. } = details else {
		return false;
	};
	*event_id == event.id
		&& *work_id == event.work_item_id
		&& matches!(
			(event.event_kind.as_str(), method.as_str()),
			("permission_pending", COMMAND | FILE | PERMISSIONS)
				| ("user_input_pending", QUESTION)
				| ("server_request_pending", MCP)
		)
}

pub(crate) fn panel(client: Client) -> impl IntoElement {
	// A change elsewhere in the snapshot must not reset a draft or start another read.
	let pending = computed(move || selected_request(client));
	let question = computed(move || history::selected(client));
	timeout::prune(client);
	effect(move || {
		if client.confirmed_request.get().is_some() {
			nsh_core::prelude::set_timeout(std::time::Duration::from_secs(4), move || {
				client.confirmed_request.set(None);
			});
		}
	});
	effect(move || {
		if let Some(current) = pending.get() {
			client.confirmed_request.set(None);
			refresh(client, current.event.id);
		}
	});

	when(
		move || pending.get().is_none() && question.get().is_none(),
		move || {
			view()
				.child(reviews::panel(client))
				.child(dynamic(move || {
					view().when_some(client.confirmed_request.get(), |v, (_, message)| {
						v.child(note(message).mx(px(16.)).mb(px(6.)))
					})
				}))
				.child(recovery::paused(client))
		},
	)
}

pub(crate) fn interaction(client: Client, target: Pending) -> View {
	let event = target.event.id;
	let Some((_, details)) = client.request.get().filter(|(id, _)| *id == event) else {
		return view().child(note("Loading the request…"));
	};
	let retry = || {
		row()
			.child(note("Request details are unavailable."))
			.child(control("Retry", move || refresh(client, event)))
	};
	if !matches_event(&target.event, &details) {
		return retry();
	}
	let AgentRequestResult::Available { method, request_json, .. } = &*details else {
		return retry();
	};
	let Ok(params @ Value::Object(_)) = serde_json::from_str(request_json.as_str()) else {
		return retry();
	};
	let sent = signal(false);
	let form =
		Request { client, target, details: Rc::clone(&details), params: Rc::new(params), sent };
	let panel = if method == COMMAND {
		approvals::command(form)
	} else {
		let (body, actions) = match method.as_str() {
			QUESTION => forms::questions(form),
			MCP => forms::elicitation(form),
			_ => approvals::panel(&form, method),
		};
		request_surface(body, actions)
	};
	panel.child(when(
		move || sent.get() && !client.busy.get(),
		move || {
			row()
				.child(note("Check that this request is still open before replying again."))
				.child(control("Check request", move || refresh(client, event)))
		},
	))
}

fn refresh(client: Client, event: i64) {
	client.request.set(None);
	client.request(event);
}

#[derive(Clone)]
struct Request {
	client: Client,
	target: Pending,
	details: Rc<AgentRequestResult>,
	params: Rc<Value>,
	sent: Signal<bool>,
}

impl Request {
	fn current(&self) -> bool {
		!self.sent.get_untracked()
			&& !self.client.busy.get_untracked()
			&& selected_request(self.client).as_ref() == Some(&self.target)
			&& self.client.request.with_untracked(|request| {
				request.as_ref().is_some_and(|(id, details)| {
					*id == self.target.event.id && Rc::ptr_eq(details, &self.details)
				})
			})
	}

	fn reply(
		&self,
		label: &'static str,
		response: impl Fn() -> Result<Value, String> + 'static,
	) -> ButtonElement {
		self.respond(label, false, response)
	}

	fn respond(
		&self,
		label: &'static str,
		primary: bool,
		response: impl Fn() -> Result<Value, String> + 'static,
	) -> ButtonElement {
		let request = self.clone();
		let busy = self.client.busy;
		let sent = self.sent;
		styled_control(label, primary, move || {
			if !request.current() {
				return;
			}
			request.client.question_timers.with(|timers| timers.snooze(&request.target));
			let result = response().and_then(|value| {
				let message = confirmation(&value);
				answer(&request.details, &request.params, value).map(|action| (action, message))
			});
			match result {
				Ok((action, message)) => {
					request.sent.set(true);
					let client = request.client;
					let event = request.target.event.clone();
					let view = client.reading_view.get_untracked();
					client.track(action, move |result| {
						if let crate::client::ActionResult::Accepted(chat) = result
							&& chat == event.work_item_id
							&& client.reading_view.get_untracked() == view
							&& client.selected.get_untracked().as_ref() == Some(&chat)
							&& selected_request(client).is_none_or(|p| p.event.id == event.id)
						{
							client.confirmed_request.set(message.map(|text| (event.id, text)));
						}
					});
				},
				Err(message) => request.client.chat_error(message),
			}
		})
		.disabled(move || sent.get() || busy.get())
	}

	fn choice(&self, label: &'static str, response: Value) -> ButtonElement {
		self.reply(label, move || Ok(response.clone()))
	}
}

// Describe only the acknowledged response. An approval does not mean that
// the command ran, and the most recent assistant text can predate the request.
fn confirmation(value: &Value) -> Option<&'static str> {
	if value["decision"] == "cancel" {
		// The native turn reports its own interruption in the transcript.
		None
	} else if value["action"] == "cancel" {
		Some("Request cancelled.")
	} else if value["decision"] == "decline"
		|| value["action"] == "decline"
		|| value["permissions"].as_object().is_some_and(|p| p.is_empty())
	{
		Some("Request declined.")
	} else {
		Some("Response sent.")
	}
}

fn answer(
	details: &AgentRequestResult,
	params: &Value,
	value: Value,
) -> Result<AgentActionDto, String> {
	let AgentRequestResult::Available { event_id, work_id, method, .. } = details else {
		return Err("The request is no longer available.".into());
	};
	let work_id = EntityId::new(work_id.clone()).map_err(|_| "The conversation is unavailable.")?;
	let event_id = *event_id;
	if method == MCP {
		decodex_protocol::validate_mcp_response(params, &value)?;
	}
	let json = value.to_string();
	if json.len() > decodex_protocol::MAX_HISTORY_INLINE_BYTES
		&& let Some(decision) = AgentRequestedDecision::matching_response(method, params, &value)
	{
		return Ok(AgentActionDto::RespondWithRequestedDecision { work_id, event_id, decision });
	}
	let response_json = HistoryText::new(json)
		.map_err(|_| "The reply is too long. Shorten the answers and try again.")?;
	Ok(AgentActionDto::Respond { work_id, event_id, response_json })
}

fn row() -> View {
	view().flex_row().flex_wrap().items_center().gap(px(6.))
}

fn surface(content: impl IntoElement) -> View {
	frame(scroll().max_h(px(280.)).child(view().p(px(12.)).child(content)))
}

fn request_surface(body: View, actions: View) -> View {
	view().gap(px(8.)).child(scroll().max_h(px(212.)).child(body)).child(actions.flex_none())
}

fn frame(content: impl IntoElement) -> View {
	view().mx(px(14.)).mb(px(6.)).min_h(px(0.)).rounded(px(14.)).bg(|| rgba(tint())).child(content)
}

fn copy(value: impl Into<String>) -> Text {
	text(value.into()).text_size(px(13.)).line_height(px(19.)).text_color(|| rgb(ink()))
}

fn heading(value: impl Into<String>) -> Text {
	copy(value).font_weight(FontWeight::SEMIBOLD)
}

fn note(value: impl Into<String>) -> Text {
	copy(value).text_size(px(12.)).text_color(|| rgb(crate::settings::muted()))
}

fn control(label: impl Into<String>, press: impl Fn() + 'static) -> ButtonElement {
	styled_control(label, false, press)
}

fn styled_control(
	label: impl Into<String>,
	primary: bool,
	press: impl Fn() + 'static,
) -> ButtonElement {
	let label = label.into();
	button()
		.accessibility_label(label.clone())
		.cursor_pointer()
		.rounded(px(15.))
		.min_h(px(30.))
		.px(px(12.))
		.py(px(4.))
		.justify_center()
		.items_center()
		.bg(move || if primary { rgb(ink()) } else { rgba(tint()) })
		.hover(move |s| {
			s.bg(move || {
				if primary {
					rgb(settings::palette().text_body)
				} else {
					rgba(settings::palette().pressed_fill())
				}
			})
		})
		.border_1()
		.border_color(rgba(0))
		.focus_visible(|s| s.border_color(|| rgb(settings::accent())))
		.active(|s| s.opacity(0.75))
		.disabled_style(|s| s.opacity(0.5))
		.on_press(press)
		.child(
			copy(label)
				.text_size(px(12.5))
				.font_weight(FontWeight::MEDIUM)
				.text_color(move || rgb(if primary { settings::canvas() } else { ink() })),
		)
}

fn field(title: &str, answer: Signal<String>, secret: bool) -> Input {
	input()
		.label(title.to_owned())
		.placeholder("Your answer")
		.masked(secret)
		.value(move || answer.get())
		.on_change(move |v: &str| {
			crate::islands::status::writing();
			answer.set(v.to_owned())
		})
		.h(px(32.))
		.px(px(8.))
		.text_size(px(13.))
		.text_color(|| rgb(ink()))
		.rounded(px(7.))
		.bg(rgba(tint()))
}
