//! Describe completed activity from the public native projection.
use unicode_segmentation::UnicodeSegmentation;

use decodex_protocol::{AgentActivityAction, AgentActivityDto, AgentCollaborationDto};

const GROK_REQUEST: &str = "decodex/ask_grok";

#[derive(PartialEq)]
enum Operation {
	Command,
	Read,
	List,
	Search,
	Edit,
	OpenPage,
	WebSearch,
	FindInPage,
	Browser,
	ChatHistory,
	Mcp,
	Tool,
}
impl Operation {
	fn from_activity(activity: &AgentActivityDto) -> (Self, Option<&str>) {
		// Old receipts without native actions keep the category of the original item.
		match (activity.kind.as_str(), activity.action.as_ref()) {
			("commandExecution", Some(AgentActivityAction::Command(name))) =>
				(Self::Command, Some(name)),
			("commandExecution", Some(AgentActivityAction::Read(name))) =>
				(Self::Read, name.as_deref()),
			("commandExecution", Some(AgentActivityAction::ListFiles(name))) =>
				(Self::List, name.as_deref()),
			("commandExecution", Some(AgentActivityAction::Search(name))) =>
				(Self::Search, name.as_deref()),
			("commandExecution", _) => (Self::Command, None),
			("fileChange", _) => (Self::Edit, None),
			("webSearch", Some(AgentActivityAction::OpenPage)) => (Self::OpenPage, None),
			("webSearch", Some(AgentActivityAction::FindInPage)) => (Self::FindInPage, None),
			("webSearch", _) => (Self::WebSearch, None),
			("mcpToolCall", Some(AgentActivityAction::Browser)) => (Self::Browser, None),
			("mcpToolCall", _) if activity.detail == "decodex/agent_read_work" =>
				(Self::ChatHistory, None),
			("mcpToolCall", _) => (Self::Mcp, None),
			_ => (Self::Tool, None),
		}
	}

	fn phrase(&self, count: usize, names: [Option<&str>; 2]) -> String {
		// A short target is more useful than a count when adjacent rows fold.
		let named = |verb: &str| match (count, names) {
			(1, [Some(a), _]) if a.len() <= 32 => Some(format!("{verb} {a}")),
			(2, [Some(a), Some(b)]) if a != b && a.len() + b.len() <= 40 =>
				Some(format!("{verb} {a} and {b}")),
			_ => None,
		};

		match (self, count) {
			(Self::Command, 1) => named("ran").unwrap_or_else(|| "ran a command".into()),
			(Self::Command, n) => named("ran").unwrap_or_else(|| format!("ran {n} commands")),
			(Self::Read, 1) => named("read").unwrap_or_else(|| "read a file".into()),
			(Self::Read, _) => named("read").unwrap_or_else(|| "read files".into()),
			(Self::List, _) => named("listed").unwrap_or_else(|| "listed files".into()),
			(Self::Search, _) => named("searched").unwrap_or_else(|| "searched files".into()),
			(Self::Edit, 1) => "made a file edit".into(),
			(Self::Edit, n) => format!("made {n} file edits"),
			(Self::OpenPage, 1) => "opened a web page".into(),
			(Self::OpenPage, n) => format!("opened {n} web pages"),
			(Self::WebSearch, 1) => "searched the web".into(),
			(Self::WebSearch, n) => format!("ran {n} web searches"),
			(Self::FindInPage, 1) => "searched for text on a page".into(),
			(Self::FindInPage, n) => format!("ran {n} in-page searches"),
			(Self::Browser, 1) => "made a browser call".into(),
			(Self::Browser, n) => format!("made {n} browser calls"),
			// A call can search, list recent chats or read another page of the same chat.
			(Self::ChatHistory, _) => "checked chat history".into(),
			(Self::Mcp, 1) => "called an MCP tool".into(),
			(Self::Mcp, n) => format!("made {n} MCP tool calls"),
			(Self::Tool, 1) => "called a tool".into(),
			(Self::Tool, n) => format!("made {n} tool calls"),
		}
	}
}

