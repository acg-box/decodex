//! Explicit Work reads use the desktop service and never start a model.
use super::{AgentClient, CommandOutput, EntityId, OutputFormat, Path, Value};
use decodex_protocol::work::{WorkFilter, WorkPage, WorkPortfolio, WorkQuery};
use std::fmt::Write as _;

#[derive(Clone, Debug, Eq, PartialEq, clap::Args)]
pub struct Lookup {
	/// Read one Work and its authorized evidence.
	#[arg(long, conflicts_with_all=["search","project","filter","after"])]
	id: Option<String>,
	/// Match literal text in the title.
	#[arg(long)]
	search: Option<String>,
	/// Limit the list to this project ID.
	#[arg(long)]
	project: Option<String>,
	/// Select all, decision, inputs, open, blocked, paused, completed, cancelled, review, ready or
	/// waiting.
	#[arg(long, value_parser=parse_filter)]
	filter: Option<WorkFilter>,
	/// Continue from next_after in the previous response.
	#[arg(long)]
	after: Option<String>,
}

fn parse_filter(raw: &str) -> Result<WorkFilter, String> {
	serde_json::from_value(Value::String(raw.into())).map_err(|e| e.to_string())
}

fn plain(s: &str) -> String {
	s.chars().flat_map(char::escape_debug).collect()
}

fn summary(page: &WorkPage) -> String {
	let mut text = String::new();
	for work in &page.works {
		let _ = writeln!(text, "{}  {}  ({:?})", plain(&work.id), plain(&work.title), work.next);
		let _ = writeln!(
			text,
			"  Owner {}  Requirements {}",
			plain(&work.owner_agent_id),
			plain(&work.requirements_id)
		);
		if let Some(question) = work.question.as_deref() {
			let _ = writeln!(text, "  Question  {}", plain(question));
		}
		if let Some(reason) = work.reason.as_deref() {
			let _ = writeln!(text, "  {}", plain(reason));
		}
		if let Some(condition) = work.resume_condition.as_deref() {
			let _ = writeln!(text, "  Resume when {}", plain(condition));
		}
	}
	if let Some(next) = page.next_after.as_deref() {
		let _ = writeln!(text, "Next page (--after {})", plain(next));
	}
	if text.is_empty() {
		return "No matching Work.".into();
	}
	text.trim_end().to_owned()
}

fn detail(p: &WorkPortfolio) -> String {
	let work = &p.works[0];
	let mut text = format!(
		"{} ({:?})\n{}\nCompletion criteria  {}\nOwner {}  Requirements {}",
		plain(&work.title),
		work.state,
		plain(&work.requirements.goal),
		plain(&work.requirements.criteria),
		plain(&work.owner_agent_id),
		plain(&work.requirements.id)
	);
	for link in &p.links {
		let direction = if link.downstream { "Used by" } else { "Input" };
		let _ = write!(
			text,
			"\n{}  {} ({:?})  {}",
			direction,
			plain(&link.related_title),
			link.state,
			plain(&link.id)
		);
	}
	for gate in &p.input_gates {
		let _ = write!(
			text,
			"\nRequired check  {}",
			gate.check_id.as_deref().map(plain).unwrap_or_else(|| "Pending".into())
		);
	}
	for checked in &p.input_checks {
		let _ =
			write!(text, "\nInput check {}  {}", plain(&checked.id), plain(&checked.assessment));
	}
	for choice in &p.decisions {
		let _ = write!(
			text,
			"\nQuestion {} ({})  {}",
			plain(&choice.id),
			plain(&choice.requirements_id),
			plain(&choice.question)
		);
		if let Some(answer) = &choice.answer {
			let _ = write!(text, "\nAnswer  {}", plain(answer));
		}
	}
	for delivery in &p.acceptances {
		let reviewer = if delivery.by_user { "user" } else { "owner" };
		let _ = write!(
			text,
			"\nAccepted {} by {} (Unix microseconds {})  {}\nCriteria  {}",
			plain(&delivery.requirements.id),
			reviewer,
			delivery.accepted_at_micros,
			plain(&delivery.assessment.summary),
			plain(&delivery.requirements.criteria)
		);
	}
	for check in &p.reuses {
		let _ = write!(
			text,
			"\nChecked Result {}  {}",
			plain(&check.result_id),
			plain(&check.assessment)
		);
	}
	for result in &p.results {
		let _ = write!(text, "\nResult {}  {}", plain(&result.id), plain(&result.summary));
	}
	if let Some(assessment) = &work.assessment
		&& !p.acceptances.iter().any(|a| a.requirements.id == work.requirements.id)
	{
		let _ = write!(text, "\nAssessment  {}", plain(&assessment.summary));
	}
	text
}

async fn query(client: AgentClient, query: Lookup) -> Result<(Value, String), String> {
	if let Some(id) = query.id {
		let id = EntityId::new(id).map_err(|_| "Invalid Work ID.")?;
		let result = client
			.work_detail(id)
			.await
			.map_err(|_| "Work changed or is unavailable. Read the list again.")?;
		Ok((serde_json::json!(result), detail(&result)))
	} else {
		let filter = WorkQuery {
			search: query.search.unwrap_or_default(),
			project_id: query.project,
			filter: query.filter.unwrap_or_default(),
			after: query.after,
		};
		if !filter.is_valid() {
			return Err("Invalid Work query.".into());
		}
		let page = client
			.work_page(filter)
			.await
			.map_err(|e| e.to_string())?
			.ok_or("Work changed or is unavailable. Read the first page again.")?;
		Ok((serde_json::json!(page), summary(&page)))
	}
}

pub(super) async fn read(
	lookup: Lookup,
	output: OutputFormat,
	root: Option<&Path>,
	profile: Option<&str>,
	server: Option<&str>,
) -> CommandOutput {
	let result = match crate::load_client_profile(root, profile, server) {
		Ok(profile) => query(AgentClient::new(profile), lookup).await,
		Err(error) => Err(error.to_string()),
	};
	let (data, text, exit_code) = match result {
		Ok((data, text)) => (data, text, 0),
		Err(message) => (serde_json::json!({"error":message}), message, 1),
	};
	CommandOutput {
		text: if output == OutputFormat::Json {
			serde_json::to_string_pretty(&data).expect("Work JSON")
		} else {
			text
		},
		exit_code,
		error_stream: output == OutputFormat::Human && exit_code != 0,
	}
}
