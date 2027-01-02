//! Public activity projection from native item events. Raw arguments and output stay private.
use serde_json::Value;

use crate::agent::{image_generation, managed_tools};
use decodex_protocol::{AgentActivityAction, AgentActivityDto};

pub(crate) fn stored_activity(mut value: Value) -> Option<AgentActivityDto> {
	// Older receipts included a review phase inferred from command text or file paths.
	value.as_object_mut()?.remove("review");

	serde_json::from_value(value).ok()
}

// The original approved call and the Assistant's answer already explain this delivery.
pub(super) fn grok_delivery(item: &Value) -> bool {
	item["type"] == "functionCallOutput"
		&& item["namespace"] == "decodex"
		&& item["name"] == "grok_result"
}

pub(super) fn project(params: &Value, completed: bool) -> Option<AgentActivityDto> {
	let item = &params["item"];

	if grok_delivery(item) {
		return None;
	}

	let kind = item["type"].as_str()?;
	let declined = item["status"] == "declined";
	let sign_in = kind == "mcpToolCall" && completed && authentication_required(item);
	let action = if declined || sign_in { None } else { public_action(item, kind) };
	let status = activity_status(item, kind, completed, declined);
	let label = match kind {
		"commandExecution" if declined => "Command declined".into(),
		"commandExecution" => command_label(action.as_ref(), completed),
		"mcpToolCall" if sign_in => "Sign-in required".into(),
		"mcpToolCall" if item["server"] == "decodex" => decodex_label(item, status, completed),
		_ => activity_label(item, kind, action.as_ref(), completed)?.to_owned(),
	};
	let detail = match kind {
		// Native 0e675021 records the requested duration, not elapsed time.
		"sleep" => item["durationMs"].as_u64().map_or_else(String::new, |ms| {
			if ms < 1_000 {
				format!("Up to {ms}ms")
			} else if ms.is_multiple_of(1_000) {
				format!("Up to {}s", ms / 1_000)
			} else {
				format!("Up to {:.1}s", ms as f64 / 1_000.)
			}
		}),
		"subAgentActivity" => {
			let agent = item["agentThreadId"].as_str()?;
			let path = item["agentPath"].as_str()?;

			if agent.is_empty()
				|| agent.len() > 512
				|| agent.chars().any(char::is_control)
				|| path.is_empty()
				|| path.len() > 512
				|| path.chars().any(char::is_control)
			{
				return None;
			}
			if decodex_core::contains_credential_material(path) {
				"Subagent".into()
			} else {
				path.to_owned()
			}
		},
		"functionCallOutput"
			if item["namespace"] == "collaboration"
				&& matches!(item["name"].as_str(), Some("post" | "read_post")) =>
			format!("collaboration/{}", item["name"].as_str()?),
		"mcpToolCall" | "dynamicToolCall" => {
			let tool = item["tool"].as_str().unwrap_or("Tool");
			let server = item["server"].as_str().or(item["namespace"].as_str());

			server.map_or_else(|| tool.to_owned(), |server| format!("{server}/{tool}"))
		},
		"commandExecution" if !declined =>
			item["exitCode"].as_i64().map_or_else(String::new, |code| {
				// Native 0e675021 uses -1 when no process exit status is available.
				if code == -1 {
					"Exit status unavailable".into()
				} else {
					format!("Exit code {code}")
				}
			}),
		"imageGeneration" => image_generation::quota_detail(item).unwrap_or_default(),
		"fileChange" => item["changes"]
			.as_array()
			.map_or_else(String::new, |changes| format!("{} files", changes.len())),
		_ => String::new(),
	};
	let timestamp =
		|key: &str| params[key].as_u64().or_else(|| item[key].as_u64()).filter(|&ms| ms > 0);
	let start = timestamp("startedAtMs");
	let end = timestamp("completedAtMs");
	let reported = (kind != "sleep").then(|| item["durationMs"].as_u64()).flatten();

	Some(AgentActivityDto {
		action,
		retained_output_lines: (kind == "commandExecution")
			.then(|| item["aggregatedOutput"].as_str())
			.flatten()
			.filter(|text| !decodex_core::contains_credential_material(text))
			.map(|text| text.lines().count() as u64),
		turn_id: params["turnId"].as_str()?.into(),
		item_id: item["id"].as_str()?.into(),
		kind: kind.into(),
		status: status.into(),
		label,
		detail: detail.chars().filter(|c| !c.is_control()).take(160).collect(),
		plugin_id: item["pluginId"]
			.as_str()
			.filter(|id| !id.is_empty() && !decodex_core::contains_credential_material(id))
			.map(|id| id.chars().filter(|c| !c.is_control()).take(160).collect()),
		mcp_progress: None,
		read_only_hint: if kind == "mcpToolCall" { item["readOnlyHint"].as_bool() } else { None },
		native_timestamp_ms: if completed { end } else { start },
		duration_ms: completed
			.then(|| decodex_core::activity_elapsed_ms(kind, status, reported, start, end))
			.flatten(),
	})
}

