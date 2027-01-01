//! Offer only explicit, current decisions to the user. Read the original decision by
//! identity for saved Work. Later decisions affect suggestions, never old requirements.
use rusqlite::Connection;

use crate::works::{self, SqliteStore, StoreError, WORK_PAGE_SIZE, error};
use decodex_core::work::{RetainedMethod, WorkPortfolio};

// Rank before filtering: a retirement removes an earlier Keep. Inconclusive trials have
// no decision. A correction to this delivery requires fresh confirmation of the method.
const METHODS: &str = r"
WITH decisions AS (
	SELECT f.id,f.work_id,f.record_json,f.rowid AS seq,f.result_id,f.requirements_id,
		w.title,w.requirements_id AS current_revision,r.expected,m.scope,m.proposed,
		json_extract(f.record_json,'$.feedback.decision.choice') AS choice,
		row_number() OVER (PARTITION BY m.feedback_id ORDER BY f.rowid DESC) AS latest
	FROM works w JOIN work_feedback f ON f.work_id=w.id
	JOIN work_review_points r ON r.id=f.review_id JOIN work_method_checks m ON m.review_id=r.id
	WHERE w.owner_agent_id=?1 AND w.project_id IS ?2 AND (?3 IS NULL OR w.id=?3)
		AND json_extract(f.record_json,'$.feedback.decision.choice') IN('keep','narrow','retire')
)
SELECT id,work_id,title,json_extract(record_json,'$.observed_on'),
	CASE WHEN choice='narrow' THEN json_extract(record_json,'$.feedback.decision.scope') ELSE scope END,
	expected,proposed,json_extract(record_json,'$.source')
FROM decisions d WHERE choice IN('keep','narrow') AND (?4 IS NULL OR d.id=?4)
	AND (?5 OR (latest=1 AND requirements_id=current_revision AND NOT EXISTS(
		SELECT 1 FROM work_feedback n WHERE n.work_id=d.work_id AND n.requirements_id=d.requirements_id
		AND n.result_id=d.result_id AND n.requires_review=1 AND n.rowid>d.seq
	)))
ORDER BY seq DESC LIMIT ?6";

impl SqliteStore {
	/// Recent choices for one local new-goal form. No Agent tool lists these suggestions.
	pub async fn retained_methods(
		&self,
		owner: String,
		project: Option<String>,
	) -> Result<Vec<RetainedMethod>, StoreError> {
		self.run(move |c| {
			let mut choices = methods(c, &owner, project.as_deref(), None, None, false)?;
			// Leave room for the query envelope and escaped user text on the local socket.
			let mut remaining = 192 * 1024_usize;

			choices.retain(|method| {
				let Ok(size) = serde_json::to_vec(method).map(|b| b.len()) else {
					return false;
				};
				let Some(rest) = remaining.checked_sub(size) else {
					return false;
				};

				remaining = rest;

				true
			});

			Ok(choices)
		})
		.await
	}
}

pub(super) fn check(
	c: &Connection,
	owner: &str,
	project: Option<&str>,
	id: &str,
) -> Result<(), StoreError> {
	if methods(c, owner, project, None, Some(id), false)?.is_empty() {
		return Err(works::invalid(
			"This method is no longer available for this owner and project. Check the original review.",
		));
	}

	Ok(())
}

pub(super) fn read(
	c: &Connection,
	p: &mut WorkPortfolio,
	actor: Option<&str>,
) -> Result<(), StoreError> {
	let [w] = p.works.as_slice() else { return Ok(()) };
	let owner = &w.owner_agent_id;
	let project = w.project_id.as_deref();

	if actor.is_none() && !p.feedback.is_empty() {
		p.retained_methods = methods(c, owner, project, Some(&w.id), None, false)?;
	}
	if actor.is_none_or(|a| a == owner)
		&& let Some(id) = w.requirements.method_decision()
	{
		p.method_origin = methods(c, owner, project, None, Some(id), true)?.pop();
	}

	Ok(())
}

fn methods(
	c: &Connection,
	owner: &str,
	project: Option<&str>,
	work: Option<&str>,
	id: Option<&str>,
	history: bool,
) -> Result<Vec<RetainedMethod>, StoreError> {
	let mut statement = c.prepare(METHODS).map_err(error::sqlite_error)?;
	let limit = if id.is_some() {
		1
	} else if work.is_some() {
		WORK_PAGE_SIZE
	} else {
		8
	};
	let rows = statement
		.query_map(rusqlite::params![owner, project, work, id, history, limit as i64], |r| {
			Ok(RetainedMethod {
				feedback_id: r.get(0)?,
				work_id: r.get(1)?,
				owner_agent_id: owner.into(),
				project_id: project.map(str::to_owned),
				title: r.get(2)?,
				observed_on: r.get(3)?,
				scope: r.get(4)?,
				criterion: r.get(5)?,
				prior_example: r.get(6)?,
				source: r.get(7)?,
			})
		})
		.map_err(error::sqlite_error)?;

	rows.collect::<Result<Vec<_>, _>>().map_err(|e| error::sqlite_error(e).into())
}
