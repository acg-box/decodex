//! Apply the viewer and the current assignment before ranking, searching or paging Work.
use decodex_core::work::{
	WORK_MAP_LINK_LIMIT, Work, WorkCard, WorkDependency, WorkMap, WorkMapQuery, WorkNext,
	WorkNotice, WorkNoticeKind, WorkPage, WorkPortfolio, WorkQuery, WorkRequirements, WorkScope,
	WorkStatus,
};
use rusqlite::{Connection, params};

use super::{PAGE_SIZE, SqliteStore, StoreError, error, invalid, parse_work_state};

pub(super) enum Viewer<'a> {
	User,
	/// Preview the local user's next action if they answer this question.
	AfterAnswer(&'a str),
	Map(&'a WorkScope),
	Agent(&'a str),
	Turn(&'a str, &'a str),
	Assistant(&'a str),
}

impl SqliteStore {
	/// Read a local user's Work without opening any native conversations.
	pub async fn work_page(&self, query: WorkQuery) -> Result<WorkPage, StoreError> {
		self.run(move |c| {
			let tx = c.transaction().map_err(error::sqlite_error)?;
			let mut list = page(&tx, &query, Viewer::User, None)?;
			// A search already loaded the same previews before pagination.
			if query.search.trim().is_empty() {
				super::feedback::preview(&tx, &mut list.works)?;
			}
			tx.commit().map_err(error::sqlite_error)?;
			Ok(list)
		})
		.await
	}

	/// Read headers and dependency states together, without loading any Work evidence.
	pub async fn work_map(&self, query: WorkMapQuery) -> Result<WorkMap, StoreError> {
		if !query.is_valid() {
			return Err(invalid("invalid Work map selection"));
		}
		self.run(move |c| {
			let tx = c.transaction().map_err(error::sqlite_error)?;
			let page = page(&tx, &query.list(), Viewer::Map(&query.scope), None)?;
			let proposals = super::plans::pending(&tx, &query)?;
			let mut map = WorkMap { page, proposals, ..WorkMap::default() };
			if let WorkScope::Plan(id) = &query.scope
				&& map.page.works.is_empty()
			{
				map.draft = super::plans::draft(&tx, id)?;
			} else if let WorkScope::Plan(id) = &query.scope
				&& map
					.page
					.works
					.first()
					.and_then(|w| w.plan.as_ref())
					.is_some_and(|plan| !plan.started)
			{
				map.start = Some(super::plans::preview(&tx, id)?);
			}
			if !map.page.works.is_empty() {
				let ids = map.page.works.iter().map(|w| w.id.as_str()).collect::<Vec<_>>();
				let selected =
					serde_json::to_string(&ids).map_err(|_| invalid("invalid Work selection"))?;
				// In-page requirements come first. A crossing link is reported as
				// incomplete coverage without returning the other endpoint.
				let links: Vec<WorkDependency> = super::json_rows(
					&tx,
					"WITH visible(id) AS (SELECT value FROM json_each(?1))
					 SELECT json_object('input_work_id',input_work_id,'work_id',work_id,
					        'changed',json(iif(changed_feedback_id IS NULL,'false','true')),'state',status)
					 FROM active_work_inputs
					 WHERE work_id IN visible OR input_work_id IN visible
					 ORDER BY (work_id IN visible AND input_work_id IN visible) DESC,
					          required DESC, work_id, input_work_id LIMIT ?2",
					params![selected, WORK_MAP_LINK_LIMIT as i64 + 1],
				)?;
				for edge in links {
					if map.links.len() == WORK_MAP_LINK_LIMIT
						|| !ids.contains(&edge.work_id.as_str())
						|| !ids.contains(&edge.input_work_id.as_str())
					{
						map.more_links = true;
						break;
					}
					map.links.push(edge);
				}
			}
			tx.commit().map_err(error::sqlite_error)?;
			Ok(map)
		})
		.await
	}

	/// Only owned Work and current grants are visible to an Agent.
	pub async fn agent_work_page(
		&self,
		actor: String,
		query: WorkQuery,
	) -> Result<WorkPage, StoreError> {
		self.run(move |c| page(c, &query, Viewer::Agent(&actor), None)).await
	}

	/// Only the explicit Assistant overview may include user-shared headers.
	pub async fn assistant_work_page(
		&self,
		actor: String,
		query: WorkQuery,
	) -> Result<WorkPage, StoreError> {
		self.run(move |c| page(c, &query, Viewer::Assistant(&actor), None)).await
	}

	/// Read the current targets in the same transaction as their refresh watermark.
	pub async fn work_status(&self) -> Result<WorkStatus, StoreError> {
		self.run(|c| {
			let tx = c.transaction().map_err(error::sqlite_error)?;
			let (revision, local_day) = tx
				.query_row(
					"SELECT coalesce(max(rowid),0),date('now','localtime') FROM work_commands",
					[],
					|row| Ok((row.get(0)?, row.get(1)?)),
				)
				.map_err(error::sqlite_error)?;
			// A proposed note is a reply link, not a Work command. Keep its watermark
			// separate from the revision used to validate plan starts. Read one
			// indexed tail per owner without scanning conversation payloads.
			let latest_reply_link = tx
				.query_row(
					"SELECT coalesce(max((SELECT id FROM agent_inbox_events
				  WHERE work_item_id=owners.owner_agent_id AND event_kind='assistant_internal_work_link'
				  ORDER BY id DESC LIMIT 1)),0)
				  FROM (SELECT DISTINCT owner_agent_id FROM works) owners",
					[],
					|row| row.get(0),
				)
				.map_err(error::sqlite_error)?;
			let notices = if revision == 0 { Vec::new() } else { work_notices(&tx)? };
			tx.commit().map_err(error::sqlite_error)?;
			Ok(WorkStatus { revision, latest_reply_link, local_day, notices })
		})
		.await
	}
}