fn decodex_label(item: &Value, status: &str, completed: bool) -> String {
	match item["tool"].as_str() {
		Some("ask_grok") => match item["arguments"]["kind"].as_str() {
			Some("analysis") => "Grok review",
			Some("research") => "Grok web search",
			Some("x_search") => "Grok X search",
			_ => "Grok",
		}
		.into(),
		Some("agent_read_work") => chat_history_label(item, status),
		Some("work_manage") if item["arguments"]["command"]["operation"] == "write_drafts" => {
			let titles = managed_tools::writer_titles(&item["arguments"]);

			if titles.is_empty() {
				"Independent drafts".into()
			} else if !completed {
				format!("Preparing {}", titles.join(", "))
			} else {
				format!("Drafts from {}", titles.join(", "))
			}
		},
		Some("work_manage") => work_label(item, status),
		Some("work_read") => "Task details".into(),
		_ => "Using tool".into(),
	}
}

fn work_label(item: &Value, status: &str) -> String {
	let command = &item["arguments"]["command"];
	let (running, done) = match command["operation"].as_str() {
		Some("message_thread") => ("Sending request", "Queued request"),
		Some("amend_review") if command["cancel"] == true => ("Stopping review", "Stopped review"),
		Some("amend_review") => ("Updating criteria", "Updated criteria"),
		Some("review_reply") => match command["verdict"].as_str() {
			Some("repair") => ("Requesting changes", "Queued changes"),
			Some("blocked") => ("Checking reply", "Needs attention"),
			_ => ("Checking reply", "Checked reply"),
		},
		Some("merge_drafts") => return "Combine drafts".into(),
		Some("publish_draft") => return "Publish accepted files".into(),
		Some("complete") => return "Delivery review".into(),
		_ => return "Task update".into(),
	};

	if status != "completed" || item["result"]["isError"] == true {
		return running.into();
	}

	match item["result"]["_meta"]["decodex/referenceTitle"].as_str() {
		Some(title) => format!("{done}: {}", decodex_database::bounded_conversation_title(title)),
		None => done.into(),
	}
}

fn chat_history_label(item: &Value, status: &str) -> String {
	let args = &item["arguments"];

	if status == "completed"
		&& let Some(title) = item["result"]["_meta"]["decodex/referenceTitle"].as_str()
	{
		return format!("Read {}", decodex_database::bounded_conversation_title(title));
	}

	let (running, done) = if args["recent"] == true {
		("Listing recent chats", "Listed recent chats")
	} else if args.get("searchTerm").is_some() {
		("Searching chat history", "Searched chat history")
	} else {
		("Reading chat history", "Read chat history")
	};

	match status {
		"running" => running,
		"completed" => done,
		_ => "Chat history",
	}
	.into()
}

fn activity_status(item: &Value, kind: &str, completed: bool, declined: bool) -> &'static str {
	let failed = item["status"] == "failed"
		|| item["success"] == false
		|| item["exitCode"].as_i64().is_some_and(|code| code != 0);

	if kind == "sleep" {
		// A saved SleepItem has no outcome. Do not invent a success or failure.
		if completed { "recorded" } else { "waiting" }
	} else if !completed {
		"running"
	} else if declined {
		// Codex also uses exit code -1 for a command the user declined.
		"declined"
	} else if kind == "commandExecution" && item["exitCode"] == -1 {
		// Native unified exec uses -1 when termination has no observed exit status.
		// A failed collection is not evidence that the command itself exited nonzero.
		"unreported"
	} else if search_exit_without_failure(item) {
		"exited"
	} else if failed {
		"failed"
	} else {
		"completed"
	}
}

fn authentication_required(item: &Value) -> bool {
	if item["status"] != "failed" {
		return false;
	}

	// Native MCP uses a string for local expiry and an array for HTTP challenges.
	// Only project the reconnect signal, never challenge URLs or transport details.
	let valid = |value: &Value| value.as_str().is_some_and(|text| !text.trim().is_empty());
	let challenge = &item["result"]["_meta"]["mcp/www_authenticate"];

	valid(challenge)
		|| challenge.as_array().is_some_and(|values| !values.is_empty() && values.iter().all(valid))
}

// Upstream 71406edb: search exit 1 can mean no matches. Keep the code visible
// without classifying the whole command as a failure or claiming search success.
fn search_exit_without_failure(item: &Value) -> bool {
	item["type"] == "commandExecution"
		&& item["exitCode"] == 1
		&& item["commandActions"]
			.as_array()
			.is_some_and(|actions| actions.iter().any(|action| action["type"] == "search"))
}

