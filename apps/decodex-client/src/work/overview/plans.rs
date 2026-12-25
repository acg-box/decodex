//! Drafts use Work's scoped read and native Agent conversation. Opening a draft
//! does not create assignments. Only the receipt for this choice changes the page.
use super::{Client, Context, Page, WorkView, project_filter};
use crate::{
	Section,
	client::ActionResult,
	work::{action, actions, body, control, group, heading, note, owner_label, primary, rows},
};
use decodex_protocol::{
	AgentActionDto, AgentSnapshotDto, EntityId,
	work::{
		PlanChoice, PlanLabel, PlanProposal, PlanSummary, WorkCommand, WorkMap, WorkMapQuery,
		WorkScope,
	},
};
use nsh_core::prelude::{
	Element, FluentBuilder, FontWeight, IntoElement, ParentElement, Styled, View, batch, dynamic,
	global, px, resource, signal, use_context, view, when,
};

pub(crate) fn open(client: Client, id: Option<String>) {
	let scope = if id.is_some() { super::current_scope() } else { WorkScope::All };
	show(client, id, scope);
}

pub(crate) fn open_notification(client: Client, id: String) {
	show(client, Some(id), WorkScope::All);
}

fn show(client: Client, id: Option<String>, scope: WorkScope) {
	batch(|| {
		// Notifications can point outside the currently selected chat.
		project_filter().set(scope.project_id().map(str::to_owned));
		client.work_detail.set(None);
		global::<WorkView>().set(WorkView::Plans(id, scope));
		client.search.set(false);
		client.section.set(Section::Work);
		crate::workspace::reveal_work();
	});
}

pub(in crate::work) fn entry(client: Client) -> impl IntoElement {
	when(
		move || {
			client.snapshot.with(|s| {
				s.as_ref().is_some_and(|s| {
					s.work_status.first(decodex_protocol::work::WorkNoticeKind::Plan).is_some()
				})
			})
		},
		move || primary("Review plan", move || open(client, None)),
	)
	.otherwise(move || {
		action("Plan with Assistant…", move || client.plan_with_assistant())
			.disabled(move || client.busy.get())
	})
}

pub(in crate::work) fn panel(client: Client) -> View {
	let Some(context) = use_context::<Context>() else { return view() };
	view()
		.flex_1()
		.min_h_0()
		.gap(px(12.))
		.child(actions().child(action("Back to Work", move || crate::work::open_list(client))))
		.child(dynamic(move || {
			let selected = match global::<WorkView>().get() {
				WorkView::Plans(selected, _) => selected,
				WorkView::Plan(_) => return saved(client, context),
				_ => return view(),
			};
			let map = match context.page.get() {
				Page::Loading => return view().child(note("Loading the proposed plan…")),
				Page::Error(e) => return context.error(e),
				Page::Ready(map) => map,
			};
			let proposal = match &selected {
				Some(id) => map.proposals.iter().find(|p| p.id == *id),
				None => map.proposals.first(),
			};
			let Some(draft) = proposal else {
				return view()
					.gap(px(8.))
					.child(note("This plan is no longer waiting for review."))
					.when(!map.proposals.is_empty(), |v| {
						v.child(
							actions()
								.child(action("Review the next plan", move || open(client, None))),
						)
					});
			};
			let mut pane = view().flex_1().min_h_0().gap(px(10.));
			if map.proposals.len() > 1 {
				let caption = |p: &PlanSummary| {
					super::scoped_caption(client, p.project_id.as_deref(), &p.title)
				};
				let items = map
					.proposals
					.iter()
					.map(|p| {
						crate::work::MenuButtonItem::new(p.id.clone(), caption(p))
							.checked(p.id == draft.id)
					})
					.collect();
				pane = pane.child(actions().child(crate::work::filter_menu(
					"Proposed plan",
					&caption(draft),
					items,
					move |id| open(client, Some(id.to_owned())),
				)));
			}
			pane.child(selected_draft(client, context, draft.clone()))
		}))
}

// Only the review screen needs the instructions. Never turn a preview into
// an approval or show a draft from an earlier runtime under a new header.
fn selected_draft(client: Client, context: Context, header: PlanSummary) -> impl IntoElement {
	let session = super::source(client);
	let query = WorkMapQuery { scope: WorkScope::Plan(header.id.clone()), after: None };
	let selected = resource(
		move || session.get(),
		move |origin, _| {
			let query = query.clone();
			async move {
				let map = super::read_map(origin.0.clone(), query).await?;
				Ok::<_, &'static str>((origin, map.draft))
			}
		},
	);
	dynamic(move || {
		if let Some(error) = selected.error() {
			return context.error(error);
		}
		let current = session.get();
		selected.with(|value| {
			let Some((_, draft)) = value.filter(|(origin, _)| Some(origin) == current.as_ref())
			else {
				return view().child(note("Loading the proposed plan…"));
			};
			let Some(draft) = draft.as_deref().filter(|d| header.matches(d)) else {
				return context.error("This plan changed. Refresh to review it.");
			};
			review(client, draft)
		})
	})
}

