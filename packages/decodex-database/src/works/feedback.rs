//! A review records an observation. It never changes an acceptance, permission or dispatch.
use std::cmp::Reverse;

use rusqlite::{Connection, OptionalExtension as _};

use crate::works::{self, StoreError, error, overview};
use decodex_core::work::{
	Comparison, FeedbackKind, MethodCheck, MethodDecision, MethodResult, ReviewPoint,
	SavedReviewPoint, WorkCard, WorkCommand, WorkFeedback, WorkPortfolio,
};

// Resolve the same receipt on the local list and on a specific delivery. Look up
// only the visible owners' reply links, once per owner rather than once per row.
const SELECTED: &str = "WITH visible AS (
	SELECT id,owner_agent_id FROM works WHERE id IN (SELECT value FROM json_each(?1))
)";
const PROPOSALS: &str = "
	proposals AS (
	    SELECT l.id, w.id AS work_id, l.payload
	    FROM (SELECT DISTINCT owner_agent_id FROM visible) owner
	    CROSS JOIN agent_inbox_events l ON l.work_item_id=owner.owner_agent_id
	        AND l.event_kind='assistant_internal_work_link'
	    JOIN visible w ON w.id=json_extract(l.payload,'$.draft.work_id')
	        AND w.owner_agent_id=l.work_item_id
	    WHERE NOT EXISTS(SELECT 1 FROM work_feedback f
	        WHERE f.id=json_extract(l.payload,'$.draft.id') AND f.work_id=w.id
	          AND f.requirements_id=json_extract(l.payload,'$.draft.requirements_id')
	          AND f.result_id=json_extract(l.payload,'$.draft.result_id'))
	)";

pub(super) fn apply(
	c: &Connection,
	actor: &str,
	command: WorkCommand,
	user: bool,
) -> Result<(), StoreError> {
	if !user {
		return Err(works::invalid("Only the user can plan reviews or record feedback."));
	}

	match command {
		WorkCommand::PlanReview { point } => plan(c, actor, point),
		WorkCommand::RecordFeedback { entry } => record(c, actor, entry),
		WorkCommand::CancelReview { work_id, requirements_id, review_id } => {
			let n = c
				.execute(
					"UPDATE work_review_points SET cancelled_at_micros=max(created_at_micros,?4)
                WHERE id=?1 AND work_id=?2 AND requirements_id=?3 AND cancelled_at_micros IS NULL
                AND EXISTS(SELECT 1 FROM works WHERE id=?2 AND owner_agent_id=?5)
                AND NOT EXISTS(SELECT 1 FROM work_feedback WHERE review_id=?1)",
					rusqlite::params![
						review_id,
						work_id,
						requirements_id,
						crate::unix_micros()?,
						actor
					],
				)
				.map_err(error::sqlite_error)?;

			if n != 1 {
				return Err(works::conflict());
			}

			Ok(())
		},
		_ => Err(works::conflict()),
	}
}

pub(super) fn validate(
	c: &Connection,
	actor: &str,
	entry: &WorkFeedback,
) -> Result<(), StoreError> {
	accepted(c, actor, &entry.work_id, &entry.requirements_id, &entry.result_id)?;

	works::text(&entry.id, 512)?;
	works::text(&entry.finding, 16_384)?;

	date(c, &entry.observed_on, true)?;

	if let Some(source) = &entry.source {
		works::text(source, 4_096)?;
	} else if !matches!(
		entry.feedback,
		FeedbackKind::Preference
			| FeedbackKind::Outcome { comparison: Comparison::Unknown, .. }
			| FeedbackKind::Methods { result: MethodResult::Unknown, .. }
	) {
		return Err(works::invalid("Include the source for this observation or correction."));
	}

	Ok(())
}

