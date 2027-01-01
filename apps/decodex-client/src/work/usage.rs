//! Work attribution is based on recorded turns. Do not extrapolate missing usage.
use nsh_core::prelude::{
	self, Element as _, FluentBuilder as _, ParentElement as _, Styled as _, Text, View,
};

use crate::{
	Client, motion,
	work::{self},
};
use decodex_protocol::{
	AgentClient, EntityId, UsageEvidenceResult, UsageEvidenceScope, UsageEvidenceSource,
	UsageEvidenceTotals, work::Work,
};

pub(super) fn recorded(client: Client, work: &Work) -> View {
	let Ok(work_id) = EntityId::new(&work.id) else { return prelude::view() };

	panel(client, UsageEvidenceScope::Work { work_id })
}

pub(super) fn agent(client: Client, id: &str) -> View {
	let Ok(agent_id) = EntityId::new(id) else { return prelude::view() };

	panel(client, UsageEvidenceScope::Agent { agent_id })
}

fn panel(client: Client, scope: UsageEvidenceScope) -> View {
	super::disclosure("Recorded usage", false, move || {
		let scope = scope.clone();
		let session = work::source(client);
		let usage = prelude::resource(
			move || {
				let (profile, runtime) = session.get()?;

				Some((profile, runtime?, scope.clone()))
			},
			|(profile, runtime, scope), _| async move {
				let result = crate::background(async move {
					AgentClient::new(profile).usage_evidence(scope).await
				})
				.await
				.map_err(|_| ())?
				.map_err(|_| ())?;

				match &result {
					UsageEvidenceResult::Available { source, .. } if *source == runtime =>
						Ok(result),
					_ => Err(()),
				}
			},
		);

		prelude::view().child(prelude::dynamic(move || {
			if usage.loading() {
				return prelude::view().child(work::note("Reading usage records…"));
			}
			if session.get().and_then(|(_, runtime)| runtime).is_none() || usage.error().is_some() {
				return prelude::view().child(work::note("Usage records are unavailable.")).child(
					work::actions().child(work::action("Refresh", move || usage.refetch())),
				);
			}

			usage.with(records).child(
				work::actions().child(work::action("Refresh usage", move || usage.refetch())),
			)
		}))
	})
}

fn records(value: Option<&UsageEvidenceResult>) -> View {
	let Some(UsageEvidenceResult::Available { scope, totals, sources, sources_truncated, .. }) =
		value
	else {
		return prelude::view().child(work::note("Usage records are unavailable."));
	};

	if totals.turns == 0 {
		return prelude::view().child(work::note(match scope {
			UsageEvidenceScope::Work { .. } => "No turns are recorded for this task.",
			UsageEvidenceScope::Agent { .. } => "No turns are recorded for this Agent.",
		}));
	}

	let coverage = match scope {
		UsageEvidenceScope::Work { .. } => "Shared turns are excluded.".to_owned(),
		UsageEvidenceScope::Agent { .. } => format!(
			"Shared turns count once. Turns not linked to a task: {}",
			totals.unattributed_turns
		),
	};
	let panel =
		prelude::view()
			.gap(prelude::px(6.))
			.child(work::note(summary(totals)))
			.child(work::note(coverage))
			.child(work::note(
				"Missing usage is excluded. Turn durations can overlap. Token totals do not represent billing.",
			))
			.child(motion::scroll().max_h(prelude::px(240.)).child(
				prelude::view().gap(prelude::px(8.)).children(sources.iter().map(source_row)),
			))
			.when(*sources_truncated, |v| {
				v.child(work::note(
					"This preview omits some sources. Totals include all matching records.",
				))
			});
	let copy = serde_json::to_string_pretty(&value).ok();

	panel.when_some(copy, |v, data| {
		v.child(work::actions().child(work::action("Copy usage evidence", move || {
			drop(prelude::set_clipboard_text(data.clone()));
		})))
	})
}

fn source_row(row: &UsageEvidenceSource) -> Text {
	let work =
		if row.work_ids.is_empty() { "Unattributed".into() } else { row.work_ids.join(", ") };
	let more = if row.work_count > row.work_ids.len() as u64 { "…" } else { "" };
	let receipt = row.event_id.map_or_else(|| "Not retained".to_owned(), |id| id.to_string());

	work::note(format!(
        "Agent: {}\nThread: {}\nTurn: {}\nTasks: {work}{more}\nReceipt: {receipt}\nInput tokens: {}\nOutput tokens: {}\nDuration: {}",
        row.agent_id, row.thread_id, row.turn_id, count(row.input_tokens), count(row.output_tokens), elapsed(row.duration_ms)
    )).selectable(true)
}

fn count(amount: Option<u64>) -> String {
	amount.map_or_else(|| "Unknown".into(), |n| n.to_string())
}

fn elapsed(ms: Option<u64>) -> String {
	ms.map_or_else(|| "Unknown".into(), crate::timeline::metrics::duration)
}

fn summary(totals: &UsageEvidenceTotals) -> String {
	let tokens = (totals.token_turns > 0).then_some((totals.input_tokens, totals.output_tokens));
	let duration = (totals.duration_turns > 0).then_some(totals.duration_ms);

	format!(
		"Recorded turns: {}\nShared turns: {}\nInput tokens: {}\nOutput tokens: {}\nTurns with token counts: {}\nDuration: {}\nTurns with duration: {}",
		totals.turns,
		totals.shared_turns,
		count(tokens.map(|t| t.0)),
		count(tokens.map(|t| t.1)),
		totals.token_turns,
		elapsed(duration),
		totals.duration_turns
	)
}

#[cfg(test)]
mod tests {
	use crate::work::usage::{self};

	#[test]
	fn missing_usage_differs_from_measured_zero() {
		assert_eq!(usage::count(None), "Unknown");
		assert_eq!(usage::count(Some(0)), "0");
		assert_eq!(usage::elapsed(None), "Unknown");
		assert_eq!(usage::elapsed(Some(0)), "0s");
		assert_eq!(usage::elapsed(Some(32)), "32ms");
		assert_eq!(usage::elapsed(Some(96_000)), "1m 36s");
	}
}