// openai/codex f8cc658d and the installed schema expose these fields in live and saved items.
fn public_action(item: &Value, kind: &str) -> Option<AgentActivityAction> {
	Some(match kind {
		"commandExecution" => {
			// A single step can name a target only when the execution has one native action.
			let [action] = item["commandActions"].as_array()?.as_slice() else { return None };

			match action["type"].as_str()? {
				"read" =>
					AgentActivityAction::Read(public_basename(&action["name"]).map(str::to_owned)),
				"listFiles" => AgentActivityAction::ListFiles(
					public_basename(&action["path"]).map(str::to_owned),
				),
				"search" =>
					AgentActivityAction::Search(public_basename(&action["path"]).map(str::to_owned)),
				"unknown" => AgentActivityAction::Command(
					public_basename(&item["scriptPath"])
						.or_else(|| action["command"].as_str().and_then(program_name))?
						.into(),
				),
				_ => return None,
			}
		},
		"webSearch" => match item["action"]["type"].as_str()? {
			"openPage" => AgentActivityAction::OpenPage,
			"findInPage" => AgentActivityAction::FindInPage,
			"search" => AgentActivityAction::WebSearch,
			_ => return None,
		},
		"mcpToolCall" if item["server"] == "cua_repl" && item["tool"] == "js" =>
			AgentActivityAction::Browser,
		"mcpToolCall" => AgentActivityAction::McpTool,
		"subAgentActivity" => match item["kind"].as_str()? {
			"started" => AgentActivityAction::SubagentStarted,
			"interacted" => AgentActivityAction::SubagentInteracted,
			"interrupted" => AgentActivityAction::SubagentInterrupted,
			"completed" => AgentActivityAction::SubagentCompleted,
			_ => return None,
		},
		_ => return None,
	})
}

fn command_label(action: Option<&AgentActivityAction>, completed: bool) -> String {
	let (verb, target, generic) = match action {
		Some(AgentActivityAction::Read(target)) => (
			if completed { "Read" } else { "Reading" },
			target,
			if completed { "File read" } else { "Reading files" },
		),
		Some(AgentActivityAction::ListFiles(target)) => (
			if completed { "Listed files in" } else { "Listing files in" },
			target,
			if completed { "Listed files" } else { "Listing files" },
		),
		Some(AgentActivityAction::Search(target)) => (
			if completed { "Searched in" } else { "Searching in" },
			target,
			if completed { "Searched files" } else { "Searching files" },
		),
		Some(AgentActivityAction::Command(name)) =>
			return if completed { format!("Ran {name}") } else { format!("Running {name}") },
		_ => return if completed { "Command".into() } else { "Running command".into() },
	};

	target.as_deref().map_or_else(|| generic.into(), |name| format!("{verb} {name}"))
}

fn public_basename(path: &Value) -> Option<&str> {
	let name = path.as_str()?.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next()?;

	(!matches!(name, "" | "." | "..")
		&& name.len() <= 96
		&& name.chars().all(|c| c.is_alphanumeric() || " ._+-@()".contains(c))
		&& !decodex_core::contains_credential_material(name))
	.then_some(name)
}

// Codex supplies the unwrapped action. Keep arguments, queries and shell text
// in the on-demand detail. Only include known subcommands as part of a name.
fn program_name(command: &str) -> Option<&str> {
	if command.contains(['\n', '\r', ';', '&', '|', '$', '`', '>', '<']) {
		return None;
	}

	let executable = command.split_ascii_whitespace().next()?;

	if !executable.bytes().all(|b| b.is_ascii_alphanumeric() || b"/._+-".contains(&b)) {
		return None;
	}

	let program = executable.rsplit('/').next()?;

	if program.len() > 64
		|| !program.as_bytes().first()?.is_ascii_alphabetic()
		|| decodex_core::contains_credential_material(program)
	{
		return None;
	}

	let subcommands: &[&str] = match program {
		"git" => &["git status", "git diff", "git log", "git show", "git fetch", "git switch"],
		"cargo" => &["cargo build", "cargo check", "cargo test", "cargo clippy"],
		"npm" => &["npm test", "npm run"],
		_ => return Some(program),
	};

	for &name in subcommands {
		if command.strip_prefix(name).is_some_and(|rest| rest.is_empty() || rest.starts_with(' ')) {
			return Some(name);
		}
	}

	Some(program)
}

