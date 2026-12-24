//! Render the complete request and only the decisions offered for its method.
use nsh_core::prelude::{Element, ParentElement, Styled, View, dynamic, px, rgba, signal, view};
use serde_json::{Value, json};

use super::{COMMAND, FILE, PERMISSIONS, Request, control, copy, heading, note, row, tint};

pub(super) fn panel(request: Request, method: &str) -> View {
	let params = &*request.params;
	let title = match method {
		FILE => "Allow file changes?",
		PERMISSIONS => "Allow access for this turn?",
		COMMAND if params["kind"] == "writeStdin" => "Send input to the running terminal?",
		COMMAND => "Allow this command?",
		_ => return view().child(note("This request is unsupported.")),
	};
	let mut body = view().gap(px(7.)).child(heading(title));
	for (key, label) in [
		("reason", ""),
		("command", if params["kind"] == "writeStdin" { "Terminal input" } else { "Command" }),
		("cwd", "Directory"),
		("environmentId", "Environment"),
		("grantRoot", "Access root"),
		("changeDetails", "Changes"),
		("permissions", "Requested permissions"),
		("additionalPermissions", "Additional permissions"),
		("networkApprovalContext", "Network access"),
	] {
		if !params[key].is_null() {
			body = body.child(detail(label, &params[key]));
		}
	}
	if method == FILE {
		if params["changeDetailsTruncated"] == true {
			body = body.child(note("The service shortened the file changes."));
		} else if params["changeDetails"].is_null() {
			body = body.child(note("File paths and patch details are unavailable."));
		}
	}
	let mut actions = row();
	let mut policies = view().gap(px(6.));
	let mut offered = false;
	for (label, response) in decisions(method, params) {
		offered = true;
		if response["decision"].is_object() {
			policies = policies
				.child(detail("Future requests", &response["decision"]))
				.child(row().child(request.choice(label, response)));
		} else {
			actions = actions.child(request.choice(label, response));
		}
	}
	if !offered {
		body = body.child(note("The service offered no supported decisions."));
	}
	body.child(actions).child(policies)
}

pub(super) fn decisions(method: &str, params: &Value) -> Vec<(&'static str, Value)> {
	match method {
		PERMISSIONS => {
			let mut result = vec![("Decline", json!({"permissions": {}, "scope":"turn"}))];
			if params["permissions"].is_object() {
				result.push((
					"Allow for this turn",
					json!({"permissions":params["permissions"],"scope":"turn"}),
				));
			}
			result
		},
		FILE | COMMAND if method == FILE || params["availableDecisions"].is_null() => vec![
			("Decline", json!({"decision":"decline"})),
			("Allow once", json!({"decision":"accept"})),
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
				Some((label, json!({"decision":option})))
			})
			.collect(),
		_ => Vec::new(),
	}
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

pub(super) fn detail(label: &'static str, value: &Value) -> View {
	let contents = match value {
		Value::String(s) => s.clone(),
		_ => serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string()),
	};
	let mut group = view().gap(px(3.));
	if !label.is_empty() {
		group = group.child(note(label));
	}
	if contents.len() <= 8_192 {
		return group.child(view().selectable(true).child(copy(contents)));
	}
	let offsets = sections(&contents);
	let page = signal(0_usize);
	group.child(dynamic(move || {
		let index = page.get();
		let last = offsets.len() - 2;
		let section = &contents[offsets[index]..offsets[index + 1]];
		view()
			.gap(px(4.))
			.child(
				row()
					.child(note(format!("Section {} of {}", index + 1, last + 1)))
					.child(
						control("Previous", move || page.set(index.saturating_sub(1)))
							.disabled(index == 0),
					)
					.child(
						control("Next", move || page.set((index + 1).min(last)))
							.disabled(index == last),
					),
			)
			.child(
				view()
					.selectable(true)
					.bg(rgba(tint()))
					.p(px(6.))
					.rounded(px(6.))
					.child(copy(section)),
			)
	}))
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