// Keep one action per destination. A draft has its own namespace. Each
// replacement question, input check, comparison or acceptance has a new key.
// Titles, questions, evidence and instructions stay in the on-demand reads.
fn work_notices(c: &Connection) -> Result<Vec<WorkNotice>, StoreError> {
	// A receipt can only announce a new acceptance. Read the latest page
	// here. The scoped map keeps historical deliveries available on demand.
	const TARGETS: &str = "WITH recent AS (
		SELECT work_id,requirements_id,command_id FROM work_acceptances ORDER BY rowid DESC LIMIT ?1
	), targets(kind,target,receipt,version,ordering) AS (
		SELECT 'decision',d.work_id,d.rowid,'',-d.rowid FROM work_decisions d
		JOIN works w ON w.id=d.work_id AND w.requirements_id=d.requirements_id
		WHERE d.answer IS NULL AND w.state IN ('open','blocked') AND NOT w.user_hold
		UNION ALL
		SELECT 'plan',p.command_id,c.rowid,'',c.rowid FROM work_plans p
		JOIN work_commands c ON c.id=p.command_id WHERE p.state='draft'
		UNION ALL
		SELECT 'input',i.work_id,l.rowid,json_array(r.rowid,u.rowid,f.rowid),l.rowid
		FROM work_links l JOIN active_work_inputs i ON i.id=l.id JOIN works w ON w.id=i.work_id
		JOIN work_requirements r ON r.work_id=i.work_id AND r.id=i.requirements_id
		JOIN work_requirements u ON u.work_id=i.input_work_id AND u.id=i.input_requirements_id
		LEFT JOIN work_feedback f ON f.id=i.changed_feedback_id
		WHERE i.status='review' AND NOT w.user_hold AND w.state IN ('open','completed')
		UNION ALL
		SELECT 'review',work_id,sequence,'',review_on FROM due_work_reviews
		UNION ALL
		SELECT 'delivery',a.work_id,c.rowid,'',-c.rowid FROM recent a
		JOIN works w ON w.id=a.work_id AND w.requirements_id=a.requirements_id
		JOIN work_commands c ON c.id=a.command_id
		WHERE w.state='completed' AND w.assessment_json IS NOT NULL
		  AND NOT EXISTS (SELECT 1 FROM active_work_inputs i WHERE i.work_id=w.id
		      AND i.status IN ('waiting','review'))
	) SELECT kind,target,receipt,version,
	    CASE WHEN kind='decision' THEN (SELECT owner_agent_id FROM works WHERE id=target) END
	  FROM targets
	ORDER BY CASE kind WHEN 'decision' THEN 0 WHEN 'plan' THEN 1 WHEN 'input' THEN 2
		WHEN 'review' THEN 3 ELSE 4 END,ordering,receipt";
	let mut stmt = c.prepare_cached(TARGETS).map_err(error::sqlite_error)?;
	let mut rows = stmt.query([PAGE_SIZE as i64]).map_err(error::sqlite_error)?;
	let mut seen = std::collections::HashSet::new();
	let mut notices = Vec::new();
	while let Some(row) = rows.next().map_err(error::sqlite_error)? {
		let kind = match row.get::<_, String>(0).map_err(error::sqlite_error)?.as_str() {
			"decision" => WorkNoticeKind::Decision,
			"plan" => WorkNoticeKind::Plan,
			"input" => WorkNoticeKind::Input,
			"review" => WorkNoticeKind::Review,
			"delivery" => WorkNoticeKind::Delivery,
			_ => return Err(invalid("invalid Work notice")),
		};
		let target: String = row.get(1).map_err(error::sqlite_error)?;
		if !seen.insert((kind == WorkNoticeKind::Plan, target.clone())) {
			continue;
		}
		notices.push(WorkNotice {
			question_owner: row.get(4).map_err(error::sqlite_error)?,
			kind,
			target,
			sequence: row.get(2).map_err(error::sqlite_error)?,
			input_version: row.get(3).map_err(error::sqlite_error)?,
		});
		if notices.len() == PAGE_SIZE {
			break;
		}
	}
	Ok(notices)
}

