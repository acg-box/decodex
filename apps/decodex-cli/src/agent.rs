//! Agent work client over the same-UID service protocol.

use std::{
	fmt::Write as _,
	fs::{self, File},
	io::Read as _,
	path::{Path, PathBuf},
};

mod work;
use clap::Subcommand;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::{CommandOutput, OutputFormat};
use decodex_protocol::{
	AgentAccountQuotaRecovery, AgentActionDto, AgentClient, AgentCommandResponse,
	AgentRequestResult, AgentSnapshotDto, AgentSnapshotResult, AgentStartDto, ConversationModel,
	ConversationReasoningEffort, ConversationWorkingDirectory, EntityId, HistoryText,
	IdempotencyKey, MAX_AGENT_DEPENDENCIES, MAX_AGENT_PENDING_EVENTS, MAX_AGENT_SNAPSHOT_BYTES,
	MAX_AGENT_WORK_ITEMS, MAX_HISTORY_INLINE_BYTES, PermissionMode, WireText,
};

/// Explicit Agent operations. Execution stays inside the service.
#[derive(Clone, Debug, Eq, PartialEq, Subcommand)]
pub enum AgentCommand {
	/// Find work by title, project or status. Supply --id for exact evidence.
	Work(work::Lookup),
	/// Apply one authorized Work command from a JSON file as the local user.
	WorkManage {
		#[arg(long)]
		agent_id: String,
		#[arg(long)]
		command_file: PathBuf,
		#[arg(long)]
		idempotency_key: Option<String>,
	},
	/// Save one independent duty from an AgentWake JSON file.
	/// Set watch_work_id on a recurring check to run only when the Agent's own Work changes.
	Schedule {
		#[arg(long)]
		agent_id: String,
		#[arg(long)]
		wake_file: PathBuf,
		#[arg(long)]
		idempotency_key: Option<String>,
	},
	/// Cancel one scheduled duty. Already delivered work keeps its authority.
	CancelSchedule {
		#[arg(long)]
		agent_id: String,
		#[arg(long)]
		wake_id: String,
		#[arg(long)]
		idempotency_key: Option<String>,
	},
	/// Initialize the built-in Assistant without sending a message or starting a model turn.
	AssistantInit {
		#[arg(long)]
		agent_id: String,
		#[arg(long)]
		idempotency_key: Option<String>,
	},
	/// Apply one typed Assistant command from a JSON file, including optional RAGFlow settings.
	Assistant {
		#[arg(long)]
		agent_id: String,
		#[arg(long)]
		command_file: PathBuf,
		#[arg(long)]
		idempotency_key: Option<String>,
	},
	/// Discard an unused local draft; refuses conversations with a thread or history.
	DiscardEmpty {
		#[arg(long)]
		work_id: String,
		#[arg(long)]
		idempotency_key: Option<String>,
	},
	/// Cancel one pending model-capacity retry shown in history or status.
	CancelRetry {
		#[arg(long)]
		work_id: String,
		#[arg(long)]
		event_id: i64,
		#[arg(long)]
		idempotency_key: Option<String>,
	},
	/// Show the complete bounded work graph and undisposed event metadata.
	Status,
	/// Inspect one unresolved request before answering it.
	Request {
		#[arg(long)]
		event_id: i64,
	},
	/// Submit an explicit JSON response to one exact pending request.
	Answer {
		#[arg(long)]
		work_id: String,
		#[arg(long)]
		event_id: i64,
		#[arg(long)]
		idempotency_key: Option<String>,
		response_json: String,
	},
	/// Start or reconnect an Agent with an explicit model and execution directory.
	Start {
		#[arg(long)]
		model: String,
		#[arg(long)]
		/// Omit to inherit native reasoning configuration.
		effort: Option<String>,
		#[arg(long)]
		cwd: String,
		#[arg(long)]
		root_id: String,
		#[arg(long)]
		account_id: Option<String>,
		#[arg(long, conflicts_with = "full_access")]
		read_only: bool,
		/// Permit full host access without approval prompts for this Agent.
		#[arg(long, conflicts_with = "read_only")]
		full_access: bool,
		#[arg(long)]
		idempotency_key: Option<String>,
		prompt: String,
	},
	/// Send input to the existing Agent.
	Send {
		#[arg(long)]
		root_id: String,
		#[arg(long)]
		idempotency_key: Option<String>,
		text: String,
	},
	/// Interrupt one exact acknowledged turn.
	Interrupt {
		#[arg(long)]
		work_id: String,
		#[arg(long)]
		turn_id: String,
		#[arg(long)]
		idempotency_key: Option<String>,
	},
	/// Deliver an automation result with its source-owned event identity.
	Ingest {
		#[arg(long)]
		work_id: String,
		#[arg(long)]
		source_event_id: String,
		#[arg(long)]
		idempotency_key: Option<String>,
		#[arg(required_unless_present = "file", conflicts_with = "file")]
		payload: Option<String>,
		#[arg(long, conflicts_with = "payload")]
		file: Option<PathBuf>,
	},
}