fn activity_label(
	item: &Value,
	kind: &str,
	action: Option<&AgentActivityAction>,
	completed: bool,
) -> Option<&'static str> {
	Some(match kind {
		"reasoning" => "Thinking",
		"fileChange" => "Editing files",
		"mcpToolCall" | "dynamicToolCall" => "Using tool",
		"webSearch" => match action {
			Some(AgentActivityAction::OpenPage) => "Opening web page",
			Some(AgentActivityAction::FindInPage) => "Finding text on page",
			_ => "Searching the web",
		},
		"collabAgentToolCall" => {
			let (running, done) = match item["tool"].as_str().unwrap_or_default() {
				"spawnAgent" => ("Starting an agent", "Started an agent"),
				"wait" => ("Waiting for agents", "Waited for agents"),
				"sendMessage" | "sendInput" => ("Messaging an agent", "Sent a message to an agent"),
				"followupTask" => ("Assigning a follow-up", "Assigned a follow-up"),
				"listAgents" => ("Checking agents", "Checked agents"),
				"interruptAgent" => ("Interrupting an agent", "Interrupted an agent"),
				"resumeAgent" => ("Resuming an agent", "Resumed an agent"),
				"closeAgent" => ("Closing an agent", "Closed an agent"),
				_ => return Some("Coordinating agents"),
			};

			match item["status"].as_str() {
				Some("completed") if completed => done,
				Some("interrupted") => "Agent coordination interrupted",
				Some("failed") => "Agent coordination failed",
				_ if !completed => running,
				_ => "Agent coordination",
			}
		},
		"subAgentActivity" => match action? {
			AgentActivityAction::SubagentStarted => "Subagent started",
			AgentActivityAction::SubagentInteracted => "Message sent to subagent",
			AgentActivityAction::SubagentInterrupted => "Subagent interrupted",
			AgentActivityAction::SubagentCompleted => "Subagent completed a turn",
			_ => return None,
		},
		"functionCallOutput" if item["namespace"] == "decodex" && item["name"] == "work_wake" =>
			"Agent update",
		"functionCallOutput" => "Tool result",
		"contextCompaction" => "Compacting context",
		"sleep" => "Wait",
		"imageView" => "Viewing image",
		"imageGeneration" if image_generation::is_quota_failure(item) =>
			"Image generation limit reached",
		"imageGeneration" if completed && image_generation::inline_only(item) =>
			"Image available in chat only",
		"imageGeneration" if completed && item["status"] == "completed" => "Generated image",
		"imageGeneration" => "Generating image",
		_ => return None,
	})
}

#[cfg(test)]
mod tests {
	use crate::agent::{activity, managed_tools, timeline};
	use decodex_protocol::{AgentActivityAction, AgentActivityDto, AgentTimelineContent};

	#[test]
	fn coordination_describes_native_actions_without_claiming_delivery_after_a_wait() {
		for (tool, status, expected) in [
			("wait", "inProgress", "Waiting for agents"),
			("wait", "completed", "Waited for agents"),
			("sendMessage", "failed", "Agent coordination failed"),
			("spawnAgent", "interrupted", "Agent coordination interrupted"),
			("followupTask", "completed", "Assigned a follow-up"),
			("newTool", "completed", "Coordinating agents"),
		] {
			let item = serde_json::json!({"type":"collabAgentToolCall","id":"call","tool":tool,"status":status,"prompt":"private"});
			let row = serde_json::json!({"turnId":"turn","item":item});
			let event = activity::project(&row, status != "inProgress").unwrap();

			assert_eq!(event.label, expected);
			assert!(!serde_json::to_string(&event).unwrap().contains("private"));
		}
	}

	#[test]
	fn a_delivered_title_identifies_the_read_without_copying_output_or_ids() {
		let receipt = managed_tools::tool_success(
			"agent_read_work",
			serde_json::json!({"referenceTitle":"Pier guide","threadId":"private","turns":["private"]}),
		);

		assert!(!serde_json::to_string(&receipt.content).unwrap().contains("Pier guide"));

		let row = serde_json::json!({"turnId":"turn","item":{"id":"call","type":"mcpToolCall",
			"status":"completed","server":"decodex","tool":"agent_read_work","result":receipt}});
		let event = activity::project(&row, true).unwrap();

		assert_eq!(event.label, "Read Pier guide");
		assert!(!serde_json::to_string(&event).unwrap().contains("private"));

		let AgentTimelineContent::Item { activity: Some(saved), .. } =
			timeline::ordinary(&row).unwrap()
		else {
			panic!("history")
		};

		assert_eq!(event, saved);
	}