// These parameters have the same meaning in each child query. A manual read may inspect a
// pending request. A native turn sees it only after admission of its exact delivery event.
pub(super) const GRANTS: &str = "WITH grants AS (
	SELECT q.id, q.work_id, q.instruction_id, i.material_ids_json
	FROM collaboration_requests q
	JOIN works w ON w.id=q.work_id
	JOIN collaboration_instructions i ON i.request_id=q.id AND i.id=q.instruction_id
	JOIN agent_inbox_events e ON e.id=i.event_id
	WHERE q.recipient_agent_id=?2 AND q.state<>'closed'
	AND w.state IN ('open','blocked') AND i.requirements_id=w.requirements_id
	AND (?3 IS NULL OR (q.state IN ('pending','accepted')
		AND (e.delivered_turn_id<>'' OR e.id IN (SELECT value FROM json_each(?3)))))
)";

pub(super) fn page(
	c: &Connection,
	query: &WorkQuery,
	viewer: Viewer<'_>,
	exact: Option<&str>,
) -> Result<WorkPage, StoreError> {
	let (actor, events, overview) = match viewer {
		Viewer::User | Viewer::AfterAnswer(_) | Viewer::Map(_) => (None, None, false),
		Viewer::Agent(a) => (Some(a), None, false),
		Viewer::Turn(a, e) => (Some(a), Some(e), false),
		Viewer::Assistant(a) => (Some(a), None, true),
	};
	let (owner, plan) = match viewer {
		Viewer::Map(WorkScope::Owner(id)) => (Some(id), None),
		Viewer::Map(WorkScope::Plan(id)) => (None, Some(id)),
		_ => (None, None),
	};
	if !query.is_valid() {
		return Err(invalid("invalid Work list query"));
	}
	let local_search = matches!(viewer, Viewer::User) && !query.search.trim().is_empty();
	let sql = if local_search { &SEARCH_SQL } else { &PAGE_SQL };
	let mut statement = c.prepare(sql).map_err(error::sqlite_error)?;
	let mut rows = statement
		.query(params![
			exact,
			actor,
			events,
			query.project_id,
			overview,
			owner,
			matches!(viewer, Viewer::Map(_)),
			plan,
			match viewer {
				Viewer::AfterAnswer(id) => Some(id),
				_ => None,
			}
		])
		.map_err(error::sqlite_error)?;
	collect_page(&mut rows, query, local_search.then_some(c))
}