pub async fn execute(
	command: AgentCommand,
	output: OutputFormat,
	root: Option<&Path>,
	profile: Option<&str>,
	expected_server_id: Option<&str>,
) -> CommandOutput {
	if let AgentCommand::Work(query) = command {
		return work::read(query, output, root, profile, expected_server_id).await;
	}
	if let AgentCommand::Request { event_id } = command {
		return execute_request(event_id, output, root, profile, expected_server_id).await;
	}

	if !matches!(command, AgentCommand::Status) {
		return execute_mutation(command, output, root, profile, expected_server_id).await;
	}

	let result = match crate::load_client_profile(root, profile, expected_server_id) {
		Ok(profile) => AgentClient::new(profile).query().await,
		Err(error) => Err(error),
	};
	let (document, text, exit_code) = match result {
		Ok(mut result) => {
			let mut text = String::new();
			let exit_code = match &mut result {
				AgentSnapshotResult::Available(snapshot) => {
					// Keep task excerpts out of status reports and redirected CLI logs.
					write_snapshot_summary(&mut text, snapshot);

					for edge in &snapshot.dependencies {
						let _ = writeln!(
							text,
							"{} depends on {}",
							safe(&edge.work_item_id),
							safe(&edge.depends_on_id)
						);
					}
					for event in &snapshot.pending_events {
						let _ = writeln!(
							text,
							"pending {} | {} | {} | {} | delivery claimed: {}",
							event.id,
							safe(&event.work_item_id),
							safe(&event.event_kind),
							safe(&event.source_event_id),
							event.delivery_claimed
						);
					}

					0
				},
				AgentSnapshotResult::Unavailable => {
					text.push_str("Agent work store is unavailable.");

					1
				},
				AgentSnapshotResult::AccountQuotaRecovery(recovery) => {
					text.push_str(match recovery {
						AgentAccountQuotaRecovery::Unavailable =>
							"Could not verify the Agent account's usage limits. Check Accounts in Decodex.",
						AgentAccountQuotaRecovery::Exhausted =>
							"The Agent account has reached its usage limit. Check Accounts in Decodex.",
					});

					1
				},
				AgentSnapshotResult::CapacityExceeded {
					work_items,
					dependencies,
					pending_events,
				} => {
					let _ = write!(
						text,
						"Agent snapshot exceeds the complete-response bounds: {work_items} work items, {dependencies} dependencies, {pending_events} pending events. Limits: {MAX_AGENT_WORK_ITEMS} items, {MAX_AGENT_DEPENDENCIES} dependencies, {MAX_AGENT_PENDING_EVENTS} events, {MAX_AGENT_SNAPSHOT_BYTES} encoded bytes. No partial graph was returned."
					);

					1
				},
			};

			(
				serde_json::json!({"schema":"decodex/agent-cli/1","command":"agent status","result":result}),
				text,
				exit_code,
			)
		},
		Err(failure) => (
			serde_json::json!({"schema":"decodex/agent-cli/1","command":"agent status","failure":failure}),
			format!("Agent query failed: {failure}"),
			1,
		),
	};

	CommandOutput {
		text: if output == OutputFormat::Json {
			serde_json::to_string_pretty(&document).expect("typed Agent output")
		} else {
			text.trim_end().to_owned()
		},
		exit_code,
		error_stream: output == OutputFormat::Human && exit_code != 0,
	}
}

