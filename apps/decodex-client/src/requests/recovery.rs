//! Recovery controls are bound to the selected conversation and the observed event.
//! An unconfirmed input has no retry button. Only a recorded refusal can be sent again.
use nsh_core::prelude::{self, Element as _, IntoElement, ParentElement as _, Styled as _};

use crate::{
	composer,
	requests::{self, Client},
};
use decodex_protocol::{
	AgentActionDto, AgentDispatchStateDto, AgentHistoryEntryDto, AgentHistoryResult,
	AgentMisalignmentDto, EntityId, WireText,
};

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Source {
	pub(super) work: EntityId,
	thread: Option<WireText>,
	runtime: Option<EntityId>,
	state: AgentDispatchStateDto,
}

pub(super) fn selected(client: Client) -> Option<Source> {
	if !client.connected.get() {
		return None;
	}

	let id = client.selected.get()?;
	let snapshot = client.snapshot.get()?;

	if snapshot.connection_initializing || snapshot.archived_work_ids.contains(&id) {
		return None;
	}

	let owner = snapshot.work_items.iter().find(|w| w.id == id)?;

	Some(Source {
		work: EntityId::new(id).ok()?,
		thread: owner.codex_thread_id.as_deref().map(WireText::new).transpose().ok()?,
		runtime: snapshot.runtime_source.clone(),
		state: owner.dispatch_state,
	})
}

pub(super) fn paused(client: Client) -> impl IntoElement {
	let current = prelude::computed(move || findings(client));

	prelude::dynamic(move || {
		let (source, review) = current.get()?;
		let read = prelude::signal(false);
		let panel = prelude::view()
			.gap(prelude::px(8.))
			.child(requests::heading("Conversation paused"))
			.child(requests::note(
				"Codex could not verify that your instructions were followed. Review before continuing.",
			));

		Some(requests::surface(
			panel.child(
				prelude::when(read, move || {
					let review = review.clone();
					let source = source.clone();
					let detail =
						review.explanation.as_deref().filter(|message| !message.trim().is_empty());
					let mut body = prelude::view().gap(prelude::px(8.)).child(
						requests::copy(
							detail.unwrap_or("Findings unavailable. Open another conversation."),
						)
						.selectable(true),
					);

					if let Some(continuation) =
						review.continuation.as_deref().filter(|s| !s.trim().is_empty())
						&& detail.is_some()
					{
						body = body.child(requests::note(continuation).selectable(true)).child(
							requests::row().child(requests::control(
								"Acknowledge findings and continue",
								move || {
									if !client.busy.get_untracked()
										&& let Some(action) =
											acknowledge(&source, &review, findings(client))
									{
										client.action(action);
									}
								},
							)),
						);
					}

					body
				})
				.otherwise(move || {
					requests::row()
						.child(requests::control("Review findings", move || read.set(true)))
				}),
			),
		))
	})
}

pub(crate) fn recovery(client: Client, event_id: i64) -> impl IntoElement {
	prelude::dynamic(move || {
		let (source, label, _) = available(client, event_id)?;

		Some(
			requests::row().child(
				requests::control(label, move || {
					if let Some((current, current_label, action)) = available(client, event_id)
						&& source == current
						&& label == current_label
					{
						client.action(action);
					}
				})
				.min_h(prelude::px(20.))
				.py(prelude::px(0.))
				.px(prelude::px(5.)),
			),
		)
	})
}

fn findings(client: Client) -> Option<(Source, Box<AgentMisalignmentDto>)> {
	let history = client.history.get()?;
	let AgentHistoryResult::Available { misalignment: Some(review), .. } = &*history else {
		return None;
	};

	Some((selected(client)?, review.clone()))
}

fn acknowledge(
	source: &Source,
	review: &AgentMisalignmentDto,
	current: Option<(Source, Box<AgentMisalignmentDto>)>,
) -> Option<AgentActionDto> {
	let (latest, findings) = current?;

	if latest != *source || *findings != *review {
		return None;
	}
	if review.explanation.as_deref()?.trim().is_empty()
		|| review.continuation.as_deref()?.trim().is_empty()
	{
		return None;
	}

	Some(AgentActionDto::ContinueMisalignment {
		work_id: source.work.clone(),
		review_id: WireText::new(&review.review_id).ok()?,
	})
}