static PAGE_SQL: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| page_sql(false));
static SEARCH_SQL: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| page_sql(true));

fn page_sql(local_search: bool) -> String {
	// A local search reuses the authorized set for both the list and its previews.
	let (materialized, previews, preview_join) = if local_search {
		(
			"MATERIALIZED",
			"draft_preview,delivery_preview",
			format!(
				"LEFT JOIN ({}) ON preview_work_id=evidence.id",
				super::feedback::previews_sql()
			),
		)
	} else {
		("", "NULL,NULL", String::new())
	};
	// Keep private reasons and evidence out of a contributor's projection. The
	// same ordered stream supplies the Work list, detail IDs and turn context.
	format!(
		"{GRANTS},
	visible AS {materialized} (
		SELECT w.id,w.project_id,w.owner_agent_id,w.title,w.requirements_id,w.state,w.user_hold,
		       w.reason,w.resume_condition,m.plan_id,
		       (?2 IS NULL OR w.owner_agent_id=?2) AS owned, g.assistant_id IS NOT NULL AS shared
        FROM works w LEFT JOIN work_plan_items m ON m.work_id=w.id LEFT JOIN work_overview_grants g
            ON ?5 AND g.work_id=w.id AND g.requirements_id=w.requirements_id
            AND g.assistant_id=?2 AND EXISTS(SELECT 1 FROM agents a WHERE a.id=?2 AND a.assistant=1)
		WHERE (?1 IS NULL OR w.id=?1) AND (?4 IS NULL OR w.project_id=?4)
		  AND (?6 IS NULL OR w.owner_agent_id=?6) AND (?8 IS NULL OR m.plan_id=?8)
		  AND (?3 IS NULL OR w.state IN ('open','blocked'))
          AND (?2 IS NULL OR m.plan_id IS NULL OR EXISTS(
              SELECT 1 FROM work_plans p WHERE p.command_id=m.plan_id AND p.state='started'
          ))
          AND (?3 IS NULL OR w.owner_agent_id<>?2 OR NOT EXISTS(
              SELECT 1 FROM work_commands c WHERE json_extract(c.command_json,'$.operation')='keep_response'
              AND CAST(json_extract(c.command_json,'$.response.id') AS TEXT)=w.id
          ) OR EXISTS(
              SELECT 1 FROM collaboration_requests q WHERE q.work_id=w.id AND q.state<>'closed'
          ) OR EXISTS(
              SELECT 1 FROM native_work_contributions n WHERE n.work_id=w.id AND n.requirements_id=w.requirements_id
          ))
		  AND (?2 IS NULL OR w.owner_agent_id=?2 OR w.id IN (SELECT work_id FROM grants) OR g.assistant_id IS NOT NULL)
	), chain AS (
		SELECT l.work_id,l.input_work_id
		FROM work_links l JOIN works w ON w.id=l.work_id
		WHERE ?7 AND l.required AND l.removed_at_micros IS NULL AND w.state IN ('open','blocked')
	), evidence AS (
		SELECT w.id,w.project_id,w.owner_agent_id,w.title,w.requirements_id,w.state,w.user_hold,owned,w.plan_id,
          CASE WHEN owned THEN (
             SELECT min(r.review_on) FROM due_work_reviews r WHERE r.work_id=w.id
          ) END AS review_due_on,
          CASE WHEN (owned OR shared) THEN (
              SELECT min(CASE i.status WHEN 'review' THEN 1 ELSE 2 END) FROM active_work_inputs i
              WHERE i.work_id=w.id AND i.status IN('review','waiting')
          ) END AS needs_input,
          CASE WHEN (owned OR shared) AND w.state IN ('open','blocked') THEN (
            SELECT substr(d.question,1,193) FROM work_decisions d WHERE d.work_id=w.id
              AND d.requirements_id=w.requirements_id AND d.answer IS NULL AND d.id IS NOT ?9 ORDER BY d.rowid DESC LIMIT 1
          ) END AS pending_question,
		  CASE WHEN owned THEN substr(w.reason,1,193) END AS reason,
		  CASE WHEN owned THEN substr(w.resume_condition,1,193) END AS resume_condition,
		  CASE WHEN (owned OR shared) AND w.state='open' THEN (
			SELECT r.id FROM work_results r WHERE r.work_id=w.id AND (
				r.requirements_id=w.requirements_id OR EXISTS(
					SELECT 1 FROM work_result_reuse u WHERE u.work_id=w.id
					AND u.requirements_id=w.requirements_id AND u.result_id=r.id
				)
			) ORDER BY r.rowid DESC LIMIT 1
		  ) END AS result_id,
		  (owned OR shared) AND EXISTS(SELECT 1 FROM collaboration_requests q
			WHERE q.work_id=w.id AND q.required=1 AND q.state<>'closed') AS waiting
		FROM visible w
	)
	SELECT id,project_id,owner_agent_id,title,evidence.requirements_id,state,reason,resume_condition,CASE WHEN owned THEN result_id END,
	  CASE WHEN state='cancelled' THEN 5
           WHEN state='completed' AND needs_input=1 THEN -2
           WHEN state='completed' AND needs_input=2 THEN 4
           WHEN state='completed' THEN 5
	       WHEN user_hold THEN 0
            WHEN pending_question IS NOT NULL THEN -1
	       WHEN state='blocked' THEN 2
           WHEN needs_input=1 THEN -2
           WHEN needs_input=2 THEN 4
	       WHEN result_id IS NOT NULL THEN 1
	       WHEN waiting THEN 4 ELSE 3 END AS priority,CASE WHEN owned THEN pending_question END
	,review_due_on,
    CASE WHEN ?2 IS NULL AND plan_id IS NOT NULL THEN (
        SELECT json_object('id',p.command_id,'title',p.title,'started',json(iif(p.state='started','true','false')))
        FROM work_plans p WHERE p.command_id=evidence.plan_id
    ) END,
    CASE WHEN ?2 IS NULL AND state='open' THEN EXISTS(
        SELECT 1 FROM agent_inbox_events e
        WHERE e.source_event_id IN (json_array('work_assigned', evidence.id),json_array('work_assigned', evidence.id,evidence.requirements_id))
        AND e.event_kind='followup_due' AND e.work_item_id=evidence.owner_agent_id
        AND json_extract(e.payload,'$.requirementsId')=evidence.requirements_id
        AND (e.disposition IS NULL OR length(e.delivered_turn_id)>0)
    ) ELSE 0 END, a.accepted_at_micros, {previews}
    FROM evidence
    {preview_join}
    -- Use one indexed receipt for the local date and the existing page order.
    -- A null key skips the lookup for other viewers and unfinished work.
    LEFT JOIN work_acceptances a ON a.work_id=CASE
        WHEN ?2 IS NULL AND evidence.state='completed' THEN evidence.id END
        AND a.requirements_id=evidence.requirements_id
    ORDER BY CASE
        WHEN review_due_on IS NOT NULL AND priority>0 THEN 0
        -- On the local map, keep active required inputs and their consumers
        -- ahead of unrelated ready items. Preserve each item's real status.
        WHEN ?7 AND priority>=3 AND id IN (
            SELECT work_id FROM chain UNION ALL SELECT input_work_id FROM chain
        ) THEN 2
        ELSE priority END,
        review_due_on,priority,
        CASE WHEN ?2 IS NULL AND priority=5 THEN a.rowid END DESC,id"
	)
}