fn write_snapshot_summary(text: &mut String, snapshot: &mut AgentSnapshotDto) {
	snapshot.assignment_previews.clear();

	let _ = writeln!(
		text,
		"Agent work: {} items, {} dependencies, {} pending events",
		snapshot.work_items.len(),
		snapshot.dependencies.len(),
		snapshot.pending_events.len()
	);

	if snapshot.work_items.is_empty() {
		text.push_str("No Agent work has been recorded.\n");
	}

	for item in &snapshot.work_items {
		let _ = writeln!(
			text,
			"{} | {:?} | {:?} | {:?} | {}",
			safe(&item.id),
			item.kind,
			item.status,
			item.dispatch_state,
			safe(&item.title)
		);

		if let Some(parent) = &item.parent_goal_id {
			let _ = writeln!(text, "  parent: {}", safe(parent));
		}
		if let Some(thread) = &item.codex_thread_id {
			let _ = writeln!(text, "  thread: {}", safe(thread));
		}
		if let Some(turn) = &item.active_turn_id {
			let _ = writeln!(text, "  turn: {}", safe(turn));
		}
		if let Some(time) = item.next_check_at_micros {
			let _ = writeln!(text, "  next check (Unix microseconds): {time}");
		}
	}
}

fn safe(value: &str) -> String {
	value.chars().flat_map(char::escape_default).collect()
}

fn wire_identity(value: String) -> Result<WireText, &'static str> {
	if value.is_empty() || value.len() > 512 || value.chars().any(char::is_control) {
		return Err("invalid turn or source event identity");
	}

	WireText::new(value).map_err(|_| "invalid turn or source event identity")
}