/// Keep the first sentence in the user's language. Never manufacture a role or a translation.
pub(crate) fn assignment_label(text: &str) -> &str {
	let line = text.trim().lines().next().unwrap_or_default();

	line.split_sentence_bounds().next().unwrap_or_default().trim()
}

pub(super) fn command_icon(activity: &AgentActivityDto) -> &'static str {
	match Operation::from_activity(activity).0 {
		Operation::Read | Operation::List => "document",
		Operation::Search => "activity-search",
		_ => "activity-command",
	}
}

pub(super) fn activity_duration(activity: &AgentActivityDto) -> Option<u64> {
	// Only the request or event has finished. The delegated work can still be running.
	match (activity.kind.as_str(), activity.detail.as_str()) {
		("subAgentActivity", _) | ("mcpToolCall", GROK_REQUEST) => None,
		_ => activity.duration_ms,
	}
}

pub(super) fn activity_title(activity: &AgentActivityDto) -> &str {
	if activity.kind == "mcpToolCall"
		&& matches!(
			activity.detail.as_str(),
			"decodex/work_manage" | "decodex/work_read" | "decodex/agent_read_work" | GROK_REQUEST
		) {
		return &activity.label;
	}

	let show_tool = match activity.kind.as_str() {
		// A failed call without an identified action can carry a sign-in warning,
		// including in receipts that predate the structured action.
		"mcpToolCall" =>
			activity.status != "failed"
				|| matches!(
					activity.action,
					Some(AgentActivityAction::Browser | AgentActivityAction::McpTool)
				),
		"dynamicToolCall" => true,
		_ => false,
	};

	if show_tool && !activity.detail.is_empty() { &activity.detail } else { &activity.label }
}

pub(super) fn operation_summary<'a>(
	activities: impl IntoIterator<Item = &'a AgentActivityDto>,
	main_agent: bool,
) -> String {
	// Keep the order in which each kind first appeared. Count events, not affected files.
	let mut counts: Vec<(Operation, usize, [Option<&str>; 2])> = Vec::new();

	for activity in activities {
		let (operation, name) = Operation::from_activity(activity);

		if let Some((_, count, names)) = counts.iter_mut().find(|(kind, ..)| *kind == operation) {
			if *count == 1 {
				names[1] = name;
			}

			*count += 1;
		} else {
			counts.push((operation, 1, [name, None]));
		}
	}

	let mut summary = String::new();

	for (i, (operation, count, names)) in counts.iter().enumerate() {
		summary.push_str(match i {
			0 if main_agent => "Main agent ",
			0 => "",
			_ if counts.len() == 2 => " and ",
			_ if i == counts.len() - 1 => ", and ",
			_ => ", ",
		});
		summary.push_str(&operation.phrase(*count, *names));
	}

	if let Some(first) = summary.get_mut(..1) {
		first.make_ascii_uppercase();
	}

	summary
}

