//! Keep Work evidence tied to the selected Work, exact input revision and running service.
use decodex_protocol::{
	AgentActionDto, AgentClient, AgentTimelineContent, EntityId, ItemContextRequest,
	ItemContextResult, WireText,
	work::{
		CollaborationState, ResultSource, Work, WorkCommand, WorkPortfolio, WorkResult, WorkState,
	},
};
use nsh_core::prelude::{
	AnyElement, ComponentBuilder, Element, FluentBuilder, IntoElement, ParentElement, Signal,
	Styled, View, computed, dynamic, px, resource, signal, view, when,
};
use std::sync::Arc;

use super::{
	action, actions, assessment, body, files, group, heading, note, owner_label, rows, source,
	usage,
};
use crate::Client;

pub(super) async fn load(
	profile: decodex_protocol::ClientProfile,
	id: String,
) -> Result<Arc<WorkPortfolio>, &'static str> {
	let id = EntityId::new(id).map_err(|_| "The Work identity is unavailable.")?;
	let reader = AgentClient::new(profile);
	let value = crate::background(async move { reader.work_detail(id).await })
		.await
		.map_err(|_| "Work could not be loaded.")?
		.map_err(|_| "Work changed or is unavailable. Refresh to try again.")?;
	Ok(Arc::new(value))
}

pub(super) fn reader(client: Client, selected: Signal<Option<String>>) -> impl IntoElement {
	read(client, selected, false)
}

pub(super) fn preview(client: Client, id: String) -> impl IntoElement {
	read(client, signal(Some(id)), true)
}

fn read(client: Client, selected: Signal<Option<String>>, compact: bool) -> impl IntoElement {
	let session = source(client);

	let selection = computed(move || Some((session.get()?, selected.get()?)));
	let disclosure = super::inputs::Disclosure::new(move || {
		selection.get();
	});
	let detail = resource(
		move || Some((selection.get()?, super::version(client)?)),
		|(key, _), _| async move {
			let ((profile, _), id) = &key;
			let data = load(profile.clone(), id.clone()).await?;
			Ok((key, data))
		},
	);
	// Keep the mounted editor when another outcome changes. Never show a previous
	// selection, a previous service's data or a failed read as the current one.
	let visible = computed(move || {
		let key = selection.get().ok_or("Connect to read Work.")?;
		if let Some(error) = detail.error() {
			return Err(error);
		}
		detail.with(|value| {
			value
				.filter(|(origin, _)| origin == &key)
				.map(|(_, p)| p.clone())
				.ok_or("Reading Work…")
		})
	});
	when(
		move || selected.get().is_some(),
		move || {
			view()
				.flex_1()
				.gap(px(8.))
				.child(when(
					move || !compact,
					move || {
						actions()
							.child(action("Back to Work", move || selected.set(None)))
							.child(action("Refresh Work", move || detail.refetch()))
					},
				))
				.child(rows(dynamic(move || match visible.get() {
					Ok(portfolio) if compact => super::overview::preview(client, &portfolio),
					Ok(portfolio) => contents(client, &portfolio.works[0], &portfolio, disclosure),
					Err(message) => view().child(note(message)).when(
						compact && message != "Reading Work…",
						|v| {
							v.child(
								actions().child(action("Refresh Work", move || detail.refetch())),
							)
						},
					),
				})))
		},
	)
}

