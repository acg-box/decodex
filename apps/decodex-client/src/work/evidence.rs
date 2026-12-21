//! Keep Work evidence tied to the selected Work, exact input revision and running service.
use decodex_protocol::{
	AgentActionDto, AgentClient, AgentTimelineContent, EntityId, ItemContextRequest,
	ItemContextResult, WireText,
	work::{
		CollaborationState, ResultSource, Work, WorkCommand, WorkPortfolio, WorkResult, WorkState,
	},
};
use nsh_core::prelude::{
	AnyElement, Element, FluentBuilder, IntoElement, ParentElement, Signal, Styled, View, computed,
	dynamic, px, resource, signal, view, when,
};

use super::{
	action, actions, agent_name, body, files, group, heading, note, rows, source, state, usage,
};
use crate::Client;

pub(super) fn reader(client: Client, selected: Signal<Option<String>>) -> impl IntoElement {
	let session = source(client);
	let selection = computed(move || {
		let id = selected.get()?;
		let snapshot = client.snapshot.get()?;
		let work = snapshot.portfolio.works.iter().find(|w| w.id == id)?;
		let waiting = snapshot.portfolio.awaiting_assessment.contains(&id);
		Some((
			id,
			work.owner_agent_id.clone(),
			work.requirements.id.clone(),
			work.state,
			work.user_hold,
			waiting,
		))
	});
	let detail = resource(
		move || Some((session.get()?.0, selection.get()?.0)),
		|(profile, id), _| async move {
			let id = EntityId::new(id).map_err(|_| "The Work identity is unavailable.")?;
			crate::background(async move { AgentClient::new(profile).work_detail(id).await })
				.await
				.map_err(|_| "Work could not be loaded.")?
				.map_err(|_| "Work changed or is unavailable. Refresh to try again.")
		},
	);
	when(
		move || selected.get().is_some(),
		move || {
			view()
				.flex_1()
				.gap(px(8.))
				.child(
					actions()
						.child(action("Back to Work", move || selected.set(None)))
						.child(action("Refresh Work", move || detail.refetch())),
				)
				.child(rows(dynamic(move || {
					let Some((id, owner, revision, status, held, _)) = selection.get() else {
						return view().child(note("This Work is no longer in the current list."));
					};
					if session.get().is_none() {
						return view().child(note("Connect to read Work."));
					}
					if detail.loading() {
						return view().child(note("Reading Work…"));
					}
					if let Some(error) = detail.error() {
						return view().child(note(error));
					}
					detail.with(|portfolio| {
						if let Some(portfolio) = portfolio
							&& let Some(work) = portfolio.works.iter().find(|work| {
								work.id == id
									&& work.owner_agent_id == owner
									&& work.requirements.id == revision
									&& work.state == status
									&& work.user_hold == held
							}) {
							return contents(client, work, portfolio);
						}
						view()
							.child(note("Work changed. Refresh to read its current requirements."))
					})
				})))
		},
	)
}