	#[test]
	fn the_verified_title_distinguishes_queued_requests_and_reviews_in_live_and_saved_steps() {
		for (operation, verdict, done) in [
			("message_thread", "", "Queued request"),
			("review_reply", "accept", "Checked reply"),
			("review_reply", "repair", "Queued changes"),
			("review_reply", "blocked", "Needs attention"),
			("amend_review", "", "Updated criteria"),
		] {
			let result = managed_tools::tool_success(
				"work_manage",
				serde_json::json!({"referenceTitle":"Pier guide","recorded":true}),
			);

			assert!(!serde_json::to_string(&result.content).unwrap().contains("Pier guide"));

			let mut row = serde_json::json!({"turnId":"turn","item":{"id":"call","type":"mcpToolCall",
				"status":"completed","server":"decodex","tool":"work_manage","result":result,
				"arguments":{"command":{"operation":operation,"verdict":verdict,"text":"private","referenceTitle":"private"}}}});
			let event = activity::project(&row, true).unwrap();

			assert_eq!(event.label, format!("{done}: Pier guide"));
			assert!(!serde_json::to_string(&event).unwrap().contains("private"));

			let AgentTimelineContent::Item { activity: Some(saved), .. } =
				timeline::ordinary(&row).unwrap()
			else {
				panic!("history")
			};

			assert_eq!(event, saved);

			row["item"]["status"] = "failed".into();

			assert!(!activity::project(&row, true).unwrap().label.contains(done));
		}
	}

	#[test]
	fn chat_history_labels_keep_private_arguments_out_of_live_and_saved_activity() {
		for (arguments, running, done) in [
			(
				serde_json::json!({"id":"private-work","threadId":"private-thread","cursor":"private-page"}),
				"Reading chat history",
				"Read chat history",
			),
			(
				serde_json::json!({"searchTerm":"private-query","id":"private-work","threadId":"private-thread"}),
				"Searching chat history",
				"Searched chat history",
			),
			(
				serde_json::json!({"recent":true,"cursor":"private-page"}),
				"Listing recent chats",
				"Listed recent chats",
			),
		] {
			for (status, expected) in
				[("inProgress", running), ("completed", done), ("failed", "Chat history")]
			{
				let row = serde_json::json!({"turnId":"turn","item":{"type":"mcpToolCall","id":"call","server":"decodex","tool":"agent_read_work","arguments":arguments,"status":status}});
				let live = activity::project(&row, status != "inProgress").unwrap();
				let AgentTimelineContent::Item { activity: Some(saved), .. } =
					timeline::ordinary(&row).unwrap()
				else {
					panic!("missing chat history activity")
				};

				assert_eq!(saved, live);
				assert_eq!(live.label, expected);
				assert!(!serde_json::to_string(&live).unwrap().contains("private"));
			}
		}
	}

	#[test]
	fn command_titles_only_expose_selected_public_facts() {
		for (actions, expected) in [
			(serde_json::json!([{"type":"read", "name":"src/main.rs"}]), "Read main.rs"),
			(
				serde_json::json!([{"type":"read", "name":"sk-abcdefghijklmnopqrstuvwxyz123456"}]),
				"File read",
			),
			(serde_json::json!([{"type":"read", "name":"file\ntext"}]), "File read"),
			(serde_json::json!([{"type":"listFiles", "path":null}]), "Listed files"),
			(
				serde_json::json!([{"type":"search","path":"repo/src","query":"private"}]),
				"Searched in src",
			),
			(
				serde_json::json!([{"type":"unknown","command":"git status --short"}]),
				"Ran git status",
			),
			(
				serde_json::json!([{"type":"unknown","command":"/usr/bin/python3 -c 'private'"}]),
				"Ran python3",
			),
			(serde_json::json!([{"type":"unknown","command":"git private"}]), "Ran git"),
			(serde_json::json!([{"type":"unknown","command":"TOKEN=private env"}]), "Command"),
			(serde_json::json!([{"type":"unknown","command":"git status && git diff"}]), "Command"),
			(
				serde_json::json!([{"type":"listFiles"}, {"type":"read", "name":"main.rs"}]),
				"Command",
			),
		] {
			let row = serde_json::json!({"turnId":"turn","item":{"type":"commandExecution","id":"item",
				"command":"private","cwd":"/private","commandActions":actions,"exitCode":0}});
			let completed = activity::project(&row, true).unwrap();

			assert_eq!(completed.label, expected);
			assert_eq!(completed.detail, "Exit code 0");
			assert!(!serde_json::to_string(&completed).unwrap().contains("private"));
		}
	}

