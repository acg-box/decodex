//! User questions and MCP elicitation. Only explicit user choices become answers.
use std::collections::BTreeMap;

use decodex_protocol::{McpFormField, mcp_form_content, mcp_request_fields, validate_mcp_response};
use nsh_core::prelude::{
	ParentElement, Signal, Styled, View, open_url, px, rgba, signal, spawn, view, when,
};
use serde_json::{Map, Value, json};
use url::Url;

use super::{Request, approvals::detail, control, field, heading, note, row};

pub(super) fn questions(request: Request) -> (View, View) {
	let mut form = view().gap(px(8.));
	let mut answers = BTreeMap::new();
	let invalid =
		|| (view().child(note("The question is incomplete. Ask the agent to try again.")), view());
	let Some(questions) = request.params["questions"].as_array().filter(|q| !q.is_empty()) else {
		return invalid();
	};

	for question in questions {
		let Some(id) = question["id"].as_str().filter(|s| !s.is_empty()) else {
			return invalid();
		};
		let Some(prompt) = question["question"].as_str().filter(|s| !s.is_empty()) else {
			return invalid();
		};
		let answer = signal(String::new());
		let secret = question["isSecret"] == true;
		if answers.insert(id.to_owned(), (answer, secret)).is_some() {
			return invalid();
		}
		form = form.child(heading(prompt));
		for option in question["options"].as_array().into_iter().flatten() {
			let Some(label) = option["label"].as_str() else { continue };
			let selected = label.to_owned();
			let response = selected.clone();
			let mut button = control(label, move || answer.set(response.clone()))
				.selected(move || answer.get() == selected)
				.selected_style(|s| s.bg(rgba(0xe49a7045)));
			if let Some(description) = option["description"].as_str().filter(|s| !s.is_empty()) {
				button = button.child(note(description));
			}
			form = form.child(button);
		}
		form = form.child(field(prompt, answer, secret));
	}
	let optional = super::timeout::nonblocking(&request.params);
	if optional {
		let inputs = answers.values().map(|(input, _)| *input).collect();
		form = form.child(super::timeout::countdown(request.clone(), inputs));
	}
	let mut actions = row().child(request.reply("Send answers", move || {
		let mut values = Map::new();
		for (id, (answer, secret)) in &answers {
			let text = answer.get_untracked();
			let text = if *secret { &text[..] } else { text.trim() };
			if text.is_empty() {
				return Err("Answer each question before sending.".into());
			}
			values.insert(id.clone(), json!({"answers":[text]}));
		}
		Ok(json!({"answers":values}))
	}));
	if optional {
		actions = actions.child(request.choice("Skip", json!({"answers":{}})));
	}
	(form, actions)
}

pub(super) fn account_link(params: &Value) -> Option<&Value> {
	if params["serverName"] != "codex_apps" {
		return None;
	}
	let value = params.pointer("/_meta/link_id")?;
	let link = value.as_str()?;
	(!link.trim().is_empty() && link.len() <= 4096 && !link.chars().any(char::is_control))
		.then_some(value)
}

pub(super) fn elicitation(request: Request) -> (View, View) {
	let params = &*request.params;
	let meta = &params["_meta"];
	let source = params["serverName"].as_str().unwrap_or("MCP server");
	let mut form = view().gap(px(7.)).child(heading(format!("Request from {source}")));
	if let Some(link) = account_link(params) {
		form = form.child(detail("Connected account", link));
	}
	for (key, value) in [
		("", &params["title"]),
		("", &params["message"]),
		("", &params["description"]),
		("Connector", &meta["connector_name"]),
		("Tool", &meta["tool_name"]),
		("", &meta["tool_title"]),
		("", &meta["tool_description"]),
		(
			"Parameters",
			if meta["tool_params"].is_null() {
				&meta["tool_params_display"]
			} else {
				&meta["tool_params"]
			},
		),
	] {
		if !value.is_null() {
			form = form.child(detail(key, value));
		}
	}

	let cancel =
		request.choice("Cancel request", json!({"action":"cancel","content":null,"_meta":null}));
	let decline =
		request.choice("Decline", json!({"action":"decline","content":null,"_meta":null}));
	let mut actions = row();
	if meta["codex_approval_kind"] == "tool_suggestion" {
		form = form.child(note("Set up this integration in Codex for this account, then retry."));
	} else if params["mode"] == "url" {
		form = form.child(verification(&request));
	} else {
		match mcp_request_fields(params) {
			Ok(fields) if fields.is_empty() => {
				actions =
					actions.child(request.choice(
						"Allow once",
						json!({"action":"accept","content":null,"_meta":null}),
					));
				if meta["codex_approval_kind"] == "mcp_tool_call" {
					actions = actions.child(request.choice(
						"Cancel tool call",
						json!({"action":"cancel","content":null,"_meta":null}),
					));
				} else {
					actions = actions.child(decline).child(cancel);
				}
				let mut options = Vec::new();
				for (scope, label) in
					[("session", "Allow for this session"), ("always", "Always allow")]
				{
					let value = json!({"action":"accept","content":null,"_meta":{"persist":scope}});
					if validate_mcp_response(params, &value).is_ok() {
						options.push((label, value));
					}
				}
				if !options.is_empty() {
					let expanded = signal(false);
					actions = actions.child(
						control("More options", move || expanded.set(!expanded.get_untracked()))
							.expanded(move || Some(expanded.get())),
					);
					return (
						form,
						view().gap(px(6.)).child(actions).child(when(
							move || expanded.get(),
							move || {
								row().children(
									options
										.iter()
										.map(|(label, value)| request.choice(label, value.clone())),
								)
							},
						)),
					);
				}
				return (form, actions);
			},
			Ok(fields) => {
				let mut inputs = Vec::new();
				for item in &fields {
					let (control, answer) = mcp_input(item);
					form = form.child(control);
					inputs.push(answer);
				}
				actions = actions.child(request.reply("Submit response", move || {
					let mut answers = BTreeMap::new();
					for (item, answer) in fields.iter().zip(&inputs) {
						if let Some(value) = answer.value(item)? {
							answers.insert(item.id.clone(), value);
						}
					}
					let content = mcp_form_content(&fields, &answers)?;
					Ok(json!({"action":"accept","content":content,"_meta":null}))
				}));
			},
			Err(message) => form = form.child(note(message)),
		}
	}
	(form, actions.child(decline).child(cancel))
}

