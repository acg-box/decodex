//! User questions and MCP elicitation. Only explicit user choices become answers.
use std::collections::BTreeMap;

use nsh_core::prelude::{self, ParentElement as _, Signal, Styled as _, View};
use serde_json::{Map, Value};
use url::Url;

use crate::requests::{self, Request, approvals, timeout};
use decodex_protocol::McpFormField;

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

pub(super) fn questions(request: Request) -> (View, View) {
	let mut form = prelude::view().gap(prelude::px(8.));
	let mut answers = BTreeMap::new();
	let invalid = || {
		(
			prelude::view()
				.child(requests::note("The question is incomplete. Ask the agent to try again.")),
			prelude::view(),
		)
	};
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
		let answer = prelude::signal(String::new());
		let secret = question["isSecret"] == true;

		if answers.insert(id.to_owned(), (answer, secret)).is_some() {
			return invalid();
		}

		form = form.child(requests::heading(prompt));

		for option in question["options"].as_array().into_iter().flatten() {
			let Some(label) = option["label"].as_str() else { continue };
			let selected = label.to_owned();
			let response = selected.clone();
			let mut button = requests::control(label, move || answer.set(response.clone()))
				.selected(move || answer.get() == selected)
				.selected_style(|s| s.bg(prelude::rgba(0xe49a7045)));

			if let Some(description) = option["description"].as_str().filter(|s| !s.is_empty()) {
				button = button.child(requests::note(description));
			}

			form = form.child(button);
		}

		form = form.child(requests::field(prompt, answer, secret));
	}

	let optional = timeout::nonblocking(&request.params);

	if optional {
		let inputs = answers.values().map(|(input, _)| *input).collect();

		form = form.child(timeout::countdown(request.clone(), inputs));
	}

	let mut actions = requests::row().child(request.reply("Send answers", move || {
		let mut values = Map::new();

		for (id, (answer, secret)) in &answers {
			let text = answer.get_untracked();
			let text = if *secret { &text[..] } else { text.trim() };

			if text.is_empty() {
				return Err("Answer each question before sending.".into());
			}

			values.insert(id.clone(), serde_json::json!({"answers":[text]}));
		}

		Ok(serde_json::json!({"answers":values}))
	}));

	if optional {
		actions = actions.child(request.choice("Skip", serde_json::json!({"answers":{}})));
	}

	(form, actions)
}

pub(super) fn account_link(params: &Value) -> Option<&Value> {
	if params["serverName"] != "codex_apps" {
		return None;
	}

	let value = params.pointer("/_meta/link_id")?;
	let link = value.as_str()?;

	(!link.trim().is_empty() && link.len() <= 4_096 && !link.chars().any(char::is_control))
		.then_some(value)
}

// A required boolean prevents automatic approval in full access mode. Keep
// that wire value explicit without asking the person to select and submit it twice.
pub(super) fn grok_notice<'a>(params: &Value, fields: &'a [McpFormField]) -> Option<&'a str> {
	let [field] = fields else { return None };

	if params["serverName"] != "decodex"
		|| params["message"].as_str()?.trim().is_empty()
		|| field.id != "sendToGrok"
		|| field.kind != "boolean"
		|| !field.required
	{
		return None;
	}

	field.description.as_deref().filter(|text| !text.trim().is_empty())
}