fn contents(client: Client, work: &Work, portfolio: &WorkPortfolio) -> View {
	let owner = work.owner_agent_id.clone();
	let snapshot = client.snapshot.get_untracked();
	let display = |id: &str| snapshot.as_ref().map(|s| agent_name(s, id)).unwrap_or(id).to_owned();
	let mut controls =
		actions().child(action("Discuss with owner", move || client.open(owner.clone())));
	let mut page = view()
		.gap(px(8.))
		.child(heading(format!("{} ({})", work.title, state(work))))
		.child(note(format!(
			"Owner: {}\nRequirements: {}\nSource: {}",
			display(&work.owner_agent_id),
			work.requirements.id,
			work.requirements.source
		)))
		.child(body(&work.requirements.goal).selectable(true))
		.child(
			body(format!("Completion criteria: {}", work.requirements.criteria)).selectable(true),
		)
		.when_some(work.reason.as_ref(), |v, reason| v.child(note(format!("Reason: {reason}"))))
		.when_some(work.resume_condition.as_ref(), |v, condition| {
			v.child(note(format!("Resume: {condition}")))
		});

	if let Some(change) = hold_action(work) {
		let held = work.user_hold;
		controls = controls.child(
			action(if held { "Resume Work" } else { "Pause Work" }, move || {
				client.action(change.clone());
			})
			.disabled(move || client.busy.get()),
		);
		page = page.child(note(
			"Pausing blocks new contributions and completion. Running actions continue.",
		));
	}
	page = page.child(controls).child(usage::recorded(client, work));
	if let Some(assessment) = &work.assessment {
		page = page.child(
			group()
				.child(heading("Owner assessment"))
				.child(body(&assessment.summary).selectable(true))
				.child(note(format!(
					"Requirements: {}\nResults: {}",
					assessment.requirements_id,
					assessment.result_ids.join(", ")
				)))
				.when(!assessment.limits.is_empty(), |v| {
					v.child(note(format!("Limits: {}", assessment.limits)))
				}),
		);
	}
	let mut results = group().child(heading("Results"));
	let mut empty = true;
	for result in portfolio.results.iter().filter(|r| r.work_id == work.id) {
		empty = false;
		results = results.child(result_view(client, result, display(&result.agent_id)));
	}
	page = page.child(results.when(empty, |v| v.child(note("No Results have been recorded."))));
	for material in portfolio.materials.iter().filter(|m| m.work_id == work.id) {
		page = page.child(
			group()
				.child(heading(format!("Material: {}", material.title)))
				.child(files::reference(client, &material.reference, material.sha256.as_deref())),
		);
	}
	for request in portfolio.collaborations.iter().filter(|r| r.work_id == work.id) {
		page = page.child(contribution(client, request, display(&request.recipient_agent_id)));
	}
	for native in portfolio.native_contributions.iter().filter(|n| n.work_id == work.id) {
		page = page.child(
			group()
				.child(heading(format!("Subagent: {}", native.id)))
				.child(body(&native.instruction).selectable(true))
				.child(note(format!(
					"Requirements: {}\nThread: {}",
					native.requirements_id,
					native
						.child_thread_id
						.as_deref()
						.unwrap_or("Unconfirmed. Check history before starting another Subagent.")
				))),
		);
	}
	page.when(portfolio.has_more, |v| {
		v.child(note("More evidence is in storage. Ask the owner to review it before assessment."))
	})
}

fn contribution(
	client: Client,
	request: &decodex_protocol::work::CollaborationRequest,
	name: String,
) -> View {
	let status = match request.state {
		CollaborationState::Pending => "Pending",
		CollaborationState::Accepted => "Accepted",
		CollaborationState::Returned => "Returned",
		CollaborationState::Closed => "Closed",
	};
	let recipient = request.recipient_agent_id.clone();
	group()
		.child(heading(format!("Collaboration with {name} ({status})")))
		.child(note(if request.required {
			"Required contribution"
		} else {
			"Optional contribution"
		}))
		.child(body(&request.instruction.text).selectable(true))
		.child(note(format!(
			"Requirements: {}\nInstruction: {}",
			request.instruction.requirements_id, request.instruction.id
		)))
		.when_some(request.outcome.as_ref(), |v, outcome| {
			v.child(note(format!("Outcome: {}", outcome.replace('_', " "))))
		})
		.when_some(request.note.as_ref(), |v, message| v.child(note(message)))
		.child(actions().child(action("Open contributor", move || client.open(recipient.clone()))))
}

fn hold_action(work: &Work) -> Option<AgentActionDto> {
	if !matches!(work.state, WorkState::Open | WorkState::Blocked) {
		return None;
	}
	let pause = !work.user_hold;
	Some(AgentActionDto::ManageWork {
		agent_id: EntityId::new(&work.owner_agent_id).ok()?,
		command: WorkCommand::SetState {
			work_id: work.id.clone(),
			expected_requirements: work.requirements.id.clone(),
			state: if pause { WorkState::Blocked } else { WorkState::Open },
			reason: pause.then(|| "User paused this Work".into()),
			resume_condition: pause.then(|| "Explicit user release".into()),
			user_hold: pause,
		},
	})
}

