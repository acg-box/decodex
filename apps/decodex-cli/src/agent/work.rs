//! Explicit Work reads use the desktop service and never start a model.
use std::fmt::Write as _;

use clap::Args;

use crate::agent::{AgentClient, CommandOutput, EntityId, OutputFormat, Path, Value};
use decodex_protocol::work::{
	FeedbackKind, MethodDecision, WorkFilter, WorkPage, WorkPortfolio, WorkQuery,
};

#[derive(Clone, Debug, Eq, PartialEq, Args)]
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
	/// Select all, decision, due, inputs, open, blocked, paused, completed, cancelled, review,
	/// ready or waiting.
	#[arg(long, value_parser=parse_filter)]
	filter: Option<WorkFilter>,
	/// Continue from next_after in the previous response.
	#[arg(long)]
	after: Option<String>,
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

		if let Some(due) = work.review_due_on.as_deref() {
			let _ = writeln!(text, "  Review due  {}", plain(due));
		}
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

		if let Some(feedback_id) = &link.changed_feedback_id {
			let _ = write!(text, "\nReview new evidence  {}", plain(feedback_id));
		}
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

	write_reviews(&mut text, p);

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

fn write_reviews(text: &mut String, p: &WorkPortfolio) {
	for r in &p.review_points {
		let status = if r.feedback_id.is_some() {
			"Reviewed"
		} else if r.cancelled_at_micros.is_some() {
			"Cancelled"
		} else if r.due {
			"Due"
		} else {
			"Planned"
		};
		let _ = write!(
			text,
			"\nReview {} ({status})  {}\nRequirements {}  Result {}\nExpected  {}",
			plain(&r.point.id),
			plain(&r.point.review_on),
			plain(&r.point.requirements_id),
			plain(&r.point.result_id),
			plain(&r.point.expected)
		);

		if let Some(m) = &r.point.methods {
			let _ = write!(
				text,
				"\nBased on feedback  {}\nCase  {}\nScope  {}\nCurrent method  {}\nProposed method  {}",
				plain(&m.feedback_id),
				plain(&m.case_name),
				plain(&m.scope),
				plain(&m.baseline),
				plain(&m.proposed)
			);
		}
	}
	for f in &p.feedback {
		let label = match &f.feedback {
			FeedbackKind::Outcome { review_id, comparison } =>
				format!("Review {} ({comparison:?})", plain(review_id)),
			FeedbackKind::Methods { review_id, result, decision } => {
				let decision = match decision {
					MethodDecision::Undecided => "Undecided".to_string(),
					MethodDecision::Keep => "Keep".into(),
					MethodDecision::Narrow { scope } => format!("Narrow to {}", plain(scope)),
					MethodDecision::Retire => "Retire".into(),
				};

				format!("Method comparison {} ({result:?})  {decision}", plain(review_id))
			},
			FeedbackKind::Preference => "Preference".into(),
			FeedbackKind::Observation => "Observed outcome".into(),
			FeedbackKind::Correction => "Correction".into(),
		};
		let _ = write!(
			text,
			"\n{label}  {}\nFeedback {}  Requirements {}  Result {}\nFinding  {}",
			plain(&f.observed_on),
			plain(&f.id),
			plain(&f.requirements_id),
			plain(&f.result_id),
			plain(&f.finding)
		);

		if let Some(source) = &f.source {
			let _ = write!(text, "\nSource  {}", plain(source));
		}
	}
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