fn contents(
	client: Client,
	work: &Work,
	portfolio: &WorkPortfolio,
	disclosure: super::inputs::Disclosure,
) -> View {
	let owner = work.owner_agent_id.clone();
	let title = work.title.clone();
	let snapshot = client.snapshot.get_untracked();
	let display =
		|id: &str| snapshot.as_ref().map_or_else(|| id.to_owned(), |s| owner_label(s, id));
	let mut controls =
		actions().child(action("Discuss with owner", move || client.discuss_work(&owner, &title)));
	let mut page = view()
		.gap(px(8.))
		.child(heading(format!(
			"{} ({})",
			work.title,
			portfolio
				.next
				.map(|next| super::list::status(next, work.state))
				.unwrap_or("Status unavailable")
		)))
		.child(note(format!("Owner: {}", display(&work.owner_agent_id))))
		.when(work.requirements.goal != work.title, |v| {
			v.child(body(&work.requirements.goal).selectable(true))
		})
		.child(
			body(format!("Completion criteria: {}", work.requirements.criteria)).selectable(true),
		)
		.when_some(work.reason.as_ref(), |v, reason| v.child(note(format!("Reason: {reason}"))))
		.when_some(work.resume_condition.as_ref(), |v, condition| {
			v.child(note(format!("Resume: {condition}")))
		});

	if let Some(label) = &portfolio.plan {
		page = page.child(super::overview::plans::link(client, label));
	}
	if let Some(button) = hold_control(client, work, portfolio) {
		controls = controls.child(button);
		if work.user_hold {
			page = page.child(note(
				"New assignments and completion are on hold. Running tasks can still return results.",
			));
		}
	}
	page = page.child(controls);
	if let Some(panel) = super::feedback::pending(client, work, portfolio, false) {
		page = page.child(panel);
	}
	if let Some(origin) = portfolio.method_origin.as_ref() {
		let id = origin.work_id.clone();
		let open = action("Open original Work", move || super::open_work(client, id.clone()));
		page = page.child(
			group()
				.child(heading("Method"))
				.child(super::keep::methods::details(origin.clone(), open)),
		);
	}
	if let Some(panel) = super::inputs::panel(client, work, portfolio, disclosure) {
		page = page.child(panel);
	}
	if let Some(panel) = super::review::panel(client, work, portfolio) {
		page = page.child(panel);
	}
	if let Some(history) = assessment::delivery(client, work, portfolio) {
		page = page.child(history);
	}
	let mut results = group().child(heading("Results"));
	let mut empty = true;
	for result in portfolio.results.iter().filter(|r| r.work_id == work.id) {
		empty = false;
		let mut row = result_view(client, result, display(&result.agent_id));
		if let Some(check) = assessment::earlier(client, work, portfolio, result) {
			row = row.child(check);
		}
		results = results.child(row);
	}
	page = page.child(results.when(empty, |v| v.child(note("No Results have been recorded."))));
	if let Some(panel) = assessment::review(client, work, portfolio) {
		page = page.child(panel);
	}
	if let Some(revise) = assessment::revise(client, work) {
		page = page.child(revise);
	}
	page = page.child(usage::recorded(client, work)).child(assessment::identities(
		"Work details",
		format!(
			"Work: {}\nRequirements: {}\nSource: {}",
			work.id, work.requirements.id, work.requirements.source
		),
	));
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

pub(super) fn hold_control(
	client: Client,
	work: &Work,
	portfolio: &WorkPortfolio,
) -> Option<super::ButtonElement> {
	let change = hold_action(work)?;
	if !work.user_hold && portfolio.plan.as_ref().is_some_and(|p| !p.started) {
		return None;
	}
	let (label, help) = if work.user_hold {
		("Release hold", "Allow new assignments and completion again.")
	} else {
		(
			"Put on hold",
			"Block new assignments and completion. Running tasks can still return results.",
		)
	};
	Some(
		action(label, move || client.action(change.clone()))
			.accessibility_description(help)
			.tooltip(crate::overlay::hint(help))
			.disabled(move || client.busy.get()),
	)
}

fn hold_action(work: &Work) -> Option<AgentActionDto> {
	if !matches!(work.state, WorkState::Open | WorkState::Blocked) {
		return None;
	}
	let pause = !work.user_hold;
	Some(AgentActionDto::ManageWork {
		agent_id: EntityId::new(&work.owner_agent_id).ok()?,
		command: WorkCommand::SetHold {
			work_id: work.id.clone(),
			expected_requirements: work.requirements.id.clone(),
			held: pause,
		},
	})
}

fn result_view(client: Client, result: &WorkResult, contributor: String) -> View {
	let mut ids = format!("Result: {}\nRequirements: {}", result.id, result.requirements_id);
	if let ResultSource::NativeItem { thread_id, turn_id, item_id } = &result.source {
		ids.push_str(&format!("\nThread: {thread_id}\nTurn: {turn_id}\nItem: {item_id}"));
	}
	let mut panel = view()
		.gap(px(5.))
		.child(crate::timeline::response(&result.summary))
		.child(note(format!("From {contributor}")))
		.when(!result.limits.is_empty(), |v| {
			v.child(note(format!("Limits: {}", result.limits)).selectable(true))
		});
	match &result.source {
		ResultSource::Artifact { path, sha256 } =>
			panel.child(files::artifact(client, path, sha256, ids)),
		ResultSource::NativeItem { thread_id, turn_id, item_id } => {
			panel = panel.child(assessment::identities("Source details", ids));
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
			panel = panel.child(
				actions()
					.child(action("Open contributing Agent", move || client.open(agent.clone())))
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
	use super::hold_action;
	use decodex_protocol::{
		AgentActionDto,
		work::{Work, WorkCommand, WorkRequirements, WorkState},
	};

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
			command: WorkCommand::SetHold { work_id, expected_requirements, held },
		}) = hold_action(&work)
		else {
			panic!("expected a user hold")
		};
		assert_eq!(agent_id.as_str(), "organizer");
		assert_eq!(work_id, "venue");
		assert_eq!(expected_requirements, "capacity-80");
		assert!(held);
		work.user_hold = true;
		work.state = WorkState::Blocked;
		assert!(matches!(
			hold_action(&work),
			Some(AgentActionDto::ManageWork {
				command: WorkCommand::SetHold { held: false, .. },
				..
			})
		));
		work.state = WorkState::Completed;
		assert!(hold_action(&work).is_none());
	}
}
