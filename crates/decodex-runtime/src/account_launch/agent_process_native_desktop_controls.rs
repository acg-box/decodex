//! Deterministic loopback model for interactive desktop controls acceptance.
use std::{
	collections::BTreeMap,
	env,
	fs::{self, OpenOptions},
	io::Write as _,
	iter,
	path::Path,
};

use serde_json::Value;

use crate::account_launch::agent_process::native_tests::effort;

pub(super) const MODEL: &str = "gpt-5.6-sol";

#[derive(Default)]
pub(in crate::account_launch) struct Provider {
	calls: BTreeMap<&'static str, String>,
}
impl Provider {
	pub(in crate::account_launch) fn respond(
		&mut self,
		input: &Value,
		title: bool,
		serial: usize,
	) -> (u16, &'static str, String) {
		let id = format!("desktop-controls-{serial}");
		let marker = prompt_marker(input);
		let previous = marker
			.and_then(|marker| self.calls.get(marker))
			.and_then(|call| last_tool_output(input, call));
		let first = !title && marker.is_some_and(|marker| !self.calls.contains_key(marker));
		let tool = first.then(|| marker.and_then(Self::tool)).flatten();
		let spawn = first && marker == Some("dogfood-child-tiers");
		let waiting = (!title).then(|| previous.and_then(running_cell)).flatten();
		let call = format!("desktop-tool-{serial}");
		let outputs = match (&tool, waiting) {
			_ if spawn => vec![
				spawn_child("fast_child", "FAST_CHILD_DOGFOOD", Some("priority")),
				spawn_child("standard_child", "STANDARD_CHILD_DOGFOOD", None),
			],
			(_, Some(cell)) => vec![
				serde_json::json!({"type":"function_call","name":"wait","call_id":call,"arguments":serde_json::json!({"cell_id":cell,"yield_time_ms":10_000}).to_string()}),
			],
			(Some(code), _) => vec![
				serde_json::json!({"type":"custom_tool_call","name":"exec","call_id":call,"input":code}),
			],
			_ => {
				let answer = if title {
					r#"{"title":"Desktop acceptance"}"#.to_owned()
				} else {
					let tier = match input["service_tier"].as_str() {
						Some("priority") => "Fast",
						Some("ultrafast") => "Ultrafast",
						_ => "Standard",
					};

					format!("The isolated request used {tier} speed.")
				};

				vec![
					serde_json::json!({"type":"message","role":"assistant","id":format!("answer-{serial}"),"content":[{"type":"output_text","text":answer}]}),
				]
			},
		};

		if !title {
			if (tool.is_some() || spawn || waiting.is_some())
				&& let Some(marker) = marker
			{
				self.calls.insert(marker, call);
			}

			let receipt = serde_json::json!({
				"serial":serial, "marker":marker, "tier":input["service_tier"],
				"effort":input["reasoning"]["effort"], "tool_started":tool.is_some() || spawn,
				"settings_verified":verified_output(previous, "SESSION_SETTINGS_VERIFIED"),
				"delegation_verified":verified_output(previous, "ASSISTANT_DELEGATION_VERIFIED"),
				"grant_limit_verified":verified_output(previous, "ASSISTANT_LIMIT_VERIFIED")
			});
			let home = env::var_os("DECODEX_TEST_ACCOUNT_HOME").expect("explicit fixture home");
			let mut log = OpenOptions::new()
				.create(true)
				.append(true)
				.open(Path::new(&home).join("desktop-controls-requests.jsonl"))
				.expect("isolated controls receipt");

			writeln!(log, "{receipt}").expect("record only synthetic request metadata");
		}

		let frames = iter::once(serde_json::json!({"type":"response.created","response":{"id":id}}))
            .chain(outputs.into_iter().map(|item| serde_json::json!({"type":"response.output_item.done","item":item})))
            .chain(iter::once(serde_json::json!({"type":"response.completed","response":{"id":id,"usage":{"input_tokens":1,"output_tokens":1,"total_tokens":2}}})));
		let body = frames
			.map(|frame| {
				format!(
					"event: {}\ndata: {frame}\n\n",
					frame["type"].as_str().expect("fixture event type")
				)
			})
			.collect();

		(200, "text/event-stream", body)
	}

	fn tool(marker: &str) -> Option<String> {
		let code = match marker {
			"dogfood-session-settings" => return Some(settings_script("high", 4)),
			"dogfood-session-settings-edited" => return Some(settings_script("medium", 5)),
			"dogfood-assistant-fast" =>
				r#"
const read = await tools.mcp__decodex__assistant_read({});
const profile = read.assistant ? read : JSON.parse(read.content[0].text);
const grant = profile.assistant.speed_policy;
const write = await tools.mcp__decodex__assistant_manage({commandId:"desktop-granted-fast", command:{operation:"set_managed_speed", grant_revision:grant.grant_revision, tier:"fast"}});
const current = await tools.mcp__decodex__assistant_read({});
const status = current.assistant ? current : JSON.parse(current.content[0].text);
if (status.assistant.speed_policy.tier !== "fast") throw new Error(JSON.stringify(write));
text("ASSISTANT_DELEGATION_VERIFIED");
"#,
			"dogfood-assistant-over-limit" =>
				r#"
const read = await tools.mcp__decodex__assistant_read({});
const profile = read.assistant ? read : JSON.parse(read.content[0].text);
const grant = profile.assistant.speed_policy;
try { await tools.mcp__decodex__assistant_manage({commandId:"desktop-over-limit", command:{operation:"set_managed_speed", grant_revision:grant.grant_revision, tier:"ultrafast"}}); } catch (error) {}
const current = await tools.mcp__decodex__assistant_read({});
const status = current.assistant ? current : JSON.parse(current.content[0].text);
if (status.assistant.speed_policy.tier === "ultrafast") throw new Error("Exceeded the user's grant");
text("ASSISTANT_LIMIT_VERIFIED");
"#,
			_ => return None,
		};

		Some(code.to_owned())
	}
}

