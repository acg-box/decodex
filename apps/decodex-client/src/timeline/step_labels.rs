//! Describe completed activity from the public native projection.
use decodex_protocol::{AgentActivityDto, AgentCollaborationDto};
use unicode_segmentation::UnicodeSegmentation;

/// Keep the first sentence in the user's language. Never manufacture a role or a translation.
pub(crate) fn assignment_label(text: &str) -> &str {
	let line = text.trim().lines().next().unwrap_or_default();
	line.split_sentence_bounds().next().unwrap_or_default().trim()
}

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
	Mcp,
	Tool,
}

impl Operation {
	fn from_activity(activity: &AgentActivityDto) -> (Self, Option<&str>) {
		let kind = match activity.kind.as_str() {
			// Use only the public captions, including original labels from saved receipts.
			"commandExecution" =>
				return match activity.label.split_once(' ') {
					Some(("Ran", name)) => (Self::Command, Some(name)),
					Some(("Read", name)) => (Self::Read, Some(name)),
					Some(("Listed", text)) => (Self::List, text.strip_prefix("files in ")),
					Some(("Searched", text)) => (Self::Search, text.strip_prefix("in ")),
					Some(("Reading", _) | ("File", "read")) => (Self::Read, None),
					Some(("Listing", _) | ("File", "listing")) => (Self::List, None),
					Some(("Searching", _) | ("File", "search")) => (Self::Search, None),
					_ => (Self::Command, None),
				},
			"fileChange" => Self::Edit,
			"webSearch" => match activity.label.as_str() {
				"Opening web page" => Self::OpenPage,
				"Finding text on page" => Self::FindInPage,
				_ => Self::WebSearch,
			},
			"mcpToolCall" if activity.detail == "cua_repl/js" => Self::Browser,
			"mcpToolCall" => Self::Mcp,
			_ => Self::Tool,
		};
		(kind, None)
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
			(Self::Mcp, 1) => "called an MCP tool".into(),
			(Self::Mcp, n) => format!("made {n} MCP tool calls"),
			(Self::Tool, 1) => "called a tool".into(),
			(Self::Tool, n) => format!("made {n} tool calls"),
		}
	}
}

pub(super) fn command_icon(activity: &AgentActivityDto) -> &'static str {
	match Operation::from_activity(activity).0 {
		Operation::Read | Operation::List => "document",
		Operation::Search => "activity-search",
		_ => "activity-command",
	}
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
	if activity.kind != "subAgentActivity" || activity.detail == "Subagent" {
		return None;
	}
	let name = activity.detail.rsplit('/').next().filter(|name| !name.is_empty())?;
	if name
		.strip_prefix("work_")
		.is_some_and(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
	{
		return Some(activity.label.clone());
	}
	// Observations outside saved timeline items only carry the projected activity label.
	let event = match collaboration {
		Some(call) => call.tool.strip_prefix("subAgentActivity/")?,
		None => activity.label.as_str(),
	};
	Some(match event {
		"started" | "Subagent started" => format!("Started subagent {name}"),
		"interacted" | "Message sent to subagent" => format!("Sent a message to subagent {name}"),
		"interrupted" | "Subagent interrupted" => format!("Subagent {name} was interrupted"),
		"completed" | "Subagent completed a turn" => format!("Subagent {name} finished its turn"),
		_ => return None,
	})
}

#[cfg(test)]
mod tests {
	use super::*;

	fn activity(kind: &str, label: &str, detail: &str) -> AgentActivityDto {
		serde_json::from_value(serde_json::json!({
			"turn_id": "turn", "item_id": "item", "kind": kind, "status": "completed",
			"label": label, "detail": detail, "duration_ms": null
		}))
		.unwrap()
	}

	#[test]
	fn operation_counts_keep_first_appearance_and_distinguish_browser_calls() {
		let page = activity("webSearch", "Opening web page", "");
		let command = activity("commandExecution", "Command", "Exit code 0");
		let browser = activity("mcpToolCall", "Using tool", "cua_repl/js");
		let other = activity("mcpToolCall", "Using tool", "other/js");
		assert_eq!(
			operation_summary([&page, &command, &command], true),
			"Main agent opened a web page and ran 2 commands"
		);
		assert_eq!(
			operation_summary([&command, &browser, &command, &browser, &command], false),
			"Ran 3 commands and made 2 browser calls"
		);
		assert_eq!(operation_summary([&other], false), "Called an MCP tool");
	}

	#[test]
	fn command_groups_keep_short_names_and_distinguish_native_file_actions() {
		let command = |label| activity("commandExecution", label, "Exit code 0");
		let status = command("Ran git status");
		let diff = command("Ran git diff");
		assert_eq!(operation_summary([&status, &diff], false), "Ran git status and git diff");
		assert_eq!(operation_summary([&status, &status], false), "Ran 2 commands");
		assert_eq!(operation_summary([&status, &diff, &status], false), "Ran 3 commands");
		assert_eq!(
			operation_summary(
				[
					&command("Listed files in src"),
					&command("Read Cargo.toml"),
					&command("File read"),
					&command("Searched in src"),
					&diff
				],
				false
			),
			"Listed src, read files, searched src, and ran git diff"
		);
		assert_eq!(
			operation_summary([&command("Read Cargo.toml"), &command("Read lib.rs")], false),
			"Read Cargo.toml and lib.rs"
		);
	}

	#[test]
	fn web_actions_and_file_edits_count_operations() {
		let search = activity("webSearch", "Searching the web", "");
		let find = activity("webSearch", "Finding text on page", "");
		let edit = activity("fileChange", "Editing files", "3 files");
		assert_eq!(
			operation_summary([&search, &find, &edit], false),
			"Searched the web, searched for text on a page, and made a file edit"
		);
	}

	#[test]
	fn assignment_labels_keep_decimals_and_stop_before_the_example() {
		assert_eq!(assignment_label("Check 2.5 m. Do not edit."), "Check 2.5 m.");
		assert_eq!(assignment_label("核对距离。展签原文：请猜一猜！"), "核对距离。");
		assert_eq!(assignment_label("Check opening times\nOriginal report"), "Check opening times");
	}

	#[test]
	fn subagent_events_preserve_the_native_name_and_prefer_the_recorded_kind() {
		let generated = activity(
			"subAgentActivity",
			"Subagent started",
			"/root/work_b598e6364b5192692f60cf6fe36fc6c9",
		);
		assert_eq!(subagent_label(&generated, None).as_deref(), Some("Subagent started"));
		let event = activity("subAgentActivity", "Subagent started", "/root/parent/pi_baseline");
		assert_eq!(subagent_label(&event, None).as_deref(), Some("Started subagent pi_baseline"));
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
			subagent_label(&event, Some(&call)).as_deref(),
			Some("Subagent pi_baseline finished its turn")
		);
	}
}