pub(super) fn subagent_label(
	activity: &AgentActivityDto,
	collaboration: Option<&AgentCollaborationDto>,
) -> Option<String> {
	if activity.kind != "subAgentActivity" {
		return None;
	}

	// Only a native absolute AgentPath can supply a name. Redaction text cannot.
	let name =
		activity.detail.strip_prefix('/')?.rsplit('/').next().filter(|name| !name.is_empty())?;

	if name
		.strip_prefix("work_")
		.is_some_and(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
	{
		return Some(activity.label.clone());
	}

	// Live observations can arrive before the saved collaboration item.
	let event = collaboration.map(|call| call.tool.as_str());

	Some(match (event, activity.action.as_ref()) {
		(Some("subAgentActivity/started"), _)
		| (None, Some(AgentActivityAction::SubagentStarted)) => format!("Started subagent {name}"),
		(Some("subAgentActivity/interacted"), _)
		| (None, Some(AgentActivityAction::SubagentInteracted)) =>
			format!("Sent a message to subagent {name}"),
		(Some("subAgentActivity/interrupted"), _)
		| (None, Some(AgentActivityAction::SubagentInterrupted)) =>
			format!("Subagent {name} was interrupted"),
		(Some("subAgentActivity/completed"), _)
		| (None, Some(AgentActivityAction::SubagentCompleted)) =>
			format!("Subagent {name} finished its turn"),
		_ => return None,
	})
}

#[cfg(test)]
mod tests {
	use crate::timeline::step_labels::{
		self, AgentActivityAction, AgentActivityDto, AgentCollaborationDto,
	};

	fn activity(kind: &str, label: &str, detail: &str) -> AgentActivityDto {
		serde_json::from_value(serde_json::json!({
			"turn_id": "turn", "item_id": "item", "kind": kind, "status": "completed",
			"label": label, "detail": detail, "duration_ms": null
		}))
		.unwrap()
	}

	fn action(kind: &str, action: AgentActivityAction) -> AgentActivityDto {
		AgentActivityDto { action: Some(action), ..activity(kind, "操作已完成", "") }
	}

	#[test]
	fn operation_counts_keep_first_appearance_and_distinguish_browser_calls() {
		let page = action("webSearch", AgentActivityAction::OpenPage);
		let command = activity("commandExecution", "Command", "Exit code 0");
		let browser = action("mcpToolCall", AgentActivityAction::Browser);
		let other = activity("mcpToolCall", "Using tool", "cua_repl/js");

		assert_eq!(
			step_labels::operation_summary([&page, &command, &command], true),
			"Main agent opened a web page and ran 2 commands"
		);
		assert_eq!(
			step_labels::operation_summary(
				[&command, &browser, &command, &browser, &command],
				false
			),
			"Ran 3 commands and made 2 browser calls"
		);
		assert_eq!(step_labels::operation_summary([&other], false), "Called an MCP tool");
	}

	#[test]
	fn chat_history_groups_do_not_count_pages_as_chats() {
		let read = activity("mcpToolCall", "Read chat history", "decodex/agent_read_work");
		let other = activity("mcpToolCall", "Using tool", "other/agent_read_work");

		assert_eq!(step_labels::operation_summary([&read, &read], false), "Checked chat history");
		assert_eq!(
			step_labels::operation_summary([&read, &other], false),
			"Checked chat history and called an MCP tool"
		);
		assert_eq!(step_labels::activity_title(&read), "Read chat history");
		assert_eq!(step_labels::activity_title(&other), "other/agent_read_work");
	}

	#[test]
	fn grok_shows_the_operation_without_timing_the_approval_as_the_result() {
		let mut request = activity("mcpToolCall", "Grok X search", "decodex/ask_grok");

		request.duration_ms = Some(7_100);

		assert_eq!(step_labels::activity_title(&request), "Grok X search");
		assert_eq!(step_labels::activity_duration(&request), None);

		request.detail = "other/ask_grok".into();

		assert_eq!(step_labels::activity_title(&request), "other/ask_grok");
		assert_eq!(step_labels::activity_duration(&request), Some(7_100));

		request.kind = "subAgentActivity".into();

		assert_eq!(step_labels::activity_duration(&request), None);
	}

	#[test]
	fn tool_titles_preserve_sign_in_warnings_without_matching_prose() {
		let mut call = activity("mcpToolCall", "请登录", "maps/find");

		call.status = "failed".into();

		assert_eq!(step_labels::activity_title(&call), "请登录");

		call.action = Some(AgentActivityAction::McpTool);

		assert_eq!(step_labels::activity_title(&call), "maps/find");

		call.action = None;
		call.status = "running".into();

		assert_eq!(step_labels::activity_title(&call), "maps/find");

		let unrelated = activity("commandExecution", "Using tool", "Exit code 0");

		assert_eq!(step_labels::activity_title(&unrelated), "Using tool");
	}

	#[test]
	fn command_groups_keep_short_names_and_distinguish_native_file_actions() {
		let command = |fact| action("commandExecution", fact);
		let status = command(AgentActivityAction::Command("git status".into()));
		let diff = command(AgentActivityAction::Command("git diff".into()));
		let cargo = command(AgentActivityAction::Read(Some("Cargo.toml".into())));
		let lib = command(AgentActivityAction::Read(Some("lib.rs".into())));

		assert_eq!(
			step_labels::operation_summary([&status, &diff], false),
			"Ran git status and git diff"
		);
		assert_eq!(step_labels::operation_summary([&status, &status], false), "Ran 2 commands");
		assert_eq!(
			step_labels::operation_summary([&status, &diff, &status], false),
			"Ran 3 commands"
		);
		assert_eq!(
			step_labels::operation_summary(
				[
					&command(AgentActivityAction::ListFiles(Some("src".into()))),
					&cargo,
					&command(AgentActivityAction::Read(None)),
					&command(AgentActivityAction::Search(Some("src".into()))),
					&diff
				],
				false
			),
			"Listed src, read files, searched src, and ran git diff"
		);
		assert_eq!(
			step_labels::operation_summary([&cargo, &lib], false),
			"Read Cargo.toml and lib.rs"
		);
	}

	#[test]
	fn captions_cannot_supply_or_override_actions_targets_or_icons() {
		let mut read =
			action("commandExecution", AgentActivityAction::Read(Some("tides.csv".into())));
		let search = action("commandExecution", AgentActivityAction::Search(None));
		let mut page = action("webSearch", AgentActivityAction::OpenPage);

		for caption in ["Ran other", "Read another.csv", "已找到文本", ""] {
			read.label = caption.into();
			page.label = caption.into();

			assert_eq!(step_labels::command_icon(&read), "document");
			assert_eq!(step_labels::command_icon(&search), "activity-search");
			assert_eq!(
				step_labels::operation_summary([&read, &search, &page], false),
				"Read tides.csv, searched files, and opened a web page"
			);
		}

		let old = activity("commandExecution", "Read another.csv", "");
		let web = activity("webSearch", "Opening web page", "");

		assert_eq!(step_labels::command_icon(&old), "activity-command");
		assert_eq!(
			step_labels::operation_summary([&old, &web], false),
			"Ran a command and searched the web"
		);
	}

	#[test]
	fn web_actions_and_file_edits_count_operations() {
		let search = action("webSearch", AgentActivityAction::WebSearch);
		let find = action("webSearch", AgentActivityAction::FindInPage);
		let edit = activity("fileChange", "Editing files", "3 files");

		assert_eq!(
			step_labels::operation_summary([&search, &find, &edit], false),
			"Searched the web, searched for text on a page, and made a file edit"
		);
	}

	#[test]
	fn assignment_labels_keep_decimals_and_stop_before_the_example() {
		assert_eq!(step_labels::assignment_label("Check 2.5 m. Do not edit."), "Check 2.5 m.");
		assert_eq!(step_labels::assignment_label("核对距离。展签原文：请猜一猜！"), "核对距离。");
		assert_eq!(
			step_labels::assignment_label("Check opening times\nOriginal report"),
			"Check opening times"
		);
	}

	#[test]
	fn subagent_events_preserve_the_native_name_and_prefer_the_recorded_kind() {
		let generated = activity(
			"subAgentActivity",
			"Subagent started",
			"/root/work_b598e6364b5192692f60cf6fe36fc6c9",
		);

		assert_eq!(
			step_labels::subagent_label(&generated, None).as_deref(),
			Some("Subagent started")
		);

		let mut event =
			activity("subAgentActivity", "Subagent started", "/root/parent/pi_baseline");

		assert_eq!(step_labels::subagent_label(&event, None), None);

		event.label = "已完成".into();
		event.action = Some(AgentActivityAction::SubagentStarted);

		assert_eq!(
			step_labels::subagent_label(&event, None).as_deref(),
			Some("Started subagent pi_baseline")
		);

		let call = AgentCollaborationDto {
			model: None,
			reasoning_effort: None,
			results: vec![],
			sender_thread_id: "parent".into(),
			receiver_thread_ids: vec!["child".into()],
			tool: "subAgentActivity/completed".into(),
			status: "completed".into(),
			prompt: String::new(),
		};

		assert_eq!(
			step_labels::subagent_label(&event, Some(&call)).as_deref(),
			Some("Subagent pi_baseline finished its turn")
		);

		event.detail = "已隐藏名称".into();

		assert_eq!(step_labels::subagent_label(&event, Some(&call)), None);
	}
}