// The caller supplies visible IDs and owners, either for one page or for a local search.
pub(super) fn previews_sql() -> String {
	format!(
		"WITH {PROPOSALS}, latest AS (
		    SELECT p.work_id, MAX(p.id) AS id FROM proposals p JOIN works w ON w.id=p.work_id
		    WHERE w.state='completed' AND w.requirements_id=json_extract(p.payload,'$.draft.requirements_id')
		    GROUP BY p.work_id)
		SELECT w.id AS preview_work_id, substr(json_extract(e.payload,'$.draft.finding'),1,192) AS draft_preview,
		       substr(json_extract(w.assessment_json,'$.summary'),1,192) AS delivery_preview
		FROM works w LEFT JOIN latest ON latest.work_id=w.id
		LEFT JOIN agent_inbox_events e ON e.id=latest.id WHERE w.id IN (SELECT id FROM visible)
		AND w.state='completed' AND w.requirements_id=json_extract(w.assessment_json,'$.requirements_id')"
	)
}

pub(super) fn preview(c: &Connection, cards: &mut [WorkCard]) -> Result<(), StoreError> {
	if cards.is_empty() {
		return Ok(());
	}

	let ids = works::encode(&cards.iter().map(|w| &w.id).collect::<Vec<_>>())?;
	let sql = format!("{SELECTED} SELECT * FROM ({})", previews_sql());
	let mut stmt = c.prepare_cached(&sql).map_err(error::sqlite_error)?;
	let mut rows = stmt.query([ids]).map_err(error::sqlite_error)?;

	while let Some(row) = rows.next().map_err(error::sqlite_error)? {
		let id: String = row.get(0).map_err(error::sqlite_error)?;

		if let Some(card) = cards.iter_mut().find(|w| w.id == id) {
			card.draft_preview = row.get(1).map_err(error::sqlite_error)?;
			card.delivery_preview = row.get(2).map_err(error::sqlite_error)?;
		}
	}

	Ok(())
}

pub(super) fn read(
	c: &Connection,
	p: &mut WorkPortfolio,
	actor: Option<&str>,
	selected: &str,
) -> Result<(), StoreError> {
	let bindings = rusqlite::params![selected, actor, super::WORK_PAGE_SIZE as i64 + 1];
	let mut points=c.prepare(
        "SELECT r.id,r.work_id,r.requirements_id,r.result_id,r.review_on,r.expected,r.created_at_micros,
                r.cancelled_at_micros,f.id,(r.cancelled_at_micros IS NULL AND f.id IS NULL) AS pending,
                r.review_on<=date('now','localtime'),
                m.feedback_id,m.case_name,m.scope,m.baseline,m.proposed,m.planned_on
         FROM work_review_points r JOIN works w ON w.id=r.work_id
         LEFT JOIN work_method_checks m ON m.review_id=r.id
         LEFT JOIN work_feedback f ON f.review_id=r.id
         WHERE r.work_id IN(SELECT value FROM json_each(?1)) AND (?2 IS NULL OR w.owner_agent_id=?2)
         ORDER BY pending DESC,CASE WHEN r.cancelled_at_micros IS NULL AND f.id IS NULL THEN r.review_on END,
             r.rowid DESC LIMIT ?3").map_err(error::sqlite_error)?;

	p.review_points = points
		.query_map(bindings, |r| {
			Ok(SavedReviewPoint {
				point: ReviewPoint {
					methods: if let Some(feedback_id) = r.get(11)? {
						Some(Box::new(MethodCheck {
							feedback_id,
							case_name: r.get(12)?,
							scope: r.get(13)?,
							baseline: r.get(14)?,
							proposed: r.get(15)?,
						}))
					} else {
						None
					},
					id: r.get(0)?,
					work_id: r.get(1)?,
					requirements_id: r.get(2)?,
					result_id: r.get(3)?,
					review_on: r.get(4)?,
					expected: r.get(5)?,
				},
				planned_on: r.get(16)?,
				created_at_micros: r.get(6)?,
				cancelled_at_micros: r.get(7)?,
				feedback_id: r.get(8)?,
				due: r.get::<_, bool>(9)? && r.get(10)?,
			})
		})
		.map_err(error::sqlite_error)?
		.collect::<Result<_, _>>()
		.map_err(error::sqlite_error)?;

	overview::cap(&mut p.review_points, &mut p.has_more);

	// Reserve space for the latest negative finding per current result before
	// applying the history limit. Then restore receipt order for the timeline.
	let mut entries:Vec<(i64,WorkFeedback)> = super::json_rows(
        c,
        "SELECT json_array(f.rowid,json(f.record_json)) FROM work_feedback f JOIN works w ON w.id=f.work_id
         LEFT JOIN current_result_reviews n ON n.id=f.id AND n.requirements_id=w.requirements_id
         WHERE f.work_id IN(SELECT value FROM json_each(?1)) AND (?2 IS NULL OR w.owner_agent_id=?2)
         ORDER BY n.id IS NOT NULL DESC,f.rowid DESC LIMIT ?3",
        bindings,
    )?;

	overview::cap(&mut entries, &mut p.has_more);

	entries.sort_unstable_by_key(|(sequence, _)| Reverse(*sequence));

	p.feedback = entries.into_iter().map(|(_, entry)| entry).collect();

	// Read the original proposals only for an explicit local detail request. A
	// saved edit replaces its proposal even when the receipt is on an older page.
	if actor.is_none() && p.next.is_some() {
		p.feedback_drafts = super::json_rows(
			c,
			&format!(
				"{SELECTED}, {PROPOSALS} SELECT json_extract(payload,'$.draft')
			 FROM proposals ORDER BY id DESC LIMIT ?2"
			),
			rusqlite::params![selected, super::WORK_PAGE_SIZE as i64 + 1],
		)?;

		overview::cap(&mut p.feedback_drafts, &mut p.has_more);

		p.feedback_drafts.reverse();
	}

	Ok(())
}

// A revision may explicitly reuse an earlier Result. Test the acceptance receipt, not creation
// time.
fn accepted(
	c: &Connection,
	actor: &str,
	work: &str,
	revision: &str,
	result: &str,
) -> Result<(), StoreError> {
	let valid: bool = c
		.query_row(
			"SELECT EXISTS(SELECT 1 FROM work_acceptances a
          JOIN works w ON w.id=a.work_id JOIN work_commands cmd ON cmd.id=a.command_id
          WHERE a.work_id=?1 AND a.requirements_id=?2 AND w.owner_agent_id=?3
          AND ?4 IN (SELECT value FROM json_each(cmd.command_json,'$.assessment.result_ids')))",
			rusqlite::params![work, revision, actor, result],
			|r| r.get(0),
		)
		.map_err(error::sqlite_error)?;

	if !valid {
		return Err(works::invalid("Choose a result accepted for this delivery."));
	}

	Ok(())
}

