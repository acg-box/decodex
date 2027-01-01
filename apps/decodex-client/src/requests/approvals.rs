//! Render the complete request and only the decisions offered for its method.
use nsh_core::prelude::{
	self, ComponentBuilder as _, Element as _, ParentElement as _, Styled as _, View,
};
use serde_json::Value;

use crate::{
	motion,
	requests::{self, COMMAND, FILE, PERMISSIONS, Request},
	settings, timeline,
};

pub(super) fn command(request: Request) -> View {
	let params = &*request.params;
	let stdin = params["kind"] == "writeStdin";
	let reason = compact_reason(params);
	let title = if stdin { "Send input to the running terminal?" } else { "Run this command?" };
	let expanded = prelude::signal(reason.is_none());
	let open = prelude::computed(move || expanded.get());
	let toggle = nsh_base::button()
		.accessibility_label(if stdin { "Terminal input" } else { "Command" })
		.expanded(move || Some(open.get()))
		.cursor_pointer()
		.flex_row()
		.items_center()
		.min_h(prelude::px(30.))
		.gap(prelude::px(7.))
		.px(prelude::px(4.))
		.rounded(prelude::px(6.))
		.hover(|s| s.bg(|| prelude::rgba(settings::palette().hover_fill())))
		.focus_visible(|s| s.bg(|| prelude::rgba(settings::accent_fill(0x38))))
		.on_press(move || expanded.update(|v| *v = !*v))
		.child(crate::icon("activity-command", 14., settings::muted))
		.child(
			requests::note(if stdin { "Terminal input" } else { "Command" })
				.text_size(prelude::px(12.5)),
		)
		.child(timeline::arrow(open));
	let mut controls = requests::row().child(toggle);

	if params["command"].is_string() {
		let label = if stdin { "Copy terminal input" } else { "Copy command" };
		let value = request.params.clone();

		controls = controls.child(prelude::when(open, move || {
			let value = value.clone();

			timeline::copy_action(request.client, label, move || {
				value["command"].as_str().unwrap_or_default().to_owned()
			})
		}));
	}

	let actions = actions(&request, COMMAND);

	prelude::view()
		.min_w_0()
		.pl(prelude::px(5.))
		.pr(prelude::px(7.))
		.pt(prelude::px(6.))
		.pb(prelude::px(7.))
		.child(
			prelude::view().px(prelude::px(4.)).pb(prelude::px(13.)).child(
				motion::scroll().max_h(prelude::px(84.)).child(
					prelude::view().selectable(true).child(
						requests::copy(reason.unwrap_or(title))
							.text_size(prelude::px(13.5))
							.line_height(prelude::px(21.)),
					),
				),
			),
		)
		.child(motion::disclosure(open, None, move || {
			prelude::view()
				.py(prelude::px(6.))
				.mb(prelude::px(12.))
				.rounded(prelude::px(8.))
				.bg(|| prelude::rgba(settings::tint()))
				.child(
					motion::scroll()
						.max_h(|| prelude::px((prelude::window().height.0 * 0.32).clamp(72., 190.)))
						.child(details(&request, COMMAND).px(prelude::px(10.)).py(prelude::px(4.))),
				)
		}))
		.child(requests::row().justify_between().child(controls).child(actions))
}

pub(super) fn panel(request: &Request, method: &str) -> (View, View) {
	(details(request, method), actions(request, method))
}

pub(super) fn decisions(method: &str, params: &Value) -> Vec<(&'static str, Value)> {
	match method {
		PERMISSIONS => {
			let mut result =
				vec![("Decline", serde_json::json!({"permissions": {}, "scope":"turn"}))];

			if params["permissions"].is_object() {
				result.push((
					"Allow for this turn",
					serde_json::json!({"permissions":params["permissions"],"scope":"turn"}),
				));
			}

			result
		},
		FILE | COMMAND if method == FILE || params["availableDecisions"].is_null() => vec![
			("Decline", serde_json::json!({"decision":"decline"})),
			("Allow once", serde_json::json!({"decision":"accept"})),
		],
		COMMAND => params["availableDecisions"]
			.as_array()
			.into_iter()
			.flatten()
			.filter_map(|option| {
				let label = match option.as_str() {
					Some("decline") => "Decline",
					Some("cancel") => "Stop this turn",
					Some("accept") => "Allow once",
					Some("acceptForSession") => "Allow for this session",
					None => rule_label(option)?,
					_ => return None,
				};

				Some((label, serde_json::json!({"decision":option})))
			})
			.collect(),
		_ => Vec::new(),
	}
}