fn verification(request: &Request) -> View {
	let Some(url) = request.params["url"].as_str().and_then(verification_url) else {
		return view().child(note("The verification link is unavailable."));
	};
	let opened = signal(false);
	let current = request.clone();
	let confirm = request.clone();
	view().gap(px(6.)).child(note(url.as_str())).child(
		row()
			.child(control("Open verification page", move || {
				if !current.current() {
					return;
				}
				let result = open_url(url.as_str().to_owned());
				let report = current.client.chat_reporter();
				drop(spawn(async move {
					if result.await {
						opened.set(true);
					} else {
						report("Could not open the verification page.".into());
					}
				}));
			}))
			.child(when(
				move || opened.get(),
				move || {
					confirm.choice(
						"I completed verification",
						json!({"action":"accept","content":null,"_meta":null}),
					)
				},
			)),
	)
}

pub(super) fn verification_url(text: &str) -> Option<Url> {
	Url::parse(text).ok().filter(|url| {
		matches!(url.scheme(), "http" | "https")
			&& url.username().is_empty()
			&& url.password().is_none()
	})
}

enum Answer {
	Text(Signal<String>),
	Choice(Signal<Option<Value>>),
}

impl Answer {
	fn value(&self, item: &McpFormField) -> Result<Option<Value>, String> {
		match self {
			Self::Choice(choice) => Ok(choice.get_untracked()),
			Self::Text(input) => {
				let text = input.get_untracked();
				if text.is_empty() {
					return Ok(None);
				}
				if item.kind == "string" {
					Ok(Some(Value::String(text)))
				} else {
					serde_json::from_str(&text)
						.map(Some)
						.map_err(|_| format!("Enter a number for {}.", item.title))
				}
			},
		}
	}
}

fn mcp_input(item: &McpFormField) -> (View, Answer) {
	let title =
		if item.required { format!("{} (required)", item.title) } else { item.title.clone() };
	let mut group = view().gap(px(5.)).child(heading(&title));
	if let Some(help) = &item.description {
		group = group.child(note(help));
	}
	if item.choices.is_empty() {
		let value = signal(String::new());
		return (group.child(field(&title, value, false)), Answer::Text(value));
	}
	let multiple = item.kind == "array";
	let selection = signal(None::<Value>);
	let mut buttons = row();
	for choice in &item.choices {
		let value = choice.value.clone();
		let selected = value.clone();
		buttons = buttons.child(
			control(&choice.label, move || {
				selection.update(|answer| toggle(answer, &value, multiple));
			})
			.selected(move || {
				selection.with(|answer| {
					if multiple {
						answer
							.as_ref()
							.and_then(Value::as_array)
							.is_some_and(|items| items.contains(&selected))
					} else {
						answer.as_ref() == Some(&selected)
					}
				})
			})
			.selected_style(|s| s.bg(rgba(0xe49a7045))),
		);
	}
	(group.child(buttons), Answer::Choice(selection))
}

pub(super) fn toggle(answer: &mut Option<Value>, value: &Value, multiple: bool) {
	if multiple {
		let Value::Array(items) = answer.get_or_insert_with(|| json!([])) else { return };
		if let Some(index) = items.iter().position(|v| v == value) {
			items.remove(index);
		} else {
			items.push(value.clone());
		}
	} else {
		*answer = (answer.as_ref() != Some(value)).then(|| value.clone());
	}
}