fn prepare(command: AgentCommand) -> Result<(AgentActionDto, IdempotencyKey), &'static str> {
	let identity =
		|value: String| EntityId::new(value).map_err(|_| "invalid work or account identity");
	let (action, key) = match command {
		AgentCommand::Schedule { agent_id, wake_file, idempotency_key } => {
			let wake = read_json_command(
				&wake_file,
				"Could not read scheduled duty file",
				"Scheduled duty exceeds 64 KiB",
				"Invalid scheduled duty JSON",
			)?;

			(AgentActionDto::ScheduleWake { agent_id: identity(agent_id)?, wake }, idempotency_key)
		},
		AgentCommand::CancelSchedule { agent_id, wake_id, idempotency_key } => (
			AgentActionDto::CancelWake {
				agent_id: identity(agent_id)?,
				wake_id: identity(wake_id)?,
			},
			idempotency_key,
		),
		AgentCommand::AssistantInit { agent_id, idempotency_key } =>
			(AgentActionDto::CreateAssistant { agent_id: identity(agent_id)? }, idempotency_key),
		AgentCommand::Assistant { agent_id, command_file, idempotency_key } => {
			let command = read_json_command(
				&command_file,
				"Could not read Assistant command file",
				"Assistant command exceeds 64 KiB",
				"Invalid Assistant command JSON",
			)?;

			(
				AgentActionDto::ManageAssistant { agent_id: identity(agent_id)?, command },
				idempotency_key,
			)
		},
		AgentCommand::DiscardEmpty { work_id, idempotency_key } =>
			(AgentActionDto::DiscardEmptyWork { work_id: identity(work_id)? }, idempotency_key),
		AgentCommand::CancelRetry { work_id, event_id, idempotency_key } => {
			if event_id <= 0 {
				return Err("retry cancellation requires a positive event identity");
			}

			(
				AgentActionDto::CancelCapacityRetry { work_id: identity(work_id)?, event_id },
				idempotency_key,
			)
		},
		AgentCommand::Answer { work_id, event_id, idempotency_key, response_json } =>
			(answer_action(work_id, event_id, response_json)?, idempotency_key),
		AgentCommand::Start {
			model,
			effort,
			cwd,
			root_id,
			account_id,
			read_only,
			full_access,
			idempotency_key,
			prompt,
		} => (
			AgentActionDto::Start(AgentStartDto {
				root_id: identity(root_id)?,
				prompt: input_text(prompt)?,
				model: ConversationModel::new(model).map_err(|_| "invalid model")?,
				effort: effort
					.map(|effort| {
						ConversationReasoningEffort::new(effort)
							.map_err(|_| "invalid reasoning effort")
					})
					.transpose()?,
				cwd: ConversationWorkingDirectory::new(cwd)
					.map_err(|_| "execution directory must be an absolute bounded path")?,
				account_id: account_id.map(identity).transpose()?,
				permission_mode: if full_access {
					PermissionMode::FullAccess
				} else if read_only {
					PermissionMode::ReadOnly
				} else {
					PermissionMode::AskForApproval
				},
			}),
			idempotency_key,
		),
		AgentCommand::Send { root_id, idempotency_key, text: input } => (
			AgentActionDto::Send { root_id: identity(root_id)?, text: input_text(input)? },
			idempotency_key,
		),
		AgentCommand::Interrupt { work_id, turn_id, idempotency_key } => (
			AgentActionDto::Interrupt {
				work_id: identity(work_id)?,
				turn_id: wire_identity(turn_id)?,
			},
			idempotency_key,
		),
		AgentCommand::Ingest { work_id, source_event_id, idempotency_key, payload, file } => {
			let payload = match (payload, file) {
				(Some(payload), None) => payload,
				(None, Some(path)) => read_result_file(path)?,
				_ => return Err("supply result text or one result file"),
			};

			(
				AgentActionDto::AutomationResult {
					work_id: identity(work_id)?,
					source_event_id: wire_identity(source_event_id)?,
					payload: input_text(payload)?,
				},
				idempotency_key,
			)
		},
		AgentCommand::WorkManage { agent_id, command_file, idempotency_key } => {
			let command = read_json_command(
				&command_file,
				"Could not read Work command file",
				"Work command exceeds 64 KiB",
				"Invalid Work command JSON",
			)?;
			(AgentActionDto::ManageWork { agent_id: identity(agent_id)?, command }, idempotency_key)
		},
		AgentCommand::Work(_) | AgentCommand::Status | AgentCommand::Request { .. } => {
			return Err("query is not a mutation");
		},
	};

	Ok((action, command_key(key)?))
}

fn read_json_command<T>(
	path: &Path,
	read_error: &'static str,
	size_error: &'static str,
	invalid_json: &'static str,
) -> Result<T, &'static str>
where
	T: DeserializeOwned,
{
	let bytes = fs::read(path).map_err(|_| read_error)?;

	if bytes.len() > 65_536 {
		return Err(size_error);
	}

	serde_json::from_slice(&bytes).map_err(|_| invalid_json)
}

fn input_text(value: String) -> Result<HistoryText, &'static str> {
	if value.trim().is_empty() {
		return Err("input text must not be empty");
	}

	HistoryText::new(value).map_err(|_| "input text exceeds the protocol limit")
}

fn answer_action(
	work_id: String,
	event_id: i64,
	response_json: String,
) -> Result<AgentActionDto, &'static str> {
	if event_id <= 0
		|| !serde_json::from_str::<Value>(&response_json).is_ok_and(|value| value.is_object())
	{
		return Err("answer requires a positive event identity and a JSON response object");
	}

	Ok(AgentActionDto::Respond {
		work_id: EntityId::new(work_id).map_err(|_| "invalid work or account identity")?,
		event_id,
		response_json: HistoryText::new(response_json)
			.map_err(|_| "input text exceeds the protocol limit")?,
	})
}

fn read_result_file(path: PathBuf) -> Result<String, &'static str> {
	if !fs::metadata(&path).map_err(|_| "cannot inspect result file")?.is_file() {
		return Err("result source must be a regular file");
	}

	let file = File::open(path).map_err(|_| "cannot read result file")?;

	if !file.metadata().map_err(|_| "cannot inspect result file")?.is_file() {
		return Err("result source must be a regular file");
	}

	let mut payload = String::new();

	file.take((MAX_HISTORY_INLINE_BYTES + 1) as u64)
		.read_to_string(&mut payload)
		.map_err(|_| "result file must contain UTF-8 text")?;

	Ok(payload)
}