fn scope_label(snapshot: &AgentSnapshotDto, owner: &str, project: Option<&str>) -> String {
	let name = owner_label(snapshot, owner);
	let project = project.map_or("No Project", |id| {
		snapshot.projects.iter().find(|p| p.id == id).map_or("Unavailable", |p| p.name.as_str())
	});
	format!("Project: {project}   Owner: {name}")
}

fn review(client: Client, draft: &PlanProposal) -> View {
	let Ok(owner) = EntityId::new(&draft.owner_agent_id) else {
		return view().child(note("The owner is no longer available."));
	};
	let plan = &draft.plan;
	let project = plan.project_id.clone();
	let s = client.snapshot.get();
	let Some(snapshot) = s.as_ref() else {
		return view().child(note("Connect to review this plan."));
	};
	let scope = scope_label(snapshot, &draft.owner_agent_id, project.as_deref());
	let ready = plan.steps.iter().filter(|s| s.depends_on.is_empty()).count();
	let mut details = view()
		.gap(px(10.))
		.child(
			heading(&plan.title)
				.text_size(px(16.))
				.font_weight(FontWeight::SEMIBOLD)
				.selectable(true),
		)
		.child(note(scope));
	for (index, step) in plan.steps.iter().enumerate() {
		let needs = step
			.depends_on
			.iter()
			.filter_map(|key| plan.steps.iter().find(|s| s.key == *key))
			.map(|s| s.title.as_str())
			.collect::<Vec<_>>();
		let title = format!("{}. {}", index + 1, step.title);
		let dependency = if needs.is_empty() {
			"Can start independently".into()
		} else {
			format!("Requires: {}", needs.join(", "))
		};
		details = details.child(
			group()
				.child(heading(title).text_size(px(13.5)).selectable(true))
				.child(note(dependency).selectable(true))
				.when(step.goal != step.title, |v| v.child(body(&step.goal).selectable(true)))
				.child(body(format!("Done when: {}", step.criteria)).selectable(true)),
		);
	}
	let resolve = |choice: PlanChoice| {
		let id = draft.id.clone();
		let owner = owner.clone();
		let project = project.clone();
		move || {
			if client.busy.get_untracked() {
				return;
			}
			let requested = global::<WorkView>().get_untracked();
			let project = project.clone();
			let plan_id = id.clone();
			client.track(
				AgentActionDto::ManageWork {
					agent_id: owner.clone(),
					command: WorkCommand::ResolvePlan {
						proposal_id: id.clone(),
						expected_project_id: project.clone(),
						choice,
					},
				},
				move |result| {
					if matches!(result, ActionResult::Accepted(_))
						&& client.section.get_untracked() == Section::Work
						&& global::<WorkView>().get_untracked() == requested
						&& client.work_detail.get_untracked().is_none()
					{
						if choice == PlanChoice::Dismiss {
							crate::work::open_list(client);
						} else {
							project_filter().set(project);
							global::<WorkView>().set(WorkView::Plan(plan_id));
						}
					}
				},
			);
		}
	};
	let discard = signal(false);
	let remove = resolve(PlanChoice::Dismiss);
	let busy = move || client.busy.get();
	let direct = if ready == 1 {
		"1 outcome can start now.".into()
	} else {
		format!("{ready} outcomes can start now.")
	};
	let consequence = if ready == plan.steps.len() {
		format!("{direct} Choose Save only to keep the plan without running it.")
	} else {
		format!(
			"{direct} The rest wait for input checks. Choose Save only to keep the plan without running it."
		)
	};
	view().flex_1().min_h_0().gap(px(10.)).child(rows(details)).child(
		group().flex_none().child(note(consequence)).child(
			when(discard, move || {
				let remove = remove.clone();
				actions()
					.child(note("Discard this draft?"))
					.child(action("Discard plan", remove).disabled(busy))
					.child(action("Cancel", move || discard.set(false)))
			})
			.otherwise({
				let start = resolve(PlanChoice::Start);
				let save = resolve(PlanChoice::Save);
				move || {
					actions()
						.child(primary("Start plan", start.clone()).disabled(busy))
						.child(action("Save only", save.clone()).disabled(busy))
						.child(action("Dismiss…", move || discard.set(true)).disabled(busy))
				}
			}),
		),
	)
}

pub(in crate::work) fn visit(client: Client, id: String) {
	batch(|| {
		client.work_detail.set(None);
		global::<WorkView>().set(WorkView::Plan(id));
		client.search.set(false);
		client.section.set(Section::Work);
		crate::workspace::reveal_work();
	});
}

