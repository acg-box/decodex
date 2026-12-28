//! Keep Work evidence tied to the selected Work, exact input revision and running service.
use decodex_protocol::{
	AgentActionDto, AgentClient, AgentTimelineContent, EntityId, ItemContextRequest,
	ItemContextResult, WireText,
	work::{
		CollaborationState, ResultSource, Work, WorkAssessment, WorkCommand, WorkPortfolio,
		WorkResult, WorkState,
	},
};
use nsh_core::prelude::{
	AnyElement, ComponentBuilder, Element, FluentBuilder, FontWeight, IntoElement, ParentElement,
	Signal, Styled, View, computed, dynamic, px, resource, signal, view, when,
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
		move || Some((selection.get()?, super::delivery_version(client)?)),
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
							.justify_between()
							.child(
								super::control("Back to Work", move || selected.set(None))
									.flex_row()
									.items_center()
									.gap(px(5.))
									.px(px(2.))
									.child(crate::icon("chevron-left", 12., super::muted))
									.child(body("Work")),
							)
							.child(dynamic(move || {
								let data = visible.get().ok()?;
								let work = data.works.first()?;
								let owner = work.owner_agent_id.clone();
								let title = work.title.clone();
								let start = start_control(client, work, &data);
								Some(
									actions()
										.when(start.is_none(), |v| {
											v.children(hold_control(client, work, &data))
										})
										.child(super::owner_action(client, owner, Some(title)))
										.children(start),
								)
							}))
					},
				))
				.child(rows(dynamic(move || match visible.get() {
					Ok(portfolio) if compact => super::overview::preview(client, &portfolio),
					Ok(portfolio) => contents(client, &portfolio, disclosure),
					Err(message) =>
						view().child(note(message)).when(message != "Reading Work…", |v| {
							v.child(
								actions().child(action("Refresh Work", move || detail.refetch())),
							)
						}),
				})))
		},
	)
}

fn contents(
	client: Client,
	portfolio: &Arc<WorkPortfolio>,
	disclosure: super::inputs::Disclosure,
) -> View {
	let work = &portfolio.works[0];
	let owner = work.owner_agent_id.clone();
	let title = work.title.clone();
	let display = client
		.snapshot
		.with_untracked(|s| s.as_ref().map_or_else(|| owner.clone(), |s| owner_label(s, &owner)));
	let delivered = work.assessment.as_ref().filter(|a| {
		work.state == WorkState::Completed && a.requirements_id == work.requirements.id
	});
	let receipt = portfolio
		.acceptances
		.iter()
		.find(|a| a.work_id == work.id && a.requirements.id == work.requirements.id);
	let status = if let Some(accepted) = receipt.filter(|_| delivered.is_some()) {
		let by = if accepted.by_user { "you" } else { &display };
		let date = crate::catalog::timestamp(accepted.accepted_at_micros);
		format!("Accepted by {by} on {date}")
	} else {
		let state = portfolio
			.next
			.map(|n| super::list::status(n, work.state))
			.unwrap_or("Status unavailable");
		format!("{display} ({state})")
	};
	let mut page = view().min_w_0().gap(px(14.)).child(
		view()
			.gap(px(4.))
			.child(
				heading(&title)
					.selectable(true)
					.text_size(px(19.))
					.line_height(px(26.))
					.font_weight(FontWeight::SEMIBOLD),
			)
			.child(note(status).text_size(px(12.))),
	);
	if let Some(delivery) = delivered {
		page = page.child(delivery_summary(client, work, portfolio, delivery));
	} else {
		page = page.children(reason(work)).child(requirements(work));
	}
	if work.user_hold {
		page = page.child(note(
			"New assignments and completion are on hold. Running tasks can still return results.",
		));
	}
	if let Some(plan) = &portfolio.plan {
		page = page.child(super::overview::plans::link(client, plan));
	}
	let pending = portfolio.decisions.iter().any(|d| {
		d.requirements_id == work.requirements.id
			&& d.answer.is_none()
			&& matches!(work.state, WorkState::Open | WorkState::Blocked)
	});
	if pending && let Some(panel) = super::review::panel(client, work, portfolio) {
		page = page.child(panel);
	}
	if !portfolio.links.is_empty()
		&& let Some(panel) = super::inputs::panel(client, work, portfolio, disclosure)
	{
		page = page.child(panel);
	}
	if portfolio.has_more {
		page = page.child(note(
			"More evidence is in storage. Ask the owner to review it before assessment.",
		));
	}
	if delivered.is_none() {
		page = page.child(results(client, work, portfolio));
		if let Some(panel) = assessment::review(client, work, portfolio) {
			page = page.child(panel);
		}
	}
	if let Some(panel) = super::feedback::pending(client, work, portfolio, false) {
		page = page.child(panel);
	}
	if let Some(accepted) = receipt
		&& let Some(panel) = super::feedback::delivery(client, work, portfolio, accepted)
	{
		page = page.child(panel);
	}
	if let Some(origin) = portfolio.method_origin.clone() {
		let id = origin.work_id.clone();
		page = page.child(super::disclosure("Method used", false, move || {
			let id = id.clone();
			let open = action("Open original Work", move || super::open_work(client, id.clone()));
			super::keep::methods::details(origin.clone(), open)
		}));
	}
	if let Some(earlier) = assessment::earlier_deliveries(client, portfolio) {
		page = page.child(earlier);
	}
	page.child(extra_details(client, portfolio.clone(), delivered.is_some(), pending, disclosure))
}