pub(super) fn detail(label: &'static str, value: &Value) -> View {
	value_block(label, value, false)
}

pub(super) fn sections(contents: &str) -> Vec<usize> {
	let mut offsets = vec![0];
	let mut offset = 0;

	while offset < contents.len() {
		offset = contents.floor_char_boundary(offset + 8_192);

		offsets.push(offset);
	}

	offsets
}

fn line_height() -> f32 {
	(settings::code_font_size() * 1.5).ceil().max(18.)
}

// A short reason can stand alone. Keep the full request open for additional
// permissions, remote execution, terminal input or an unfamiliar set of choices.
fn compact_reason(params: &Value) -> Option<&str> {
	let reason = params["reason"].as_str()?.trim();
	let local = params["environmentId"].is_null() || params["environmentId"] == "local";
	let simple = params["availableDecisions"].is_null()
		|| params["availableDecisions"].as_array().is_some_and(|choices| {
			choices.iter().any(|v| v == "accept")
				&& choices.iter().all(|c| {
					matches!(c.as_str(), Some("accept" | "decline" | "cancel"))
						|| rule_label(c).is_some()
				})
		});

	(local
		&& simple
		&& (params["kind"].is_null() || params["kind"] == "command")
		&& params["additionalPermissions"].is_null()
		&& params["networkApprovalContext"].is_null()
		&& params["command"].as_str().is_some_and(|s| !s.trim().is_empty())
		&& !reason.is_empty()
		&& reason.chars().count() <= 160
		&& !reason.contains(['\n', '\r']))
	.then_some(reason)
}

#[cfg(test)]
#[test]
fn only_a_named_local_command_without_extra_access_starts_collapsed() {
	let local = serde_json::json!({
		"kind":"command", "command":"cat report.md", "reason":"Read the local report?",
		"environmentId":"local", "availableDecisions":["accept","cancel",
			{"acceptWithExecpolicyAmendment":{"execpolicy_amendment":["cat","report.md"]}}]
	});

	assert_eq!(compact_reason(&local), Some("Read the local report?"));

	for (key, value) in [
		("reason", serde_json::json!(" ")),
		("reason", serde_json::json!("Title\nDetails")),
		("kind", serde_json::json!("writeStdin")),
		("kind", serde_json::json!("humanCommand")),
		("environmentId", serde_json::json!("remote")),
		("additionalPermissions", serde_json::json!({})),
		("networkApprovalContext", serde_json::json!({"host":"example.org"})),
		("availableDecisions", serde_json::json!(["accept", "acceptForSession"])),
		("command", Value::Null),
	] {
		let mut changed = local.clone();

		changed[key] = value;

		assert!(compact_reason(&changed).is_none(), "{key}");
	}
}