fn collect_page(
	rows: &mut rusqlite::Rows<'_>,
	query: &WorkQuery,
	local: Option<&Connection>,
) -> Result<WorkPage, StoreError> {
	let mut page = WorkPage::default();
	let mut started = query.after.is_none();
	let search = query.search.trim().to_lowercase();
	// Fold Unicode titles in Rust. SQLite's built-in lower() covers ASCII only.
	// Stop after one extra authorized match, before loading any evidence bodies.
	while let Some(row) = rows.next().map_err(error::sqlite_error)? {
		let mut card = card(row)?;
		if !query.filter.matches(&card) {
			continue;
		}
		if !card.matches_search(&search) {
			let Some(c) = local else { continue };
			card.search_excerpt = search_details(c, &card, &search)?;
			if card.search_excerpt.is_none() {
				continue;
			}
		}
		if !started {
			started = query.after.as_ref() == Some(&card.id);
			continue;
		}
		if page.works.len() == PAGE_SIZE {
			page.next_after = page.works.last().map(|w| w.id.clone());
			break;
		}
		page.works.push(card);
	}
	if !started {
		return Err(invalid("Work list changed. Start with the first page."));
	}
	Ok(page)
}

// Match the local list's current previews before looking up other saved metadata.
// No files or conversation transcripts are opened.
fn search_details(
	c: &Connection,
	card: &WorkCard,
	search: &str,
) -> Result<Option<String>, StoreError> {
	for preview in [
		&card.question,
		&card.draft_preview,
		&card.resume_condition,
		&card.delivery_preview,
		&card.reason,
	]
	.into_iter()
	.flatten()
	{
		if preview.to_lowercase().contains(search) {
			return Ok(Some(preview.clone()));
		}
	}
	let mut stmt = c.prepare_cached(
		"SELECT goal,criteria,NULL FROM work_requirements WHERE work_id=?1 AND id=?2
		 UNION ALL SELECT NULL,NULL,json_extract(r.record_json,'$.source.path')
		 FROM work_results r WHERE r.work_id=?1 AND (r.requirements_id=?2 OR EXISTS(
			SELECT 1 FROM work_result_reuse u WHERE u.work_id=?1 AND u.requirements_id=?2 AND u.result_id=r.id
		 ))"
	).map_err(error::sqlite_error)?;
	let mut rows =
		stmt.query(params![card.id, card.requirements_id]).map_err(error::sqlite_error)?;
	while let Some(row) = rows.next().map_err(error::sqlite_error)? {
		for i in 0..3 {
			let Some(raw) = row.get::<_, Option<String>>(i).map_err(error::sqlite_error)? else {
				continue;
			};
			let text = if i == 2 {
				std::path::Path::new(&raw).file_name().and_then(|s| s.to_str()).unwrap_or_default()
			} else {
				&raw
			};
			let lower = text.to_lowercase();
			let Some(index) = lower.find(search) else { continue };
			let start = lower.ceil_char_boundary(index.saturating_sub(54));
			let end = lower.floor_char_boundary((index + search.len() + 78).min(lower.len()));
			let hit = &lower[start..end];
			// Unicode case folding can change byte offsets. Preserve the original where possible.
			let shown = text.get(start..end).filter(|v| v.to_lowercase() == hit).unwrap_or(hit);
			return Ok(Some(format!(
				"{}{}{}",
				if start == 0 { "" } else { "…" },
				shown,
				if end == lower.len() { "" } else { "…" }
			)));
		}
	}
	Ok(None)
}