	#[test]
	fn native_command_facts_survive_live_events_receipts_and_replay() {
		for (actions, expected) in [
			(
				serde_json::json!([{"type":"read","name":"private/tides.csv"}]),
				Some(AgentActivityAction::Read(Some("tides.csv".into()))),
			),
			(
				serde_json::json!([{"type":"read","name":"sk-abcdefghijklmnopqrstuvwxyz123456"}]),
				Some(AgentActivityAction::Read(None)),
			),
			(
				serde_json::json!([{"type":"listFiles","path":"private/notes"}]),
				Some(AgentActivityAction::ListFiles(Some("notes".into()))),
			),
			(
				serde_json::json!([{"type":"search","query":"private","path":null}]),
				Some(AgentActivityAction::Search(None)),
			),
			(
				serde_json::json!([{"type":"unknown","command":"git diff private"}]),
				Some(AgentActivityAction::Command("git diff".into())),
			),
			(serde_json::json!([{"type":"read","name":"private"},{"type":"search"}]), None),
			(serde_json::json!([{"type":"unknown","command":"git diff && cat private"}]), None),
			(serde_json::json!([{"type":"future","name":"private"}]), None),
		] {
			for (status, completed) in [("inProgress", false), ("completed", true)] {
				let row = serde_json::json!({"turnId":"turn","item":{"type":"commandExecution","id":"item",
					"status":status,"command":"private","cwd":"/private","commandActions":actions}});
				let live = activity::project(&row, completed).unwrap();
				let AgentTimelineContent::Item { activity: Some(saved), .. } =
					timeline::ordinary(&row).unwrap()
				else {
					panic!("missing command")
				};
				let receipt = serde_json::to_string(&live).unwrap();

				assert_eq!(live.action, expected);
				assert_eq!(saved, live);
				assert_eq!(serde_json::from_str::<AgentActivityDto>(&receipt).unwrap(), live);
				assert!(!receipt.contains("private") && !receipt.contains("sk-"));
			}
		}
	}

	#[test]
	fn plugin_reads_keep_native_activity_without_inferring_review_progress() {
		let path = "/private/plugins/cache/egm/egm/1.0/agents/accessibility.md";
		let row = serde_json::json!({"turnId":"turn","item":{
			"type":"commandExecution","id":"item","exitCode":0,"pluginId":"egm@egm",
			"command":format!("cat {path}"),
			"commandActions":[{"type":"read","name":"accessibility.md","path":path}]
		}});
		let activity = activity::project(&row, true).unwrap();
		let mut receipt = serde_json::to_value(&activity).unwrap();

		assert_eq!(activity.label, "Read accessibility.md");
		assert_eq!(activity.plugin_id.as_deref(), Some("egm@egm"));
		assert!(receipt.get("review").is_none());

		receipt["review"] = serde_json::json!({"kind":"reviewer","role":"accessibility"});

		assert_eq!(activity::stored_activity(receipt.clone()), Some(activity));

		receipt["unexpected"] = true.into();

		assert!(activity::stored_activity(receipt).is_none());
	}

	#[test]
	fn plugin_scripts_use_native_attribution_without_claiming_declined_work_ran() {
		let mut row = serde_json::json!({"turnId":"turn","item":{"type":"commandExecution","id":"item",
			"scriptPath":"scripts/verify.mjs","commandActions":[{"type":"unknown","command":"node scripts/verify.mjs"}]}});
		let running = activity::project(&row, false).unwrap();

		assert_eq!(running.label, "Running verify.mjs");
		assert_eq!(running.action, Some(AgentActivityAction::Command("verify.mjs".into())));

		row["item"]["status"] = "declined".into();
		row["item"]["exitCode"] = serde_json::json!(-1);

		let declined = activity::project(&row, true).unwrap();

		assert_eq!(declined.label, "Command declined");
		assert_eq!(declined.status, "declined");
		assert!(declined.action.is_none() && declined.detail.is_empty());
		assert!(!serde_json::to_string(&declined).unwrap().contains("verify.mjs"));
	}

	#[test]
	fn inline_image_without_a_save_receipt_does_not_claim_a_local_file() {
		let mut params = serde_json::json!({"turnId":"t","item":{"id":"i","type":"imageGeneration","status":"completed","result":"iVBORw0KGgo="}});

		assert_eq!(activity::project(&params, true).unwrap().label, "Image available in chat only");
		assert_eq!(activity::project(&params, false).unwrap().label, "Generating image");

		for key in ["savedPath", "savedPathUri", "savedPathDisplay", "fileId"] {
			params["item"][key] = "executor-reference".into();

			assert_eq!(activity::project(&params, true).unwrap().label, "Generated image");

			params["item"][key] = serde_json::Value::Null;
		}
	}

	#[test]
	fn command_disclosure_counts_only_native_retained_output() {
		for (text, expected) in [("", 0), ("一行\n", 1), ("one\n\nthree", 3)] {
			let params = serde_json::json!({"turnId":"turn","item":{
				"type":"commandExecution","id":"item","aggregatedOutput":text,
				"originalLineCount":10_000,"status":"completed","exitCode":0
			}});
			let activity = activity::project(&params, true).unwrap();

			assert_eq!(activity.retained_output_lines, Some(expected));
			assert!(!activity.detail.contains(text) || text.is_empty());
		}

		let params = serde_json::json!({"turnId":"turn","item":{
			"type":"commandExecution","id":"item","status":"inProgress"
		}});

		assert_eq!(activity::project(&params, false).unwrap().retained_output_lines, None);
	}