fn command_key(key: Option<String>) -> Result<IdempotencyKey, &'static str> {
	let key = match key {
		Some(key) => key,
		None => {
			let mut bytes = [0_u8; 16];

			File::open("/dev/urandom")
				.and_then(|mut source| source.read_exact(&mut bytes))
				.map_err(|_| "cannot generate command identity")?;

			let mut key = String::from("agent-");

			for byte in bytes {
				let _ = write!(key, "{byte:02x}");
			}

			key
		},
	};

	IdempotencyKey::new(key).map_err(|_| "invalid idempotency key")
}

async fn execute_request(
	event_id: i64,
	output: OutputFormat,
	root: Option<&Path>,
	profile: Option<&str>,
	expected_server_id: Option<&str>,
) -> CommandOutput {
	let result = match crate::load_client_profile(root, profile, expected_server_id) {
		Ok(profile) => AgentClient::new(profile).request(event_id).await,
		Err(error) => Err(error),
	};
	let (document, text, exit_code) = match result {
		Ok(result) => match &result {
			AgentRequestResult::Available { event_id, work_id, method, request_json } => (
				serde_json::json!(result),
				format!(
					"Request {event_id} | {} | {}\n{}\n",
					safe(work_id),
					safe(method),
					safe(request_json.as_str())
				),
				0,
			),
			AgentRequestResult::Unavailable =>
				(serde_json::json!(result), "Request unavailable or no longer pending.\n".into(), 1),
			// The high-level client assembles transport pages before returning.
			AgentRequestResult::Page { .. } => (
				serde_json::json!({"error": "Incomplete request response"}),
				"Request unavailable: incomplete request response.\n".into(),
				1,
			),
		},
		Err(error) => (
			serde_json::json!({"error":format!("{error:?}")}),
			format!("Request unavailable: {error:?}\n"),
			1,
		),
	};

	CommandOutput {
		text: match output {
			OutputFormat::Json => format!("{document}\n"),
			OutputFormat::Human => text,
		},
		error_stream: false,
		exit_code,
	}
}

async fn execute_mutation(
	command: AgentCommand,
	output: OutputFormat,
	root: Option<&Path>,
	profile: Option<&str>,
	expected_server_id: Option<&str>,
) -> CommandOutput {
	let prepared = prepare(command);
	let (document, text, exit_code) = match prepared {
		Err(error) => (
			serde_json::json!({"schema":"decodex/agent-cli/1","error":error}),
			format!("Agent command rejected locally: {error}"),
			2,
		),
		Ok((action, key)) => {
			let result = match crate::load_client_profile(root, profile, expected_server_id) {
				Ok(profile) => AgentClient::new(profile).execute(action, key.clone()).await,
				Err(error) => Err(error),
			};
			let (text, exit_code) = match &result {
				Ok(AgentCommandResponse::Accepted { work_id }) =>
					(format!("Agent command accepted for {}.", safe(work_id.as_str())), 0),
				Ok(AgentCommandResponse::Rejected { error }) =>
					(format!("Agent command rejected: {error:?}"), 1),
				Ok(AgentCommandResponse::PotentiallyDispatched { failure }) => (
					format!(
						"Agent command may have been accepted: {failure}. Inspect agent status before sending more work; no retry was sent."
					),
					1,
				),
				Err(failure) => (format!("Agent command was not dispatched: {failure}"), 1),
			};
			let document = match result {
				Ok(result) => {
					serde_json::json!({"schema":"decodex/agent-cli/1","idempotency_key":key,"result":result})
				},
				Err(failure) => {
					serde_json::json!({"schema":"decodex/agent-cli/1","idempotency_key":key,"failure":failure})
				},
			};

			(document, format!("{text}\nCommand identity: {}", safe(key.as_str())), exit_code)
		},
	};

	CommandOutput {
		text: if output == OutputFormat::Json {
			serde_json::to_string_pretty(&document).expect("typed Agent output")
		} else {
			text
		},
		exit_code,
		error_stream: output == OutputFormat::Human && exit_code != 0,
	}
}