fn excerpt(text: Option<String>) -> Option<String> {
	text.map(|text| {
		if text.chars().count() > 192 {
			text.chars().take(191).chain(['…']).collect()
		} else {
			text
		}
	})
}

fn card(row: &rusqlite::Row<'_>) -> Result<WorkCard, StoreError> {
	let plan: Option<decodex_core::work::PlanLabel> = row
		.get::<_, Option<String>>(12)
		.map_err(error::sqlite_error)?
		.map(super::decode)
		.transpose()?;
	let saved = plan.as_ref().is_some_and(|p| !p.started);
	Ok(WorkCard {
		accepted_at_micros: row.get(14).map_err(error::sqlite_error)?,
		delivery_preview: row.get(16).map_err(error::sqlite_error)?,
		draft_preview: row.get(15).map_err(error::sqlite_error)?,
		search_excerpt: None,
		plan,
		review_due_on: row.get(11).map_err(error::sqlite_error)?,
		question: excerpt(row.get(10).map_err(error::sqlite_error)?),
		id: row.get(0).map_err(error::sqlite_error)?,
		project_id: row.get(1).map_err(error::sqlite_error)?,
		owner_agent_id: row.get(2).map_err(error::sqlite_error)?,
		title: row.get(3).map_err(error::sqlite_error)?,
		requirements_id: row.get(4).map_err(error::sqlite_error)?,
		state: parse_work_state(&row.get::<_, String>(5).map_err(error::sqlite_error)?)?,
		reason: excerpt(row.get(6).map_err(error::sqlite_error)?),
		resume_condition: excerpt(row.get(7).map_err(error::sqlite_error)?),
		result_id: row.get(8).map_err(error::sqlite_error)?,
		next: match row.get::<_, i32>(9).map_err(error::sqlite_error)? {
			-2 => WorkNext::Inputs,
			-1 => WorkNext::Decision,
			0 => WorkNext::Paused,
			1 => WorkNext::Review,
			2 => WorkNext::Blocked,
			3 if saved => WorkNext::Saved,
			3 if row.get::<_, bool>(13).map_err(error::sqlite_error)? => WorkNext::Assigned,
			3 => WorkNext::Ready,
			4 => WorkNext::Waiting,
			5 => WorkNext::Finished,
			_ => return Err(super::conflict()),
		},
	})
}