// Only an unambiguous, current reply from the owner can replace the assessment
// on first read. Files, mixed deliveries and incomplete pages keep the overview.
fn single_reply<'a>(work: &Work, results: &'a [WorkResult]) -> Option<&'a WorkResult> {
	let mut reply = None;
	for id in &work.assessment.as_ref()?.result_ids {
		let result = results.iter().find(|r| &r.id == id && r.work_id == work.id)?;
		if !matches!(result.source, ResultSource::NativeItem { .. }) {
			return None;
		}
		if result.native_contribution_id.is_some() {
			continue;
		}
		if reply.is_some()
			|| result.instruction_id.is_some()
			|| result.agent_id != work.owner_agent_id
			|| result.requirements_id != work.requirements.id
		{
			return None;
		}
		reply = Some(result);
	}
	reply
}

fn delivery_summary(
	client: Client,
	work: &Work,
	portfolio: &WorkPortfolio,
	delivery: &WorkAssessment,
) -> View {
	let reply = single_reply(work, &portfolio.results);
	let mut summary = view().gap(px(10.));
	if let Some(result) = reply {
		let limits =
			if result.limits.trim().is_empty() { &delivery.limits } else { &result.limits };
		summary = summary
			.child(original_item(
				client,
				result_request(client, result),
				Some(result.summary.clone()),
			))
			.when(!limits.trim().is_empty(), |v| {
				v.child(note(format!("Limits: {limits}")).selectable(true))
			});
	} else {
		summary = summary.child(assessment_summary(delivery));
	}
	let mut included = delivery
		.result_ids
		.iter()
		.filter_map(|id| portfolio.results.iter().find(|r| &r.id == id && r.work_id == work.id))
		.collect::<Vec<_>>();
	let missing = included.len() != delivery.result_ids.len();
	included.sort_by_key(|r| !matches!(r.source, ResultSource::Artifact { .. }));
	let mut contributions = Vec::new();
	for result in included {
		if reply.is_some_and(|r| r.id == result.id) {
			continue;
		}
		if matches!(result.source, ResultSource::NativeItem { .. })
			&& result.native_contribution_id.is_some()
		{
			let label = portfolio
				.native_contributions
				.iter()
				.find(|n| {
					Some(&n.id) == result.native_contribution_id.as_ref()
						&& n.work_id == result.work_id
				})
				.map(|n| crate::timeline::assignment_label(&n.instruction).to_owned());
			contributions.push((label, result.clone()));
			continue;
		}
		summary = summary.child(match &result.source {
			ResultSource::Artifact { path, sha256 } => files::delivery(client, path, sha256),
			ResultSource::NativeItem { .. } => read_source(client, result),
		});
		if !result.limits.trim().is_empty() && result.limits.trim() != delivery.limits.trim() {
			summary =
				summary.child(note(format!("Result limits: {}", result.limits)).selectable(true));
		}
	}
	if !contributions.is_empty() {
		summary = summary.child(super::disclosure(
			format!("Subagent contributions ({})", contributions.len()),
			false,
			move || {
				view().gap(px(14.)).children(contributions.iter().map(|(label, r)| {
					view()
						.gap(px(4.))
						.when_some(label.as_deref(), |v, title| {
							v.child(heading(title).number_of_lines(2).selectable(true))
						})
						.child(body(&r.summary).selectable(true))
						.when(!r.limits.is_empty(), |v| {
							v.child(note(format!("Limits: {}", r.limits)).selectable(true))
						})
				}))
			},
		));
	}
	if missing {
		summary = summary.child(note("An original result is outside this page of evidence."));
	}

	summary
}