fn result_view(client: Client, result: &WorkResult, contributor: String) -> View {
	let mut panel = view()
		.gap(px(5.))
		.child(body(&result.summary).selectable(true))
		.child(note(format!(
			"Result: {}\nAgent: {contributor}\nRequirements: {}",
			result.id, result.requirements_id
		)))
		.when(!result.limits.is_empty(), |v| v.child(note(format!("Limits: {}", result.limits))));
	match &result.source {
		ResultSource::Artifact { path, sha256 } =>
			panel.child(files::reference(client, path, Some(sha256))),
		ResultSource::NativeItem { thread_id, turn_id, item_id } => {
			let agent = result.agent_id.clone();
			let work = client
				.snapshot
				.get_untracked()
				.and_then(|s| {
					s.work_items
						.iter()
						.find(|w| w.codex_thread_id.as_ref() == Some(thread_id))
						.map(|w| w.id.clone())
				})
				.unwrap_or_else(|| agent.clone());
			let request = item_request(&work, thread_id, turn_id, item_id);
			let show = signal(false);
			panel = panel
				.child(
					note(format!("Thread: {thread_id}\nTurn: {turn_id}\nItem: {item_id}"))
						.selectable(true),
				)
				.child(
					actions()
						.child(action("Open contributing Agent", move || {
							client.open(agent.clone())
						}))
						.when(request.is_some(), |v| {
							v.child(dynamic(move || {
								action(
									if show.get() { "Hide source" } else { "Read source" },
									move || show.update(|open| *open = !*open),
								)
							}))
						}),
				);
			panel.child(when(move || show.get(), move || native_item(client, request.clone())))
		},
	}
}

pub(super) fn item_request(
	work: &str,
	thread: &str,
	turn: &str,
	item: &str,
) -> Option<ItemContextRequest> {
	Some(ItemContextRequest {
		work_id: EntityId::new(work).ok()?,
		thread_id: EntityId::new(thread).ok()?,
		turn_id: WireText::new(turn).ok()?,
		item_id: WireText::new(item).ok()?,
		cursor: None,
		before: false,
	})
}

pub(super) fn native_item(client: Client, request: Option<ItemContextRequest>) -> AnyElement {
	let source = resource(
		move || Some((client.profile.get()?, request.clone()?)),
		|(profile, request), _| async move {
			let exact = request.clone();
			let Ok(Ok(ItemContextResult::Available { items, .. })) = crate::background(
				async move { AgentClient::new(profile).item_context(exact).await },
			)
			.await
			else {
				return Err(());
			};
			items
				.into_iter()
				.find_map(|item| match item {
					AgentTimelineContent::Item {
						item_id,
						turn_id,
						text,
						activity,
						truncated,
						..
					} if item_id == request.item_id.as_str()
						&& turn_id == request.turn_id.as_str() =>
					{
						let value = if text.is_empty() {
							activity
								.map(|a| format!("{}\n{}", a.label, a.detail))
								.unwrap_or_default()
						} else {
							text
						};
						(!value.is_empty()).then_some((value, truncated))
					},
					_ => None,
				})
				.ok_or(())
		},
	);
	dynamic(move || {
		if source.loading() {
			return view().child(note("Reading the original item…"));
		}
		source.with(|value| match value {
			Some((value, truncated)) => view()
				.child(crate::timeline::response(value))
				.when(*truncated, |v| v.child(note("This item is incomplete."))),
			None => view().child(note(
				"The original item is unavailable. Open the contributing Agent to check the source.",
			)),
		})
	})
}

#[cfg(test)]
mod tests {
	use decodex_protocol::{
		AgentActionDto,
		work::{Work, WorkCommand, WorkRequirements, WorkState},
	};

	use super::hold_action;

	#[test]
	fn pausing_only_changes_the_selected_outcome_and_revision() {
		let mut work = Work {
			id: "venue".into(),
			owner_agent_id: "organizer".into(),
			project_id: None,
			title: "Venue capacity".into(),
			state: WorkState::Open,
			requirements: WorkRequirements {
				id: "capacity-80".into(),
				goal: "Check capacity".into(),
				criteria: "Seats for 80".into(),
				source: "event:81".into(),
			},
			reason: None,
			resume_condition: None,
			user_hold: false,
			assessment: None,
		};
		let Some(AgentActionDto::ManageWork {
			agent_id,
			command: WorkCommand::SetState { work_id, expected_requirements, state, user_hold, .. },
		}) = hold_action(&work)
		else {
			panic!("expected a user hold")
		};
		assert_eq!(agent_id.as_str(), "organizer");
		assert_eq!(work_id, "venue");
		assert_eq!(expected_requirements, "capacity-80");
		assert_eq!(state, WorkState::Blocked);
		assert!(user_hold);
		work.user_hold = true;
		work.state = WorkState::Blocked;
		assert!(matches!(
			hold_action(&work),
			Some(AgentActionDto::ManageWork {
				command: WorkCommand::SetState { state: WorkState::Open, user_hold: false, .. },
				..
			})
		));
		work.state = WorkState::Completed;
		assert!(hold_action(&work).is_none());
	}
}