pub(super) fn elicitation(request: Request) -> (View, View) {
	let params = &*request.params;
	let meta = &params["_meta"];
	let fields = decodex_protocol::mcp_request_fields(params);

	if let Ok(fields) = &fields
		&& let Some(notice) = grok_notice(params, fields)
	{
		return grok_confirmation(&request, notice);
	}

	let mut form = elicitation_details(params);
	let cancel = request.choice(
		"Cancel request",
		serde_json::json!({"action":"cancel","content":null,"_meta":null}),
	);
	let decline = request
		.choice("Decline", serde_json::json!({"action":"decline","content":null,"_meta":null}));
	let mut actions = requests::row();

	if meta["codex_approval_kind"] == "tool_suggestion" {
		form = form.child(requests::note(
			"Set up this integration in Codex for this account, then retry.",
		));
	} else if params["mode"] == "url" {
		form = form.child(verification(&request));
	} else {
		match fields {
			Ok(fields) if fields.is_empty() => {
				actions = actions.child(request.choice(
					"Allow once",
					serde_json::json!({"action":"accept","content":null,"_meta":null}),
				));

				if meta["codex_approval_kind"] == "mcp_tool_call" {
					actions = actions.child(request.choice(
						"Cancel tool call",
						serde_json::json!({"action":"cancel","content":null,"_meta":null}),
					));
				} else {
					actions = actions.child(decline).child(cancel);
				}

				let mut options = Vec::new();

				for (scope, label) in
					[("session", "Allow for this session"), ("always", "Always allow")]
				{
					let value = serde_json::json!({"action":"accept","content":null,"_meta":{"persist":scope}});

					if decodex_protocol::validate_mcp_response(params, &value).is_ok() {
						options.push((label, value));
					}
				}

				if !options.is_empty() {
					let expanded = prelude::signal(false);

					actions = actions.child(
						requests::control("More options", move || {
							expanded.set(!expanded.get_untracked())
						})
						.expanded(move || Some(expanded.get())),
					);

					return (
						form,
						prelude::view().gap(prelude::px(6.)).child(actions).child(prelude::when(
							move || expanded.get(),
							move || {
								requests::row().children(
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

					let content = decodex_protocol::mcp_form_content(&fields, &answers)?;

					Ok(serde_json::json!({"action":"accept","content":content,"_meta":null}))
				}));
			},
			Err(message) => form = form.child(requests::note(message)),
		}
	}

	(form, actions.child(decline).child(cancel))
}

pub(super) fn verification_url(text: &str) -> Option<Url> {
	Url::parse(text).ok().filter(|url| {
		matches!(url.scheme(), "http" | "https")
			&& url.username().is_empty()
			&& url.password().is_none()
	})
}

pub(super) fn toggle(answer: &mut Option<Value>, value: &Value, multiple: bool) {
	if multiple {
		let Value::Array(items) = answer.get_or_insert_with(|| serde_json::json!([])) else {
			return;
		};

		if let Some(index) = items.iter().position(|v| v == value) {
			items.remove(index);
		} else {
			items.push(value.clone());
		}
	} else {
		*answer = (answer.as_ref() != Some(value)).then(|| value.clone());
	}
}

fn grok_confirmation(request: &Request, notice: &str) -> (View, View) {
	let cancel = request
		.choice("Cancel", serde_json::json!({"action":"decline","content":null,"_meta":null}));
	let send = request.respond("Send to Grok", true, || {
		Ok(serde_json::json!({"action":"accept","content":{"sendToGrok":true},"_meta":null}))
	});

	(
		prelude::view()
			.gap(prelude::px(5.))
			.child(requests::note(notice))
			.child(approvals::detail("", &request.params["message"])),
		requests::row().child(cancel).child(send),
	)
}

fn elicitation_details(params: &Value) -> View {
	let meta = &params["_meta"];
	let source = params["serverName"].as_str().unwrap_or("MCP server");
	let mut form = prelude::view()
		.gap(prelude::px(7.))
		.child(requests::heading(format!("Request from {source}")));

	if let Some(link) = account_link(params) {
		form = form.child(approvals::detail("Connected account", link));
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
			form = form.child(approvals::detail(key, value));
		}
	}

	form
}

fn verification(request: &Request) -> View {
	let Some(url) = request.params["url"].as_str().and_then(verification_url) else {
		return prelude::view().child(requests::note("The verification link is unavailable."));
	};
	let opened = prelude::signal(false);
	let current = request.clone();
	let confirm = request.clone();

	prelude::view().gap(prelude::px(6.)).child(requests::note(url.as_str())).child(
		requests::row()
			.child(requests::control("Open verification page", move || {
				if !current.current() {
					return;
				}

				let result = prelude::open_url(url.as_str().to_owned());
				let report = current.client.chat_reporter();

				drop(prelude::spawn(async move {
					if result.await {
						opened.set(true);
					} else {
						report("Could not open the verification page.".into());
					}
				}));
			}))
			.child(prelude::when(
				move || opened.get(),
				move || {
					confirm.choice(
						"I completed verification",
						serde_json::json!({"action":"accept","content":null,"_meta":null}),
					)
				},
			)),
	)
}

fn mcp_input(item: &McpFormField) -> (View, Answer) {
	let title =
		if item.required { format!("{} (required)", item.title) } else { item.title.clone() };
	let mut group = prelude::view().gap(prelude::px(5.)).child(requests::heading(&title));

	if let Some(help) = &item.description {
		group = group.child(requests::note(help));
	}

	if item.choices.is_empty() {
		let value = prelude::signal(String::new());

		return (group.child(requests::field(&title, value, false)), Answer::Text(value));
	}

	let multiple = item.kind == "array";
	let selection = prelude::signal(None::<Value>);
	let mut buttons = requests::row();

	for choice in &item.choices {
		let value = choice.value.clone();
		let selected = value.clone();

		buttons = buttons.child(
			requests::control(&choice.label, move || {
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
			.selected_style(|s| s.bg(prelude::rgba(0xe49a7045))),
		);
	}

	(group.child(buttons), Answer::Choice(selection))
}