#[cfg(test)]
mod tests {
	use std::io::Write as _;

	use clap::Parser as _;

	use crate::{Cli, Command, OutputFormat};

	#[test]
	fn assistant_init_creates_an_idle_identity_without_input() {
		let cli =
			Cli::try_parse_from(["decodex", "agent", "assistant-init", "--agent-id", "assistant"])
				.unwrap();
		let Command::Agent(command) = cli.command else { panic!("Agent command") };

		assert!(
			matches!(super::prepare(command).unwrap().0, decodex_protocol::AgentActionDto::CreateAssistant {agent_id} if agent_id.as_str()=="assistant")
		);
	}

	#[test]
	fn cancel_retry_command_binds_exact_work_and_event() {
		let cli = Cli::try_parse_from([
			"decodex",
			"agent",
			"cancel-retry",
			"--work-id",
			"worker",
			"--event-id",
			"7",
		])
		.unwrap();
		let Command::Agent(command) = cli.command else {
			panic!("Agent command");
		};

		assert!(
			matches!(super::prepare(command).unwrap().0,decodex_protocol::AgentActionDto::CancelCapacityRetry {work_id,event_id:7} if work_id.as_str()=="worker")
		);
		assert!(
			super::prepare(super::AgentCommand::CancelRetry {
				work_id: "worker".into(),
				event_id: 0,
				idempotency_key: None
			})
			.is_err()
		);
	}

	#[test]
	fn agent_answer_binds_event_and_rejects_non_object_responses() {
		let cli = Cli::try_parse_from(["decodex", "agent", "request", "--event-id", "7"]).unwrap();

		assert!(matches!(
			cli.command,
			Command::Agent(super::AgentCommand::Request { event_id: 7 })
		));

		for (event_id, response, valid) in [
			(7, "{\"decision\":\"decline\"}", true),
			(0, "{}", false),
			(7, "[]", false),
			(7, "invalid", false),
		] {
			let result = super::prepare(super::AgentCommand::Answer {
				work_id: "worker".into(),
				event_id,
				idempotency_key: Some("answer-7".into()),
				response_json: response.into(),
			});

			assert_eq!(result.is_ok(), valid);

			if let Ok((action, _)) = result {
				assert!(
					matches!(action, decodex_protocol::AgentActionDto::Respond { event_id: 7, work_id, .. } if work_id.as_str() == "worker")
				);
			}
		}
	}

	#[test]
	fn agent_status_is_a_read_only_cli_command_with_structured_output() {
		let cli = Cli::try_parse_from(["decodex", "--output", "json", "agent", "status"]).unwrap();

		assert_eq!(cli.output, OutputFormat::Json);
		assert!(matches!(cli.command, Command::Agent(super::AgentCommand::Status)));
		assert!(Cli::try_parse_from(["decodex", "agent", "run"]).is_err());
	}

	#[test]
	fn agent_start_without_effort_inherits_native_configuration() {
		let cli = Cli::try_parse_from([
			"decodex",
			"agent",
			"start",
			"--model",
			"model",
			"--cwd",
			"/tmp",
			"--root-id",
			"personal",
			"--read-only",
			"Plan work",
		])
		.unwrap();
		let Command::Agent(command) = cli.command else { panic!("Agent command") };
		let (action, _) = super::prepare(command).unwrap();

		assert!(
			matches!(action,decodex_protocol::AgentActionDto::Start(start) if start.effort.is_none())
		);
	}