fn retry(source: &Source, entry: &AgentHistoryEntryDto) -> Option<(&'static str, AgentActionDto)> {
	let work_id = source.work.clone();
	let event_id = entry.id;

	match entry.kind.as_str() {
		"capacity_retry_pending" => Some((
			"Cancel automatic retry",
			AgentActionDto::CancelCapacityRetry { work_id, event_id },
		)),
		"unsent_input" if source.state == AgentDispatchStateDto::Idle => {
			let receipt = entry.receipt.as_ref()?;

			if receipt.event_kind != "user_message"
				|| receipt.delivered_turn_id.is_some()
				|| receipt.unsent_reason.is_none()
			{
				return None;
			}

			Some((
				"Resend",
				AgentActionDto::RetryInput { work_id, event_id, thread_id: source.thread.clone() },
			))
		},
		_ => None,
	}
}

fn available(client: Client, id: i64) -> Option<(Source, &'static str, AgentActionDto)> {
	if client.busy.get() || client.pending.get().is_some() {
		return None;
	}

	let source = selected(client)?;
	let history = client.history.get()?;
	let AgentHistoryResult::Available { entries, missing_folder: None, misalignment: None, .. } =
		&*history
	else {
		return None;
	};
	let entry = entries.iter().find(|entry| entry.id == id)?;
	let (label, action) = retry(&source, entry)?;

	if matches!(action, AgentActionDto::RetryInput { .. }) && composer::blocked(client) {
		return None;
	}

	Some((source, label, action))
}

#[cfg(test)]
mod tests {
	use crate::requests::recovery::{
		self, AgentActionDto, AgentDispatchStateDto, AgentHistoryEntryDto, AgentMisalignmentDto,
		EntityId, Source, WireText,
	};
	use decodex_protocol::AgentHistoryReceiptDto;

	fn source() -> Source {
		Source {
			work: EntityId::new("work").unwrap(),
			thread: Some(WireText::new("thread").unwrap()),
			runtime: Some(EntityId::new("runtime").unwrap()),
			state: AgentDispatchStateDto::Idle,
		}
	}

	#[test]
	fn stale_or_missing_findings_cannot_continue() {
		let a = source();
		let b = Source { work: EntityId::new("other").unwrap(), ..a.clone() };
		let review = AgentMisalignmentDto {
			review_id: "review".into(),
			explanation: Some("Confirm the scope".into()),
			continuation: Some("Continue".into()),
		};
		let matching = Some((a.clone(), Box::new(review.clone())));

		assert!(
			matches!(recovery::acknowledge(&a,&review,matching.clone()),Some(AgentActionDto::ContinueMisalignment{work_id,..}) if work_id == a.work)
		);
		assert!(recovery::acknowledge(&b, &review, matching).is_none());

		for replacement in [
			AgentMisalignmentDto { review_id: "new".into(), ..review.clone() },
			AgentMisalignmentDto { explanation: None, ..review.clone() },
			AgentMisalignmentDto { continuation: Some(" ".into()), ..review.clone() },
		] {
			assert!(
				recovery::acknowledge(&a, &review, Some((a.clone(), Box::new(replacement))))
					.is_none()
			);
		}
	}

	#[test]
	fn resend_requires_a_confirmed_refusal_and_an_idle_native_owner() {
		let a = source();
		let mut message = AgentHistoryEntryDto {
			answers: vec![],
			native_source: None,
			turn_id: None,
			weather: vec![],
			receipt: Some(AgentHistoryReceiptDto {
				voice: None,
				unsent_reason: None,
				voice_session_id: None,
				event_kind: "user_message".into(),
				delivered_turn_id: None,
				disposed: false,
			}),
			activity: None,
			usage: None,
			duration_ms: None,
			id: 71,
			kind: "unsent_input".into(),
			text: "Question".into(),
			created_at_micros: 0,
		};

		assert!(recovery::retry(&a, &message).is_none());

		message.receipt.as_mut().unwrap().unsent_reason = Some("Busy elsewhere".into());

		assert!(matches!(
			recovery::retry(&a, &message),
			Some(("Resend", AgentActionDto::RetryInput { event_id: 71, .. }))
		));
		assert!(
			recovery::retry(
				&Source { state: AgentDispatchStateDto::Running, ..a.clone() },
				&message
			)
			.is_none()
		);
		assert!(matches!(
			recovery::retry(&Source { thread: None, ..a.clone() }, &message),
			Some(("Resend", AgentActionDto::RetryInput { event_id: 71, thread_id: None, .. }))
		));

		message.receipt.as_mut().unwrap().delivered_turn_id = Some("turn".into());

		assert!(recovery::retry(&a, &message).is_none());

		message.kind = "capacity_retry_pending".into();

		assert!(matches!(
			recovery::retry(&a, &message),
			Some((_, AgentActionDto::CancelCapacityRetry { event_id: 71, .. }))
		));
	}
}