	#[test]
	fn sleep_duration_is_a_request_and_not_a_success_or_elapsed_time() {
		let params = serde_json::json!({"turnId":"turn","item":{"id":"wait","type":"sleep","durationMs":60_000}});

		for (completed, status) in [(false, "waiting"), (true, "recorded")] {
			let activity = activity::project(&params, completed).unwrap();

			assert_eq!(activity.label, "Wait");
			assert_eq!(activity.detail, "Up to 60s");
			assert_eq!(activity.status, status);
			assert_eq!(activity.duration_ms, None);
		}
	}

	#[test]
	fn mcp_attribution_and_advisory_hint_preserve_missing_history() {
		let mut value = serde_json::json!({"turnId":"turn","item":{"type":"mcpToolCall","id":"item","server":"docs","tool":"read","pluginId":"docs@example","readOnlyHint":true}});

		for completed in [false, true] {
			let activity = activity::project(&value, completed).unwrap();

			assert_eq!(activity.plugin_id.as_deref(), Some("docs@example"));
			assert_eq!(activity.read_only_hint, Some(true));
		}
		for (hint, expected) in [
			(serde_json::json!(false), Some(false)),
			(serde_json::Value::Null, None),
			(serde_json::json!("true"), None),
		] {
			value["item"]["readOnlyHint"] = hint;

			assert_eq!(activity::project(&value, true).unwrap().read_only_hint, expected);
		}

		value["item"].as_object_mut().unwrap().remove("pluginId");

		assert!(activity::project(&value, true).unwrap().plugin_id.is_none());

		let old = serde_json::json!({"turn_id":"turn","item_id":"item","kind":"mcpToolCall","status":"completed","label":"Using tool","detail":"docs","duration_ms":null});
		let old: decodex_protocol::AgentActivityDto = serde_json::from_value(old).unwrap();

		assert!(old.action.is_none() && old.plugin_id.is_none() && old.read_only_hint.is_none());
	}

	#[test]
	fn web_action_labels_do_not_expose_raw_parameters() {
		for (kind, action, label) in [
			("search", Some(AgentActivityAction::WebSearch), "Searching the web"),
			("openPage", Some(AgentActivityAction::OpenPage), "Opening web page"),
			("findInPage", Some(AgentActivityAction::FindInPage), "Finding text on page"),
			("other", None, "Searching the web"),
		] {
			let params = serde_json::json!({"turnId":"t","item":{"id":"i","type":"webSearch","action":{"type":kind,"query":"private","url":"private","pattern":"private"}}});
			let activity = activity::project(&params, true).unwrap();

			assert_eq!(activity.action, action);
			assert_eq!(activity::project(&params, false).unwrap().action, action);
			assert_eq!(activity.label, label);
			assert!(activity.detail.is_empty());
			assert_eq!(activity.status, "completed");
			assert!(!serde_json::to_string(&activity).unwrap().contains("private"));
		}
	}

	#[test]
	fn only_the_native_browser_tool_sets_the_browser_action() {
		for (server, tool, expected) in [
			("cua_repl", "js", Some(AgentActivityAction::Browser)),
			("cua_repl", "other", Some(AgentActivityAction::McpTool)),
			("other", "js", Some(AgentActivityAction::McpTool)),
			("cua_repl\n", "js", Some(AgentActivityAction::McpTool)),
		] {
			let row = serde_json::json!({"turnId":"t","item":{"type":"mcpToolCall","id":"tool",
				"server":server,"tool":tool,"arguments":{"code":"private"}}});
			let activity = activity::project(&row, true).unwrap();

			assert_eq!(activity.action, expected);
			assert!(!serde_json::to_string(&activity).unwrap().contains("private"));
		}
	}

	#[test]
	fn mcp_authentication_challenge_is_visible_without_exposing_metadata() {
		let mut value = serde_json::json!({"turnId":"turn","item":{"id":"item","type":"mcpToolCall",
			"server":"docs","tool":"search","status":"failed","result":{"content":[],
			"_meta":{"mcp/www_authenticate":"Bearer PRIVATE"}}}});

		for challenge in [
			serde_json::json!("Bearer PRIVATE"),
			serde_json::json!(["Basic PRIVATE", "Bearer PRIVATE"]),
		] {
			value["item"]["result"]["_meta"]["mcp/www_authenticate"] = challenge;

			let activity = activity::project(&value, true).expect("activity");

			assert_eq!(activity.label, "Sign-in required");
			assert!(activity.action.is_none());
			assert_eq!(activity.status, "failed");
			assert_eq!(activity.detail, "docs/search");
			assert!(!serde_json::to_string(&activity).expect("json").contains("PRIVATE"));
			assert_eq!(activity::project(&value, false).expect("started").label, "Using tool");
		}

		value["item"]["status"] = serde_json::json!("completed");

		assert_eq!(activity::project(&value, true).expect("success").label, "Using tool");

		value["item"]["status"] = serde_json::json!("failed");

		for challenge in [
			serde_json::json!(null),
			serde_json::json!(" "),
			serde_json::json!([]),
			serde_json::json!([1]),
			serde_json::json!({"url":"PRIVATE"}),
		] {
			value["item"]["result"]["_meta"]["mcp/www_authenticate"] = challenge;

			let failed = activity::project(&value, true).expect("other failure");

			assert_eq!(failed.label, "Using tool");
			assert_eq!(failed.action, Some(AgentActivityAction::McpTool));
		}
	}