fn date(c: &Connection, value: &str, observation: bool) -> Result<(), StoreError> {
	let valid: bool = c
		.query_row(
			"SELECT length(?1)=10 AND ?1>='0001-01-01' AND date(?1,'+0 days') IS ?1
            AND (NOT ?2 OR ?1<=date('now','localtime'))",
			rusqlite::params![value, observation],
			|r| r.get(0),
		)
		.map_err(error::sqlite_error)?;

	if value.len() != 10 || !valid {
		return Err(works::invalid(if observation {
			"Enter an observation date on or before today (YYYY-MM-DD)."
		} else {
			"Enter a calendar date (YYYY-MM-DD)."
		}));
	}

	Ok(())
}

fn add_methods(c: &Connection, p: &ReviewPoint, methods: &MethodCheck) -> Result<(), StoreError> {
	works::text(&methods.feedback_id, 512)?;
	works::text(&methods.case_name, 512)?;
	works::text(&methods.baseline, 4_096)?;
	works::text(&methods.proposed, 4_096)?;
	works::text(&methods.scope, 2_048)?;

	if !c
		.query_row("SELECT ?1>=date('now','localtime')", [&p.review_on], |r| r.get::<_, bool>(0))
		.map_err(error::sqlite_error)?
	{
		return Err(works::invalid("Choose today or a later date for a new comparison."));
	}

	let eligible: bool = c
		.query_row(
			"SELECT EXISTS(
            SELECT 1 FROM work_feedback f
            WHERE f.id=?1 AND f.work_id=?2 AND f.requirements_id=?3 AND f.result_id=?4
              AND json_extract(f.record_json,'$.feedback.kind') <> 'methods'
              AND NOT EXISTS(
                SELECT 1 FROM work_method_checks m
                JOIN work_review_points r ON r.id=m.review_id
                WHERE m.feedback_id=f.id AND m.case_name=?5 AND r.cancelled_at_micros IS NULL
              )
        )",
			rusqlite::params![
				methods.feedback_id,
				p.work_id,
				p.requirements_id,
				p.result_id,
				methods.case_name.trim()
			],
			|r| r.get(0),
		)
		.map_err(error::sqlite_error)?;

	if !eligible {
		return Err(works::invalid("Use a new case for the finding from this delivery."));
	}

	c.execute(
		"INSERT INTO work_method_checks(review_id,feedback_id,case_name,scope,baseline,proposed)
         VALUES(?1,?2,?3,?4,?5,?6)",
		rusqlite::params![
			p.id,
			methods.feedback_id,
			methods.case_name.trim(),
			methods.scope.trim(),
			methods.baseline,
			methods.proposed
		],
	)
	.map_err(error::sqlite_error)?;

	Ok(())
}

