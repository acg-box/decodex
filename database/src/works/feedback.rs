//! A review records an observation. It never changes an acceptance, permission or dispatch.
use super::{StoreError, conflict, encode, error, invalid, overview, text};
use decodex_core::work::{
	Comparison, FeedbackKind, ReviewPoint, SavedReviewPoint, WorkCommand, WorkFeedback,
	WorkPortfolio,
};
use rusqlite::{Connection, params};

pub(super) fn apply(
	c: &Connection,
	actor: &str,
	command: WorkCommand,
	user: bool,
) -> Result<(), StoreError> {
	if !user {
		return Err(invalid("Only the user can plan reviews or record feedback."));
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
					params![review_id, work_id, requirements_id, crate::unix_micros()?, actor],
				)
				.map_err(error::sqlite_error)?;
			if n != 1 {
				return Err(conflict());
			}
			Ok(())
		},
		_ => Err(conflict()),
	}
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
			params![work, revision, actor, result],
			|r| r.get(0),
		)
		.map_err(error::sqlite_error)?;
	if !valid {
		return Err(invalid("Choose a result accepted for this delivery."));
	}
	Ok(())
}

fn date(c: &Connection, value: &str, observation: bool) -> Result<(), StoreError> {
	let valid: bool = c
		.query_row(
			"SELECT length(?1)=10 AND ?1>='0001-01-01' AND date(?1,'+0 days') IS ?1
            AND (NOT ?2 OR ?1<=date('now','localtime'))",
			params![value, observation],
			|r| r.get(0),
		)
		.map_err(error::sqlite_error)?;
	if value.len() != 10 || !valid {
		return Err(invalid(if observation {
			"Enter an observation date on or before today (YYYY-MM-DD)."
		} else {
			"Enter a calendar date (YYYY-MM-DD)."
		}));
	}
	Ok(())
}

fn plan(c: &Connection, actor: &str, p: ReviewPoint) -> Result<(), StoreError> {
	accepted(c, actor, &p.work_id, &p.requirements_id, &p.result_id)?;
	text(&p.id, 512)?;
	text(&p.expected, 16_384)?;
	date(c, &p.review_on, false)?;
	c.execute(
        "INSERT INTO work_review_points(id,work_id,requirements_id,result_id,review_on,expected,created_at_micros)
         VALUES(?1,?2,?3,?4,?5,?6,?7)",
        params![p.id,p.work_id,p.requirements_id,p.result_id,p.review_on,p.expected,crate::unix_micros()?])
        .map_err(error::sqlite_error)?;
	Ok(())
}

fn record(c: &Connection, actor: &str, entry: WorkFeedback) -> Result<(), StoreError> {
	accepted(c, actor, &entry.work_id, &entry.requirements_id, &entry.result_id)?;
	text(&entry.id, 512)?;
	text(&entry.finding, 16_384)?;
	date(c, &entry.observed_on, true)?;
	if let Some(source) = &entry.source {
		text(source, 4096)?;
	} else if !matches!(
		entry.feedback,
		FeedbackKind::Preference | FeedbackKind::Outcome { comparison: Comparison::Unknown, .. }
	) {
		return Err(invalid("Include the source for this observation or correction."));
	}
	let review = if let FeedbackKind::Outcome { review_id, .. } = &entry.feedback {
		let active:bool=c.query_row("SELECT EXISTS(SELECT 1 FROM work_review_points p
            WHERE p.id=?1 AND p.work_id=?2 AND p.requirements_id=?3 AND p.result_id=?4
            AND p.cancelled_at_micros IS NULL AND NOT EXISTS(SELECT 1 FROM work_feedback WHERE review_id=p.id))",
            params![review_id,entry.work_id,entry.requirements_id,entry.result_id],|r|r.get(0)).map_err(error::sqlite_error)?;
		if !active {
			return Err(conflict());
		}
		Some(review_id)
	} else {
		None
	};
	c.execute(
        "INSERT INTO work_feedback(id,work_id,requirements_id,result_id,review_id,record_json,recorded_at_micros,requires_review)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
        params![entry.id,entry.work_id,entry.requirements_id,entry.result_id,review,encode(&entry)?,crate::unix_micros()?,entry.feedback.requires_input_review()])
        .map_err(error::sqlite_error)?;
	Ok(())
}

pub(super) fn read(
	c: &Connection,
	p: &mut WorkPortfolio,
	actor: Option<&str>,
	selected: &str,
) -> Result<(), StoreError> {
	let bindings = params![selected, actor, super::PAGE_SIZE as i64 + 1];
	let mut points=c.prepare(
        "SELECT r.id,r.work_id,r.requirements_id,r.result_id,r.review_on,r.expected,r.created_at_micros,
                r.cancelled_at_micros,f.id,(r.cancelled_at_micros IS NULL AND f.id IS NULL) AS pending,
                r.review_on<=date('now','localtime')
         FROM work_review_points r JOIN works w ON w.id=r.work_id
         LEFT JOIN work_feedback f ON f.review_id=r.id
         WHERE r.work_id IN(SELECT value FROM json_each(?1)) AND (?2 IS NULL OR w.owner_agent_id=?2)
         ORDER BY pending DESC,CASE WHEN r.cancelled_at_micros IS NULL AND f.id IS NULL THEN r.review_on END,
             r.rowid DESC LIMIT ?3").map_err(error::sqlite_error)?;
	p.review_points = points
		.query_map(bindings, |r| {
			Ok(SavedReviewPoint {
				point: ReviewPoint {
					id: r.get(0)?,
					work_id: r.get(1)?,
					requirements_id: r.get(2)?,
					result_id: r.get(3)?,
					review_on: r.get(4)?,
					expected: r.get(5)?,
				},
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
	entries.sort_unstable_by_key(|(sequence, _)| std::cmp::Reverse(*sequence));
	p.feedback = entries.into_iter().map(|(_, entry)| entry).collect();
	Ok(())
}
