//! Display only pending native requests for the selected conversation.
mod approvals;
mod forms;
mod history;
mod recovery;
mod reviews;
mod timeout;

pub(crate) use self::{
	history::{Answer, Question, pending_question, question, reconcile_answers},
	recovery::recovery,
};
pub(crate) use timeout::Timers;

use std::{rc::Rc, time::Duration};

use nsh_base::ButtonElement;
use nsh_core::prelude::{
	self, Accessible, ComponentBuilder, FluentBuilder, FontWeight, Input, IntoElement,
	ParentElement, Signal, Styled, Text, View,
};
use serde_json::Value;

use crate::{Client, attention, client::ActionResult, islands::status, motion, settings};
use decodex_protocol::{
	AgentActionDto, AgentPendingEventDto, AgentRequestResult, AgentRequestedDecision,
	ClientProfile, EntityId, HistoryText, MAX_HISTORY_INLINE_BYTES,
};

const COMMAND: &str = "item/commandExecution/requestApproval";
const FILE: &str = "item/fileChange/requestApproval";
const PERMISSIONS: &str = "item/permissions/requestApproval";
const QUESTION: &str = "item/tool/requestUserInput";
const MCP: &str = "mcpServer/elicitation/request";

#[derive(Clone, PartialEq)]
pub(crate) struct Pending {
	event: AgentPendingEventDto,
	profile: ClientProfile,
	source: Option<EntityId>,
	thread: Option<String>,
	turn: Option<String>,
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
						if let ActionResult::Accepted(chat) = result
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

	let (event, _) = attention::first(&snapshot, &selected)?;

	Some(Pending {
		event: event.clone(),
		profile: client.profile.get()?,
		source: snapshot.runtime_source.clone(),
		thread: work.codex_thread_id.clone(),
		turn: work.active_turn_id.clone(),
	})
}

pub(crate) fn panel(client: Client) -> impl IntoElement {
	// A change elsewhere in the snapshot must not reset a draft or start another read.
	let pending = prelude::computed(move || selected_request(client));
	let question = prelude::computed(move || history::question(client));

	timeout::prune(client);
	prelude::effect(move || {
		if client.confirmed_request.get().is_some() {
			prelude::set_timeout(Duration::from_secs(4), move || {
				client.confirmed_request.set(None);
			});
		}
	});

	prelude::effect(move || {
		if let Some(current) = pending.get() {
			client.confirmed_request.set(None);

			refresh(client, current.event.id);
		}
	});

	prelude::when(
		move || pending.get().is_none() && question.get().is_none(),
		move || {
			prelude::view()
				.child(reviews::panel(client))
				.child(prelude::dynamic(move || {
					prelude::view().when_some(client.confirmed_request.get(), |v, (_, message)| {
						v.child(note(message).mx(prelude::px(16.)).mb(prelude::px(6.)))
					})
				}))
				.child(recovery::paused(client))
		},
	)
}

pub(crate) fn interaction(client: Client, target: Pending) -> View {
	let event = target.event.id;
	let Some((_, details)) = client.request.get().filter(|(id, _)| *id == event) else {
		return prelude::view().child(note("Loading the request…"));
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
	let sent = prelude::signal(false);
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

	panel.child(prelude::when(
		move || sent.get() && !client.busy.get(),
		move || {
			row()
				.child(note("Check that this request is still open before replying again."))
				.child(control("Check request", move || refresh(client, event)))
		},
	))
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

fn refresh(client: Client, event: i64) {
	client.request.set(None);
	client.request(event);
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

	if json.len() > MAX_HISTORY_INLINE_BYTES
		&& let Some(decision) = AgentRequestedDecision::matching_response(method, params, &value)
	{
		return Ok(AgentActionDto::RespondWithRequestedDecision { work_id, event_id, decision });
	}

	let response_json = HistoryText::new(json)
		.map_err(|_| "The reply is too long. Shorten the answers and try again.")?;

	Ok(AgentActionDto::Respond { work_id, event_id, response_json })
}

fn row() -> View {
	prelude::view().flex_row().flex_wrap().items_center().gap(prelude::px(6.))
}

fn surface(content: impl IntoElement) -> View {
	frame(
		motion::scroll()
			.max_h(prelude::px(280.))
			.child(prelude::view().p(prelude::px(12.)).child(content)),
	)
}

fn request_surface(body: View, actions: View) -> View {
	prelude::view()
		.gap(prelude::px(8.))
		.child(motion::scroll().max_h(prelude::px(212.)).child(body))
		.child(actions.flex_none())
}

fn frame(content: impl IntoElement) -> View {
	prelude::view()
		.mx(prelude::px(14.))
		.mb(prelude::px(6.))
		.min_h(prelude::px(0.))
		.rounded(prelude::px(14.))
		.bg(|| prelude::rgba(settings::tint()))
		.child(content)
}

fn copy(value: impl Into<String>) -> Text {
	prelude::text(value.into())
		.text_size(prelude::px(13.))
		.line_height(prelude::px(19.))
		.text_color(|| prelude::rgb(settings::ink()))
}

fn heading(value: impl Into<String>) -> Text {
	copy(value).font_weight(FontWeight::SEMIBOLD)
}

fn note(value: impl Into<String>) -> Text {
	copy(value).text_size(prelude::px(12.)).text_color(|| prelude::rgb(settings::muted()))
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

	nsh_base::button()
		.accessibility_label(label.clone())
		.cursor_pointer()
		.rounded(prelude::px(15.))
		.min_h(prelude::px(30.))
		.px(prelude::px(12.))
		.py(prelude::px(4.))
		.justify_center()
		.items_center()
		.bg(
			move || {
				if primary {
					prelude::rgb(settings::ink())
				} else {
					prelude::rgba(settings::tint())
				}
			},
		)
		.hover(move |s| {
			s.bg(move || {
				if primary {
					prelude::rgb(settings::palette().text_body)
				} else {
					prelude::rgba(settings::palette().pressed_fill())
				}
			})
		})
		.border_1()
		.border_color(prelude::rgba(0))
		.focus_visible(|s| s.border_color(|| prelude::rgb(settings::accent())))
		.active(|s| s.opacity(0.75))
		.disabled_style(|s| s.opacity(0.5))
		.on_press(press)
		.child(copy(label).text_size(prelude::px(12.5)).font_weight(FontWeight::MEDIUM).text_color(
			move || prelude::rgb(if primary { settings::canvas() } else { settings::ink() }),
		))
}

fn field(title: &str, answer: Signal<String>, secret: bool) -> Input {
	nsh_base::input()
		.label(title.to_owned())
		.placeholder("Your answer")
		.masked(secret)
		.value(move || answer.get())
		.on_change(move |v: &str| {
			status::writing();

			answer.set(v.to_owned())
		})
		.h(prelude::px(32.))
		.px(prelude::px(8.))
		.text_size(prelude::px(13.))
		.text_color(|| prelude::rgb(settings::ink()))
		.rounded(prelude::px(7.))
		.bg(prelude::rgba(settings::tint()))
}

#[cfg(test)] mod tests;