pub(in crate::account_launch) fn enabled() -> bool {
	env::var_os("DECODEX_TEST_DESKTOP_APP").is_some()
		&& env::var_os("DECODEX_TEST_DESKTOP_CONTROLS").is_some()
}

pub(super) fn configure(home: &Path) {
	let catalog = home.join("models.json");
	let mut model = effort::fixture_model(MODEL, "medium");

	model["display_name"] = serde_json::json!("Isolated desktop fixture");
	model["supported_reasoning_levels"] = serde_json::json!([
		{"effort":"medium","description":"Medium"},
		{"effort":"high","description":"High"}
	]);
	model["service_tiers"] = serde_json::json!([
		{"id":"priority","name":"Fast","description":"Synthetic Fast capability"},
		{"id":"ultrafast","name":"Ultrafast","description":"Synthetic Ultrafast capability"}
	]);

	fs::write(catalog, serde_json::json!({"models":[model]}).to_string())
		.expect("desktop controls catalog");

	let config = home.join("config.toml");
	let text = fs::read_to_string(&config)
		.expect("desktop controls configuration")
		.replace("cold-native-model", MODEL)
		.replace("provider-effort", "medium")
		.replace("[features]", "[agents]\nmax_concurrent_threads_per_session=3\n[features]\ncode_mode=true\nconfig_tools=true\nmulti_agent=true\nmulti_agent_v2=true");

	fs::write(config, text).expect("update isolated settings only");
}

fn prompt_marker(input: &Value) -> Option<&'static str> {
	let items = input["input"].as_array()?;
	let prompt = items.iter().rev().find(|item| item["role"] == "user");
	let child = items
		.iter()
		.rev()
		.find(|item| item["type"] == "agent_message")
		.and_then(|item| item["content"].as_array());

	if let Some(marker) =
		["FAST_CHILD_DOGFOOD", "STANDARD_CHILD_DOGFOOD"].into_iter().find(|marker| {
			child.is_some_and(|content| {
				content.iter().any(|part| part["encrypted_content"] == *marker)
			})
		}) {
		return Some(marker);
	}

	let prompt = prompt?.to_string();

	[
		"dogfood-session-settings-edited",
		"dogfood-session-settings",
		"dogfood-child-tiers",
		"dogfood-assistant-fast",
		"dogfood-assistant-over-limit",
		"dogfood-speed-lead",
		"dogfood-speed-existing",
		"dogfood-speed-new",
		"dogfood-speed-manual",
		"dogfood-speed-revoked",
		"dogfood-speed-undo",
	]
	.into_iter()
	.find(|marker| prompt.contains(marker))
}

fn last_tool_output<'a>(input: &'a Value, call: &str) -> Option<&'a Value> {
	input["input"]
		.as_array()?
		.iter()
		.rev()
		.find(|item| {
			item["call_id"] == call
				&& matches!(
					item["type"].as_str(),
					Some("custom_tool_call_output" | "function_call_output")
				)
		})
		.map(|item| &item["output"])
}

fn tool_output_header(output: &Value) -> Option<&str> {
	output.as_str().or_else(|| output.as_array()?.first()?["text"].as_str())
}

fn running_cell(output: &Value) -> Option<&str> {
	tool_output_header(output)?.lines().next()?.strip_prefix("Script running with cell ID ")
}

fn verified_output(output: Option<&Value>, expected: &str) -> bool {
	let Some(output) = output else { return false };
	let Some(header) = tool_output_header(output)
		.filter(|header| header.lines().next() == Some("Script completed"))
	else {
		return false;
	};

	output.as_array().is_some_and(|parts| parts.iter().skip(1).any(|part| part["text"] == expected))
		|| header.split_once("\nOutput:\n").is_some_and(|(_, text)| text.trim() == expected)
}

fn settings_script(effort: &str, limit: usize) -> String {
	format!(
		r#"
const result = await tools.codex_settings__update({{reasoning_effort:"high", max_concurrent_subagents:4}});
const current = await tools.codex_settings__list({{}});
if (!result.updated || result.saved_as_default || current.reasoning_effort !== "{effort}" || current.max_concurrent_subagents !== {limit}) throw new Error(JSON.stringify({{result,current}}));
text("SESSION_SETTINGS_VERIFIED");
"#
	)
}

fn spawn_child(name: &str, message: &str, tier: Option<&str>) -> Value {
	// The pinned default exposes collaboration directly, including in Code Mode Only.
	let mut args = serde_json::json!({"task_name":name,"message":message,"fork_turns":"none"});

	if let Some(tier) = tier {
		args["service_tier"] = serde_json::json!(tier);
	}

	serde_json::json!({"type":"function_call","namespace":"collaboration","name":"spawn_agent","call_id":name,"arguments":args.to_string()})
}