pub(super) fn headers(page: WorkPage) -> WorkPortfolio {
	let mut result = WorkPortfolio {
		plan: match page.works.as_slice() {
			[row] => row.plan.clone(),
			_ => None,
		},
		has_more: page.next_after.is_some(),
		summary_only: true,
		..Default::default()
	};
	for w in page.works {
		if w.next == WorkNext::Review {
			result.awaiting_assessment.push(w.id.clone());
		}
		result.works.push(Work {
			id: w.id,
			project_id: w.project_id,
			owner_agent_id: w.owner_agent_id,
			title: w.title,
			requirements: WorkRequirements {
				id: w.requirements_id,
				goal: String::new(),
				criteria: String::new(),
				source: String::new(),
			},
			state: w.state,
			user_hold: w.next == WorkNext::Paused,
			assessment: None,
			reason: None,
			resume_condition: None,
		});
	}
	result
}

pub(super) fn selected(p: &WorkPortfolio) -> Result<String, StoreError> {
	serde_json::to_string(&p.works.iter().map(|w| &w.id).collect::<Vec<_>>())
		.map_err(|_| invalid("invalid Work selection"))
}

pub(super) fn cap<T>(items: &mut Vec<T>, has_more: &mut bool) {
	*has_more |= items.len() > PAGE_SIZE;
	items.truncate(PAGE_SIZE);
}

pub(super) fn requests(
	c: &Connection,
	p: &mut WorkPortfolio,
	actor: Option<&str>,
	events: Option<&str>,
) -> Result<(), StoreError> {
	let selected = selected(p)?;
	let sql = format!(
		"{GRANTS}
		SELECT q.id FROM collaboration_requests q JOIN works w ON w.id=q.work_id
		WHERE q.work_id IN (SELECT value FROM json_each(?1))
		  AND (?2 IS NULL OR w.owner_agent_id=?2 OR q.id IN (SELECT id FROM grants))
		  AND (?3 IS NULL OR q.state<>'closed')
		ORDER BY CASE q.state WHEN 'closed' THEN 1 ELSE 0 END,q.id LIMIT ?4"
	);
	let mut ids = super::ids(c, &sql, params![selected, actor, events, PAGE_SIZE as i64 + 1])?;
	cap(&mut ids, &mut p.has_more);
	p.collaborations = ids.iter().map(|id| super::request(c, id)).collect::<Result<_, _>>()?;
	Ok(())
}