	#[test]
	fn agent_mutations_parse_exact_model_turn_and_source_identity() {
		let cli = Cli::try_parse_from([
			"decodex",
			"agent",
			"start",
			"--model",
			"gpt-6-astra",
			"--effort",
			"medium",
			"--cwd",
			"/tmp",
			"--root-id",
			"personal",
			"--read-only",
			"Plan my work",
		])
		.unwrap();
		let Command::Agent(command) = cli.command else {
			panic!("Agent command");
		};
		let (action, key) = super::prepare(command).unwrap();

		assert!(key.as_str().starts_with("agent-"));
		assert!(
			matches!(action, decodex_protocol::AgentActionDto::Start(start) if start.model.as_str() == "gpt-6-astra" && start.effort == Some(decodex_protocol::ConversationReasoningEffort::Medium) && start.permission_mode == decodex_protocol::PermissionMode::ReadOnly)
		);

		for args in [
			vec!["decodex", "agent", "send", "--root-id", "personal", "Next task"],
			vec!["decodex", "agent", "interrupt", "--work-id", "worker", "--turn-id", "turn-one"],
			vec![
				"decodex",
				"agent",
				"ingest",
				"--work-id",
				"goal",
				"--source-event-id",
				"source-one",
				"Result",
			],
		] {
			let cli = Cli::try_parse_from(args).unwrap();
			let Command::Agent(command) = cli.command else {
				panic!("Agent command");
			};

			assert!(super::prepare(command).is_ok());
		}

		assert!(
			Cli::try_parse_from(["decodex", "agent", "interrupt", "--work-id", "worker"]).is_err()
		);
		assert!(
			Cli::try_parse_from(["decodex", "agent", "start", "--root-id", "personal", "Hello"])
				.is_err()
		);
	}

	#[test]
	fn command_bounds_fail_before_connect_and_preserve_explicit_key() {
		let cli = Cli::try_parse_from([
			"decodex",
			"agent",
			"send",
			"--root-id",
			"personal",
			"--idempotency-key",
			"exact-once",
			"Hello",
		])
		.unwrap();
		let Command::Agent(command) = cli.command else {
			panic!("Agent command");
		};

		assert_eq!(super::prepare(command).unwrap().1.as_str(), "exact-once");
		assert!(
			super::prepare(super::AgentCommand::Send {
				root_id: "personal".into(),
				idempotency_key: None,
				text: "x".repeat(decodex_protocol::MAX_HISTORY_INLINE_BYTES + 1)
			})
			.is_err()
		);
		assert!(
			super::prepare(super::AgentCommand::Send {
				root_id: "personal".into(),
				idempotency_key: None,
				text: " ".into()
			})
			.is_err()
		);
	}

	#[test]
	fn full_access_requires_an_explicit_flag_and_conflicts_with_read_only() {
		let base = [
			"decodex",
			"agent",
			"start",
			"--model",
			"gpt-6-astra",
			"--effort",
			"medium",
			"--cwd",
			"/tmp",
			"--root-id",
			"personal",
			"Hello",
		];
		let default = Cli::try_parse_from(base).unwrap();
		let Command::Agent(command) = default.command else {
			panic!("Agent command");
		};

		assert!(
			matches!(super::prepare(command).unwrap().0, decodex_protocol::AgentActionDto::Start(start) if start.permission_mode == decodex_protocol::PermissionMode::AskForApproval)
		);

		let mut args = base.to_vec();

		args.push("--full-access");

		let full = Cli::try_parse_from(args.clone()).unwrap();
		let Command::Agent(command) = full.command else {
			panic!("Agent command");
		};

		assert!(
			matches!(super::prepare(command).unwrap().0, decodex_protocol::AgentActionDto::Start(start) if start.permission_mode == decodex_protocol::PermissionMode::FullAccess)
		);

		args.push("--read-only");

		assert!(Cli::try_parse_from(args).is_err());
	}

	#[test]
	fn automation_result_file_is_bounded_before_connection() {
		let mut file = tempfile::NamedTempFile::new().unwrap();

		file.write_all(&vec![b'x'; decodex_protocol::MAX_HISTORY_INLINE_BYTES + 1]).unwrap();

		let command = super::AgentCommand::Ingest {
			work_id: "goal".into(),
			source_event_id: "source-event".into(),
			idempotency_key: Some("one-result".into()),
			payload: None,
			file: Some(file.path().to_owned()),
		};

		assert!(super::prepare(command).is_err());
	}
}