	#[test]
	fn subagent_projection_rejects_unknown_or_malformed_identity() {
		let good = serde_json::json!({"turnId":"turn","item":{"id":"item","type":"subAgentActivity","kind":"started","agentThreadId":"child","agentPath":"/root/worker"}});

		assert_eq!(
			activity::project(&good, true).unwrap().action,
			Some(AgentActivityAction::SubagentStarted)
		);

		for (field, bad) in [
			("kind", serde_json::json!("future")),
			("agentThreadId", serde_json::json!("")),
			("agentPath", serde_json::json!("x".repeat(513))),
			("agentPath", serde_json::json!("/root/\nworker")),
		] {
			let mut value = good.clone();

			value["item"][field] = bad;

			assert!(activity::project(&value, true).is_none());
		}

		let mut value = good;

		value["item"]["agentPath"] =
			serde_json::json!("Bearer fixture-private-access-token-123456789");

		assert_eq!(activity::project(&value, true).unwrap().detail, "Subagent");
	}

	#[test]
	fn tool_projection_excludes_arguments_and_output() {
		let value = serde_json::json!({"turnId":"turn", "item":{"id":"item", "type":"mcpToolCall", "server":"docs", "tool":"search", "arguments":{"secret":"DO_NOT_SHOW"}, "result":"DO_NOT_SHOW"}});
		let activity = activity::project(&value, false).expect("activity");

		assert_eq!(activity.detail, "docs/search");
		assert!(!serde_json::to_string(&activity).expect("json").contains("DO_NOT_SHOW"));
	}

	#[test]
	fn compaction_and_command_failure_use_native_evidence() {
		let mut value =
			serde_json::json!({"turnId":"turn", "item":{"id":"item", "type":"contextCompaction"}});

		assert_eq!(activity::project(&value, false).expect("start").status, "running");
		assert_eq!(activity::project(&value, true).expect("end").status, "completed");

		value["item"] =
			serde_json::json!({"id":"command", "type":"commandExecution", "exitCode":1});

		assert_eq!(activity::project(&value, true).expect("failed").status, "failed");
		assert_eq!(activity::project(&value, true).unwrap().label, "Command");
		assert_eq!(activity::project(&value, false).unwrap().label, "Running command");

		value["item"]["exitCode"] = serde_json::json!(-1);

		let unavailable = activity::project(&value, true).unwrap();

		assert_eq!(unavailable.status, "unreported");
		assert_eq!(unavailable.detail, "Exit status unavailable");

		value["item"]["status"] = serde_json::json!("failed");

		assert_eq!(activity::project(&value, true).unwrap().status, "unreported");

		value["item"]["exitCode"] = serde_json::json!(2);

		assert_eq!(activity::project(&value, true).unwrap().status, "failed");

		value["item"]["status"] = serde_json::json!("completed");
		value["item"]["exitCode"] = serde_json::json!(0);

		assert_eq!(activity::project(&value, true).unwrap().status, "completed");

		value["item"]["type"] = serde_json::json!("agentMessage");

		assert!(activity::project(&value, true).is_none());
	}

	#[test]
	fn search_exit_one_keeps_the_code_without_marking_activity_failed() {
		for (actions, code, expected) in [
			(serde_json::json!([{"type":"search"}]), 1, "exited"),
			(serde_json::json!([{"type":"read"},{"type":"search"}]), 1, "exited"),
			(serde_json::json!([{"type":"search"}]), 2, "failed"),
			(serde_json::json!([{"type":"read"}]), 1, "failed"),
			(serde_json::json!([]), 1, "failed"),
		] {
			let value = serde_json::json!({"turnId":"turn","item":{"id":"command","type":"commandExecution","status":"failed","exitCode":code,"commandActions":actions}});
			let activity = activity::project(&value, true).unwrap();

			assert_eq!(activity.status, expected);
			assert_eq!(activity.detail, format!("Exit code {code}"));
			assert_eq!(activity::project(&value, false).unwrap().status, "running");
		}
	}
}