fn assessment_summary(delivery: &WorkAssessment) -> View {
	view()
		.gap(px(10.))
		.child(crate::timeline::response(&delivery.summary))
		.when(!delivery.limits.trim().is_empty(), |v| {
			v.child(note(format!("Limits: {}", delivery.limits)).selectable(true))
		})
}

fn extra_details(
	client: Client,
	data: Arc<WorkPortfolio>,
	completed: bool,
	pending: bool,
	disclosure: super::inputs::Disclosure,
) -> View {
	group().child(super::disclosure("Details", false, move || {
		let work = &data.works[0];
		let mut extra = view().gap(px(10.));
		if completed {
			if let Some(assessment) = &work.assessment
				&& single_reply(work, &data.results).is_some()
			{
				extra = extra.child(heading("Acceptance")).child(assessment_summary(assessment));
			}
			extra = extra
				.when(
					work.requirements.goal.trim() != work.title.trim()
						|| work.requirements.criteria.trim() != work.requirements.goal.trim(),
					|v| v.child(heading("Original request")),
				)
				.child(requirements(work))
				.child(results(client, work, &data));
		}
		if ready(&data) {
			extra = extra.child(actions().children(hold_control(client, work, &data)));
		}
		if !pending && let Some(panel) = super::review::panel(client, work, &data) {
			extra = extra.child(panel);
		}
		if data.links.is_empty()
			&& let Some(panel) = super::inputs::panel(client, work, &data, disclosure)
		{
			extra = extra.child(panel);
		}
		extra.child(details(client, work, &data))
	}))
}

pub(super) fn reason(work: &Work) -> Option<View> {
	let resume = work.resume_condition.as_deref().filter(|s| !s.trim().is_empty());
	let reason = work.reason.as_deref().filter(|s| !s.trim().is_empty() && Some(*s) != resume);
	(resume.is_some() || reason.is_some()).then(|| {
		view()
			.gap(px(4.))
			.when_some(resume, |v, condition| {
				v.child(heading("To resume")).child(body(condition).selectable(true))
			})
			.when_some(reason, |v, why| {
				if resume.is_some() {
					v.child(note(why).selectable(true))
				} else {
					v.child(body(why).selectable(true))
				}
			})
	})
}

fn requirements(work: &Work) -> View {
	let r = &work.requirements;
	view()
		.gap(px(5.))
		.when(r.goal.trim() != work.title.trim(), |v| v.child(body(&r.goal).selectable(true)))
		.when(r.criteria.trim() != r.goal.trim(), |v| {
			v.child(note(format!("Completion criteria: {}", r.criteria)).selectable(true))
		})
}

fn contributor(client: Client, id: &str) -> String {
	client
		.snapshot
		.with_untracked(|s| s.as_ref().map_or_else(|| id.to_owned(), |s| owner_label(s, id)))
}

fn results(client: Client, work: &Work, portfolio: &WorkPortfolio) -> View {
	let mut panel = view().gap(px(10.));
	for result in portfolio.results.iter().filter(|r| r.work_id == work.id) {
		let included = work.assessment.as_ref().filter(|a| {
			work.state == WorkState::Completed
				&& a.requirements_id == work.requirements.id
				&& a.result_ids.contains(&result.id)
		});
		let mut row = result_view(client, result, contributor(client, &result.agent_id), included);
		if let Some(check) = assessment::earlier(client, work, portfolio, result) {
			row = row.child(check);
		}
		panel = panel.child(group().child(row));
	}
	panel
}