fn plan(c: &Connection, actor: &str, p: ReviewPoint) -> Result<(), StoreError> {
	accepted(c, actor, &p.work_id, &p.requirements_id, &p.result_id)?;

	works::text(&p.id, 512)?;
	works::text(&p.expected, 16_384)?;

	date(c, &p.review_on, false)?;

	c.execute(
        "INSERT INTO work_review_points(id,work_id,requirements_id,result_id,review_on,expected,created_at_micros)
         VALUES(?1,?2,?3,?4,?5,?6,?7)",
        rusqlite::params![p.id,p.work_id,p.requirements_id,p.result_id,p.review_on,p.expected,crate::unix_micros()?])
        .map_err(error::sqlite_error)?;

	if let Some(check) = &p.methods {
		add_methods(c, &p, check)?;
	}

	Ok(())
}

fn record(c: &Connection, actor: &str, entry: WorkFeedback) -> Result<(), StoreError> {
	validate(c, actor, &entry)?;

	let review = match &entry.feedback {
		FeedbackKind::Methods { review_id, result, decision } => {
			if matches!(result, MethodResult::Unknown | MethodResult::Incomparable)
				&& *decision != MethodDecision::Undecided
			{
				return Err(works::invalid(
					"Leave the decision open until the evidence is comparable.",
				));
			}

			if let MethodDecision::Narrow { scope } = decision {
				works::text(scope, 2_048)?;
			}

			Some((review_id, true))
		},
		FeedbackKind::Outcome { review_id, .. } => Some((review_id, false)),
		_ => None,
	};

	if let Some((id, paired)) = review {
		let narrower = match &entry.feedback {
			FeedbackKind::Methods { decision: MethodDecision::Narrow { scope }, .. } =>
				Some(scope.trim()),
			_ => None,
		};
		let checkpoint: Option<(Option<String>, Option<String>)> = c
			.query_row(
				"SELECT m.planned_on, m.scope FROM work_review_points p
             LEFT JOIN work_method_checks m ON m.review_id=p.id
             WHERE p.id=?1 AND p.work_id=?2 AND p.requirements_id=?3 AND p.result_id=?4
               AND (m.review_id IS NOT NULL)=?5
               AND p.cancelled_at_micros IS NULL
               AND NOT EXISTS(SELECT 1 FROM work_feedback WHERE review_id=p.id)",
				rusqlite::params![
					id,
					entry.work_id,
					entry.requirements_id,
					entry.result_id,
					paired
				],
				|r| Ok((r.get(0)?, r.get(1)?)),
			)
			.optional()
			.map_err(error::sqlite_error)?;
		let Some((planned, scope)) = checkpoint else {
			return Err(works::invalid("Select a pending review for this delivery."));
		};

		if planned.is_some_and(|day| entry.observed_on < day) {
			return Err(works::invalid(
				"Use evidence observed on or after the day you saved the comparison.",
			));
		}
		if narrower.is_some() && narrower == scope.as_deref() {
			return Err(works::invalid("Describe a narrower scope for the change."));
		}
	}

	let review = review.map(|(id, _)| id);

	c.execute(
        "INSERT INTO work_feedback(id,work_id,requirements_id,result_id,review_id,record_json,recorded_at_micros,requires_review)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
        rusqlite::params![entry.id,entry.work_id,entry.requirements_id,entry.result_id,review,works::encode(&entry)?,crate::unix_micros()?,entry.feedback.requires_input_review()])
        .map_err(error::sqlite_error)?;

	Ok(())
}