pub(super) fn details(
	c: &Connection,
	p: &mut WorkPortfolio,
	actor: Option<&str>,
) -> Result<(), StoreError> {
	let selected = selected(p)?;
	super::review::read(c, p, actor, &selected)?;
	super::feedback::read(c, p, actor, &selected)?;
	super::inputs::read(c, p, actor, &selected)?;
	for header in &mut p.works {
		if actor.is_none_or(|agent| agent == header.owner_agent_id) {
			*header = super::read_work(c, &header.id)?;
		} else {
			// A current instruction authorizes its requirements. The owner's assessment
			// and reasons for blocking the Work are private.
			let requirements = &mut header.requirements;
			(requirements.goal, requirements.criteria, requirements.source) = c
				.query_row(
					"SELECT goal,criteria,source FROM work_requirements WHERE work_id=?1 AND id=?2",
					params![header.id, requirements.id],
					|r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
				)
				.map_err(error::sqlite_error)?;
			// The assignment grants the criteria, not the owner's earlier review.
			if requirements.method_decision().is_some() {
				requirements.source = "user".into();
			}
		}
	}
	if p.next.is_some() {
		super::methods::read(c, p, actor)?;
	}
	requests(c, p, actor, None)?;
	let bindings = params![selected, actor, None::<String>, PAGE_SIZE as i64 + 1];
	p.results = super::json_rows(
		c,
		&format!(
			"{GRANTS}
		SELECT r.record_json FROM work_results r JOIN works w ON w.id=r.work_id
		WHERE r.work_id IN (SELECT value FROM json_each(?1)) AND (
			?2 IS NULL OR w.owner_agent_id=?2 OR (r.agent_id=?2 AND r.instruction_id IN (
				SELECT instruction_id FROM grants WHERE work_id=r.work_id)))
		ORDER BY r.rowid DESC LIMIT ?4"
		),
		bindings,
	)?;
	p.materials = super::json_rows(
		c,
		&format!(
			"{GRANTS}
		SELECT m.record_json FROM work_materials m JOIN works w ON w.id=m.work_id
		WHERE m.work_id IN (SELECT value FROM json_each(?1)) AND (
			?2 IS NULL OR w.owner_agent_id=?2 OR EXISTS(
				SELECT 1 FROM grants g JOIN json_each(g.material_ids_json) ids
				WHERE g.work_id=m.work_id AND ids.value=m.id))
		ORDER BY m.rowid DESC LIMIT ?4"
		),
		bindings,
	)?;
	p.native_contributions=c.prepare(
		"SELECT n.id,n.work_id,n.requirements_id,n.instruction,n.child_thread_id,n.parent_turn_id,n.parent_item_id
		FROM native_work_contributions n JOIN works w ON w.id=n.work_id
		WHERE n.work_id IN (SELECT value FROM json_each(?1)) AND (?2 IS NULL OR w.owner_agent_id=?2)
		ORDER BY n.rowid DESC LIMIT ?3").map_err(error::sqlite_error)?
		.query_map(params![selected,actor,PAGE_SIZE as i64 + 1],|r|Ok(decodex_core::work::NativeContribution{
			id:r.get(0)?,work_id:r.get(1)?,requirements_id:r.get(2)?,instruction:r.get(3)?,
			child_thread_id:r.get(4)?,parent_turn_id:r.get(5)?,parent_item_id:r.get(6)?,
		})).map_err(error::sqlite_error)?.collect::<Result<_,_>>().map_err(error::sqlite_error)?;
	cap(&mut p.results, &mut p.has_more);
	cap(&mut p.materials, &mut p.has_more);
	cap(&mut p.native_contributions, &mut p.has_more);
	Ok(())
}