fn details(client: Client, work: &Work, portfolio: &WorkPortfolio) -> View {
	let mut page = view().gap(px(8.));
	if let Some(revise) = assessment::revise(client, work) {
		page = page.child(revise);
	}
	let mut ids = format!(
		"Work: {}\nRequirements: {}\nSource: {}",
		work.id, work.requirements.id, work.requirements.source
	);
	if let Some(a) = &work.assessment {
		ids.push_str(&format!("\nAccepted results: {}", a.result_ids.join(", ")));
		if !a.input_check_ids.is_empty() {
			ids.push_str(&format!("\nInput checks: {}", a.input_check_ids.join(", ")));
		}
	}
	page = page
		.child(usage::recorded(client, work))
		.child(assessment::identities("Work details", ids));
	for material in portfolio.materials.iter().filter(|m| m.work_id == work.id) {
		page = page.child(
			group()
				.child(heading(format!("Material: {}", material.title)))
				.child(files::reference(client, &material.reference, material.sha256.as_deref())),
		);
	}
	for request in portfolio.collaborations.iter().filter(|r| r.work_id == work.id) {
		page = page.child(contribution(
			client,
			request,
			contributor(client, &request.recipient_agent_id),
		));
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
	page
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

fn ready(p: &WorkPortfolio) -> bool {
	p.plan.is_none() && p.next == Some(decodex_protocol::work::WorkNext::Ready)
}

fn start_control(client: Client, work: &Work, p: &WorkPortfolio) -> Option<super::ButtonElement> {
	if !ready(p) || work.user_hold || work.state != WorkState::Open {
		return None;
	}
	let owner = work.owner_agent_id.clone();
	let request = AgentActionDto::ManageWork {
		agent_id: EntityId::new(&owner).ok()?,
		command: WorkCommand::Start {
			work_id: work.id.clone(),
			expected_requirements: work.requirements.id.clone(),
		},
	};
	let help = "Send the saved request to the owner. Uses account quota.";
	Some(
		super::primary("Start task", move || {
			if client.busy.get_untracked() {
				return;
			}
			let owner = owner.clone();
			client.track(request.clone(), move |result| match result {
				crate::client::ActionResult::Accepted(_) => client.open(owner),
				crate::client::ActionResult::Rejected => client.refresh(),
				crate::client::ActionResult::Unknown =>
					client.error("Start status is unknown. Check Work before trying again.".into()),
			});
		})
		.accessibility_description(help)
		.tooltip(crate::overlay::hint(help))
		.disabled(move || client.busy.get() || !client.connected.get()),
	)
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

fn result_view(
	client: Client,
	result: &WorkResult,
	contributor: String,
	included: Option<&WorkAssessment>,
) -> View {
	let mut ids = format!("Result: {}\nRequirements: {}", result.id, result.requirements_id);
	if let ResultSource::NativeItem { thread_id, turn_id, item_id } = &result.source {
		ids.push_str(&format!("\nThread: {thread_id}\nTurn: {turn_id}\nItem: {item_id}"));
	}
	let mut panel = view()
		.gap(px(5.))
		.when(included.is_none_or(|a| a.summary.trim() != result.summary.trim()), |v| {
			v.child(crate::timeline::response(&result.summary))
		})
		.child(note(format!("From {contributor}")))
		.when(
			!result.limits.is_empty()
				&& included.is_none_or(|a| a.limits.trim() != result.limits.trim()),
			|v| v.child(note(format!("Limits: {}", result.limits)).selectable(true)),
		);
	match &result.source {
		ResultSource::Artifact { path, sha256 } =>
			panel.child(files::artifact(client, path, sha256, ids)),
		ResultSource::NativeItem { .. } => {
			let agent = result.agent_id.clone();
			panel = panel.child(assessment::identities("Source details", ids));
			panel
				.child(
					actions().child(action("Open contributing Agent", move || {
						client.open(agent.clone())
					})),
				)
				.child(read_source(client, result))
		},
	}
}

fn result_request(client: Client, result: &WorkResult) -> Option<ItemContextRequest> {
	let ResultSource::NativeItem { thread_id, turn_id, item_id } = &result.source else {
		return None;
	};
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
	item_request(&work, thread_id, turn_id, item_id)
}

fn read_source(client: Client, result: &WorkResult) -> View {
	let Some(request) = result_request(client, result) else {
		return view().child(note("The original message is unavailable."));
	};
	super::disclosure("Read source", false, move || {
		view().child(native_item(client, Some(request.clone())))
	})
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
	original_item(client, request, None)
}

fn item_text(
	item: AgentTimelineContent,
	request: &ItemContextRequest,
	reply_only: bool,
) -> Option<(String, bool)> {
	let AgentTimelineContent::Item {
		item_id,
		turn_id,
		kind,
		text,
		activity,
		attachments,
		truncated,
		..
	} = item
	else {
		return None;
	};
	if item_id != request.item_id.as_str() || turn_id != request.turn_id.as_str() {
		return None;
	}
	if reply_only
		&& (kind != "agentMessage" || activity.is_some() || truncated || !attachments.is_empty())
	{
		return None;
	}
	let value = if text.is_empty() {
		activity.map(|a| format!("{}\n{}", a.label, a.detail)).unwrap_or_default()
	} else {
		text
	};
	(!value.trim().is_empty()).then_some((value, truncated))
}

fn original_item(
	client: Client,
	request: Option<ItemContextRequest>,
	saved_summary: Option<String>,
) -> AnyElement {
	let reply_only = saved_summary.is_some();
	let source = resource(
		move || Some((client.profile.get()?, request.clone()?)),
		move |(profile, request), _| async move {
			let exact = request.clone();
			let Ok(Ok(ItemContextResult::Available { request: echoed, items, .. })) =
				crate::background(
					async move { AgentClient::new(profile).item_context(exact).await },
				)
				.await
			else {
				return Err(());
			};
			if echoed != request {
				return Err(());
			}
			items.into_iter().find_map(|item| item_text(item, &request, reply_only)).ok_or(())
		},
	);
	dynamic(move || {
		if source.loading() {
			return view().child(note("Reading the original item…"));
		}
		source.with(|value| match (value, &saved_summary) {
			(Some((value, truncated)), _) => view()
				.child(crate::timeline::response(value))
				.when(*truncated, |v| v.child(note("This item is incomplete."))),
			(None, Some(summary)) => view()
				.gap(px(5.))
				.child(note("Saved summary. Check Details for the original source."))
				.child(crate::timeline::response(summary)),
			(None, None) => view().child(note(
				"The original item is unavailable. Open the contributing Agent to check the source.",
			)),
		})
	})
}

#[cfg(test)]
mod tests {
	use super::{hold_action, item_request, item_text, single_reply};
	use decodex_protocol::{
		AgentActionDto, AgentTimelineContent,
		work::{
			ResultSource, Work, WorkAssessment, WorkCommand, WorkRequirements, WorkResult,
			WorkState,
		},
	};

	fn venue() -> Work {
		Work {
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
		}
	}

	#[test]
	fn only_one_accepted_owner_message_can_lead_the_delivery() {
		let mut work = venue();
		work.state = WorkState::Completed;
		work.assessment = Some(WorkAssessment {
			input_check_ids: vec![],
			requirements_id: work.requirements.id.clone(),
			result_ids: vec!["check".into(), "reply".into()],
			summary: "Verified seats".into(),
			limits: String::new(),
		});
		let reply = WorkResult {
			id: "reply".into(),
			work_id: work.id.clone(),
			agent_id: work.owner_agent_id.clone(),
			requirements_id: work.requirements.id.clone(),
			instruction_id: None,
			native_contribution_id: None,
			source: ResultSource::NativeItem {
				thread_id: "t".into(),
				turn_id: "a".into(),
				item_id: "m".into(),
			},
			summary: "80 seats".into(),
			limits: String::new(),
		};
		let mut check = WorkResult {
			id: "check".into(),
			native_contribution_id: Some("visit".into()),
			..reply.clone()
		};
		assert!(single_reply(&work, std::slice::from_ref(&reply)).is_none());
		assert!(single_reply(&work, std::slice::from_ref(&check)).is_none());
		let results = [check.clone(), reply.clone()];
		assert_eq!(single_reply(&work, &results), Some(&reply));
		check.native_contribution_id = None;
		assert!(single_reply(&work, &[check.clone(), reply.clone()]).is_none());
		check.source = ResultSource::Artifact { path: "map.pdf".into(), sha256: "0".repeat(64) };
		assert!(single_reply(&work, &[check, reply]).is_none());
	}

	#[test]
	fn an_automatic_preview_requires_exact_complete_message_text() {
		let request = item_request("venue", "t", "a", "m").unwrap();
		let item = |turn: &str, id: &str, kind: &str, truncated| AgentTimelineContent::Item {
			turn_id: turn.into(),
			item_id: id.into(),
			kind: kind.into(),
			phase: None,
			text: "80 seats".into(),
			truncated,
			activity: None,
			collaboration: None,
			attachments: vec![],
		};
		let exact = item("a", "m", "agentMessage", false);
		assert_eq!(item_text(exact, &request, true), Some(("80 seats".into(), false)));
		for other in [
			item("a", "m", "agentMessage", true),
			item("a", "m", "commandExecution", false),
			item("b", "m", "agentMessage", false),
			item("a", "other", "agentMessage", false),
		] {
			assert!(item_text(other, &request, true).is_none());
		}
		assert_eq!(
			item_text(item("a", "m", "agentMessage", true), &request, false),
			Some(("80 seats".into(), true))
		);
	}

	#[test]
	fn pausing_only_changes_the_selected_outcome_and_revision() {
		let mut work = venue();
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