fn details(request: &Request, method: &str) -> View {
	let params = &*request.params;
	let title = match method {
		FILE => "Allow file changes?",
		PERMISSIONS => "Allow access for this turn?",
		COMMAND => "",
		_ => return prelude::view().child(requests::note("This request is unsupported.")),
	};
	let mut body = prelude::view().gap(prelude::px(7.)).min_w_0().w_full();

	if !title.is_empty() {
		body = body.child(requests::heading(title));
	}

	for (key, label) in [
		("reason", ""),
		("command", if params["kind"] == "writeStdin" { "Terminal input" } else { "Command" }),
		(
			"cwd",
			if method == COMMAND && params["environmentId"] == "local" {
				"Local directory"
			} else {
				"Directory"
			},
		),
		("environmentId", "Environment"),
		("grantRoot", "Access root"),
		("changeDetails", "Changes"),
		("permissions", "Requested permissions"),
		("additionalPermissions", "Additional permissions"),
		("networkApprovalContext", "Network access"),
	] {
		if method == COMMAND
			&& ((key == "reason" && compact_reason(params).is_some())
				|| (key == "environmentId" && params[key] == "local" && params["cwd"].is_string()))
		{
			continue;
		}
		if key == "command" && method == COMMAND && !params[key].is_null() {
			body = body.child(value_block("", &params[key], true));
		} else if !params[key].is_null() {
			body = body.child(detail(label, &params[key]));
		}
	}

	if method == FILE {
		if params["changeDetailsTruncated"] == true {
			body = body.child(requests::note("The service shortened the file changes."));
		} else if params["changeDetails"].is_null() {
			body = body.child(requests::note("File paths and patch details are unavailable."));
		}
	}

	let mut offered = false;

	for (label, response) in decisions(method, params) {
		offered = true;

		if response["decision"].is_object() {
			let decision = &response["decision"];
			let rule = if let Some(arguments) =
				decision.pointer("/acceptWithExecpolicyAmendment/execpolicy_amendment")
			{
				value_block(
					"Allow future commands that start with these arguments",
					arguments,
					true,
				)
			} else {
				detail("Future requests", decision)
			};

			body = body.child(rule).child(requests::row().child(request.choice(label, response)));
		}
	}

	if !offered {
		body = body.child(requests::note("The service offered no supported decisions."));
	}

	body
}

fn actions(request: &Request, method: &str) -> View {
	let mut choices = decisions(method, &request.params);

	choices.sort_by_key(|(_, response)| response["decision"] == "accept");

	let mut actions = requests::row().justify_end().gap(prelude::px(9.));

	for (label, response) in choices {
		if !response["decision"].is_object() {
			let once = response["decision"] == "accept";
			let button = request.respond(label, once, move || Ok(response.clone()));

			actions = actions.child(if method == COMMAND && !once {
				button.bg(prelude::rgba(0))
			} else {
				button
			});
		}
	}

	actions
}

fn rule_label(option: &Value) -> Option<&'static str> {
	if option.as_object()?.len() != 1 {
		return None;
	}

	if let Some(policy) = option.get("acceptWithExecpolicyAmendment") {
		let tokens = policy["execpolicy_amendment"].as_array()?;

		return (!tokens.is_empty() && tokens.iter().all(Value::is_string))
			.then_some("Allow and save rule");
	}

	let rule = option.pointer("/applyNetworkPolicyAmendment/network_policy_amendment")?;

	rule["host"].as_str().filter(|s| !s.is_empty())?;

	match rule["action"].as_str()? {
		"allow" => Some("Save allow rule"),
		"deny" => Some("Save deny rule"),
		_ => None,
	}
}

fn value_block(label: &str, value: &Value, code: bool) -> View {
	let render = move |value: &str| {
		let text = requests::copy(value);

		if code {
			text.font_family(settings::code_font_family)
				.allow_font_scaling(false)
				.text_size(|| prelude::px(settings::code_font_size()))
				.line_height(|| prelude::px(line_height()))
		} else {
			text
		}
	};
	let contents = match value {
		Value::String(s) => s.clone(),
		_ => serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string()),
	};
	let mut group = prelude::view().gap(prelude::px(3.));

	if !label.is_empty() {
		group = group.child(requests::note(label));
	}
	if contents.len() <= 8_192 {
		return group.child(prelude::view().selectable(true).child(render(&contents)));
	}

	let offsets = sections(&contents);
	let page = prelude::signal(0_usize);

	group.child(prelude::dynamic(move || {
		let index = page.get();
		let last = offsets.len() - 2;
		let section = &contents[offsets[index]..offsets[index + 1]];

		prelude::view()
			.gap(prelude::px(4.))
			.child(
				requests::row()
					.child(requests::note(format!("Section {} of {}", index + 1, last + 1)))
					.child(
						requests::control("Previous", move || page.set(index.saturating_sub(1)))
							.disabled(index == 0),
					)
					.child(
						requests::control("Next", move || page.set((index + 1).min(last)))
							.disabled(index == last),
					),
			)
			.child(
				prelude::view()
					.selectable(true)
					.bg(prelude::rgba(settings::tint()))
					.p(prelude::px(6.))
					.rounded(prelude::px(6.))
					.child(render(section)),
			)
	}))
}