pub(in crate::work) fn link(client: Client, plan: &PlanLabel) -> impl IntoElement {
	let id = plan.id.clone();
	let caption = if plan.started { "View plan" } else { "Saved plan" };
	control(format!("{caption}: {}", plan.title), move || visit(client, id.clone()))
		.flex_row()
		.items_center()
		.gap(px(5.))
		.child(crate::icon("graph", 15., crate::settings::muted))
		.child(
			body(&plan.title).font_weight(FontWeight::MEDIUM).number_of_lines(2).flex_1().min_w_0(),
		)
		.child(note(if plan.started { "View plan" } else { "Not started" }))
		.child(crate::icon("forward", 12., crate::settings::muted))
}

fn saved(client: Client, context: Context) -> View {
	let review = signal(None::<(i64, Option<String>)>);
	view().flex_1().min_h_0().child(dynamic(move || {
		let map = match context.page.get() {
			Page::Loading => return view().child(note("Reading plan…")),
			Page::Error(e) => return context.error(e),
			Page::Ready(map) => map,
		};
		let Some(first) = map.page.works.first() else {
			return view().child(note("This plan is no longer available."));
		};
		let Some(label) = &first.plan else { return view() };
		let plan_id = label.id.clone();
		let Ok(owner) = EntityId::new(&first.owner_agent_id) else {
			return view().child(note("The owner is no longer available."));
		};
		let project = first.project_id.clone();
		let scope = client.snapshot.with(|s| {
			s.as_ref().map_or_else(
				|| "Unavailable".into(),
				|s| scope_label(s, &first.owner_agent_id, project.as_deref()),
			)
		});
		let mut line = actions().child(
			view()
				.flex_1()
				.min_w_0()
				.gap(px(4.))
				.child(
					heading(&label.title)
						.text_size(px(16.))
						.font_weight(FontWeight::SEMIBOLD)
						.selectable(true),
				)
				.child(note(scope)),
		);
		let pane = view().flex_1().min_h_0().gap(px(10.));
		if let Some(start) = &map.start
			&& !start.assignments.is_empty()
		{
			let revision = start.revision;
			let version = (revision, project.clone());
			if review.with(|v| v.as_ref() == Some(&version)) {
				let busy = move || client.busy.get();
				let go = move || {
					if client.busy.get_untracked() {
						return;
					}
					client.action(AgentActionDto::ManageWork {
						agent_id: owner.clone(),
						command: WorkCommand::StartPlan {
							proposal_id: plan_id.clone(),
							expected_revision: revision,
							expected_project_id: project.clone(),
						},
					});
				};
				return pane.child(line).child(rows(instructions(&map))).child(
					group()
						.child(note(
							"Only unfinished outcomes will be assigned. Pauses and input checks still apply.",
						))
						.child(
							actions()
								.child(primary("Start plan", go).disabled(busy))
								.child(action("Cancel", move || review.set(None)).disabled(busy)),
						),
				);
			}
			let message = if review.get().is_some() {
				"Work changed. Review the current instructions before starting."
			} else {
				"Saved. No work has started."
			};
			line = line
				.child(note(message))
				.child(primary("Review and start…", move || review.set(Some(version.clone()))));
		} else {
			line = line.child(note(progress(&map)));
			if label.started {
				let owner = first.owner_agent_id.clone();
				line = line.child(action("Open owner chat", move || client.open(owner.clone())));
			}
		}
		pane.child(line).child(super::flow::panel(client, context))
	}))
}

pub(super) fn progress(map: &WorkMap) -> String {
	use decodex_protocol::work::WorkNext;
	let mut assigned = 0;
	let mut waiting = 0;
	let mut other = 0;
	for row in &map.page.works {
		match row.next {
			WorkNext::Assigned => assigned += 1,
			WorkNext::Waiting => waiting += 1,
			WorkNext::Finished => (),
			_ => other += 1,
		}
	}
	let mut labels = Vec::new();
	for (count, state) in [(assigned, "assigned"), (waiting, "waiting"), (other, "open")] {
		if count != 0 {
			labels.push(format!("{count} {state}"))
		}
	}
	if labels.is_empty() { "No unfinished outcomes".into() } else { labels.join(", ") }
}

fn instructions(map: &WorkMap) -> View {
	let mut details = view().gap(px(10.));
	let Some(start) = &map.start else { return details };
	for (index, assignment) in start.assignments.iter().enumerate() {
		let Some(row) = map.page.works.iter().find(|w| w.id == assignment.work_id) else {
			continue;
		};
		details = details.child(
			group()
				.child(
					heading(format!("{}. {}", index + 1, row.title))
						.text_size(px(13.5))
						.selectable(true),
				)
				.child(note(super::inspector::subtitle(row, map)).selectable(true))
				.when(row.title != assignment.goal, |v| {
					v.child(body(&assignment.goal).selectable(true))
				})
				.child(body(format!("Done when: {}", assignment.criteria)).selectable(true)),
		);
	}
	details
}
