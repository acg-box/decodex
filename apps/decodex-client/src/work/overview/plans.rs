//! Drafts use Work's scoped read and native Agent conversation. Opening a draft
//! does not create assignments. Only the receipt for this choice changes the page.
use nsh_core::prelude::{
	self, Element as _, FluentBuilder as _, FontWeight, IntoElement, ParentElement as _,
	Styled as _, View,
};

use crate::{
	Section,
	client::ActionResult,
	work::{
		self, MenuButtonItem, overview,
		overview::{Client, Context, Page, WorkView, flow, inspector},
	},
	workspace,
};
use decodex_protocol::{
	AgentActionDto, AgentSnapshotDto, EntityId,
	work::{
		PlanChoice, PlanLabel, PlanProposal, PlanSummary, WorkCommand, WorkMap, WorkMapQuery,
		WorkNext, WorkNoticeKind, WorkScope,
	},
};

pub(crate) fn open(client: Client, id: Option<String>) {
	let scope = if id.is_some() { super::current_scope() } else { WorkScope::All };

	show(client, id, scope);
}

pub(crate) fn open_notification(client: Client, id: String) {
	show(client, Some(id), WorkScope::All);
}

pub(in crate::work) fn entry(client: Client) -> impl IntoElement {
	prelude::when(
		move || {
			client.snapshot.with(|s| {
				s.as_ref().is_some_and(|s| s.work_status.first(WorkNoticeKind::Plan).is_some())
			})
		},
		move || work::primary("Review plan", move || open(client, None)),
	)
}

pub(in crate::work) fn panel(client: Client) -> View {
	let Some(context) = prelude::use_context::<Context>() else { return prelude::view() };

	prelude::view()
		.flex_1()
		.min_h_0()
		.gap(prelude::px(12.))
		.child(
			work::actions().child(work::action("Back to tasks", move || work::open_list(client))),
		)
		.child(prelude::dynamic(move || {
			let selected = match prelude::global::<WorkView>().get() {
				WorkView::Plans(selected, _) => selected,
				WorkView::Plan(_) => return saved(client, context),
				_ => return prelude::view(),
			};
			let map = match context.page.get() {
				Page::Loading =>
					return prelude::view().child(work::note("Loading the proposed plan…")),
				Page::Error(e) => return context.error(e),
				Page::Ready(map) => map,
			};
			let proposal = match &selected {
				Some(id) => map.proposals.iter().find(|p| p.id == *id),
				None => map.proposals.first(),
			};
			let Some(draft) = proposal else {
				return prelude::view()
					.gap(prelude::px(8.))
					.child(work::note("This plan is no longer waiting for review."))
					.when(!map.proposals.is_empty(), |v| {
						v.child(
							work::actions()
								.child(work::action("Review the next plan", move || {
									open(client, None)
								})),
						)
					});
			};
			let mut pane = prelude::view().flex_1().min_h_0().gap(prelude::px(10.));

			if map.proposals.len() > 1 {
				let caption = |p: &PlanSummary| {
					super::scoped_caption(client, p.project_id.as_deref(), &p.title)
				};
				let items = map
					.proposals
					.iter()
					.map(|p| {
						MenuButtonItem::new(p.id.clone(), caption(p)).checked(p.id == draft.id)
					})
					.collect();

				pane = pane.child(work::actions().child(work::filter_menu(
					"Proposed plan",
					&caption(draft),
					items,
					move |id| open(client, Some(id.to_owned())),
				)));
			}

			pane.child(selected_draft(client, context, draft.clone()))
		}))
}

pub(in crate::work) fn visit(client: Client, id: String) {
	prelude::batch(|| {
		client.work_detail.set(None);

		prelude::global::<WorkView>().set(WorkView::Plan(id));

		client.search.set(false);
		client.section.set(Section::Work);

		workspace::reveal_work();
	});
}

pub(in crate::work) fn link(client: Client, plan: &PlanLabel) -> impl IntoElement {
	let id = plan.id.clone();
	let caption = if plan.started { "View plan" } else { "Saved plan" };

	work::control(format!("{caption}: {}", plan.title), move || visit(client, id.clone()))
		.flex_row()
		.items_center()
		.gap(prelude::px(10.))
		.px(prelude::px(6.))
		.py(prelude::px(9.))
		.child(
			work::body(&plan.title)
				.text_size(prelude::px(13.5))
				.font_weight(FontWeight::MEDIUM)
				.number_of_lines(2)
				.flex_1()
				.min_w_0(),
		)
		.child(work::note(if plan.started { "View plan" } else { "Plan" }))
		.child(crate::icon("chevron-right", 11., crate::settings::muted))
}

pub(super) fn progress(map: &WorkMap) -> String {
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

fn show(client: Client, id: Option<String>, scope: WorkScope) {
	prelude::batch(|| {
		// Notifications can point outside the currently selected chat.
		overview::project_filter().set(scope.project_id().map(str::to_owned));

		client.work_detail.set(None);

		prelude::global::<WorkView>().set(WorkView::Plans(id, scope));

		client.search.set(false);
		client.section.set(Section::Work);

		workspace::reveal_work();
	});
}

// Only the review screen needs the instructions. Never turn a preview into
// an approval or show a draft from an earlier runtime under a new header.
fn selected_draft(client: Client, context: Context, header: PlanSummary) -> impl IntoElement {
	let session = work::source(client);
	let query = WorkMapQuery { scope: WorkScope::Plan(header.id.clone()), after: None };
	let selected = prelude::resource(
		move || session.get(),
		move |origin, _| {
			let query = query.clone();

			async move {
				let map = super::read_map(origin.0.clone(), query).await?;

				Ok::<_, &'static str>((origin, map.draft))
			}
		},
	);

	prelude::dynamic(move || {
		if let Some(error) = selected.error() {
			return context.error(error);
		}

		let current = session.get();

		selected.with(|value| {
			let Some((_, draft)) = value.filter(|(origin, _)| Some(origin) == current.as_ref())
			else {
				return prelude::view().child(work::note("Loading the proposed plan…"));
			};
			let Some(draft) = draft.as_deref().filter(|d| header.matches(d)) else {
				return context.error("This plan changed. Refresh to review it.");
			};

			review(client, draft)
		})
	})
}

fn scope_label(snapshot: &AgentSnapshotDto, owner: &str, project: Option<&str>) -> String {
	let name = work::owner_label(snapshot, owner);
	let project = project.map_or("No Project", |id| {
		snapshot.projects.iter().find(|p| p.id == id).map_or("Unavailable", |p| p.name.as_str())
	});

	format!("Project: {project}   Owner: {name}")
}

fn review(client: Client, draft: &PlanProposal) -> View {
	let Ok(owner) = EntityId::new(&draft.owner_agent_id) else {
		return prelude::view().child(work::note("The owner is no longer available."));
	};
	let plan = &draft.plan;
	let project = plan.project_id.clone();
	let s = client.snapshot.get();
	let Some(snapshot) = s.as_ref() else {
		return prelude::view().child(work::note("Connect to review this plan."));
	};
	let scope = scope_label(snapshot, &draft.owner_agent_id, project.as_deref());
	let ready = plan.steps.iter().filter(|s| s.depends_on.is_empty()).count();
	let details = plan_details(draft, scope);
	let resolve = |choice: PlanChoice| {
		let id = draft.id.clone();
		let owner = owner.clone();
		let project = project.clone();

		move || {
			if client.busy.get_untracked() {
				return;
			}

			let requested = prelude::global::<WorkView>().get_untracked();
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
						&& prelude::global::<WorkView>().get_untracked() == requested
						&& client.work_detail.get_untracked().is_none()
					{
						if choice == PlanChoice::Dismiss {
							work::open_list(client);
						} else {
							overview::project_filter().set(project);
							prelude::global::<WorkView>().set(WorkView::Plan(plan_id));
						}
					}
				},
			);
		}
	};
	let discard = prelude::signal(false);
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

	prelude::view().flex_1().min_h_0().gap(prelude::px(10.)).child(work::rows(details)).child(
		work::group().flex_none().child(work::note(consequence)).child(
			prelude::when(discard, move || {
				let remove = remove.clone();

				work::actions()
					.child(work::note("Discard this draft?"))
					.child(work::action("Discard plan", remove).disabled(busy))
					.child(work::action("Cancel", move || discard.set(false)))
			})
			.otherwise({
				let start = resolve(PlanChoice::Start);
				let save = resolve(PlanChoice::Save);

				move || {
					work::actions()
						.child(work::primary("Start plan", start.clone()).disabled(busy))
						.child(work::action("Save only", save.clone()).disabled(busy))
						.child(work::action("Dismiss…", move || discard.set(true)).disabled(busy))
				}
			}),
		),
	)
}

fn plan_details(draft: &PlanProposal, scope: String) -> View {
	let plan = &draft.plan;
	let mut details = prelude::view()
		.gap(prelude::px(10.))
		.child(
			work::heading(&plan.title)
				.text_size(prelude::px(16.))
				.font_weight(FontWeight::SEMIBOLD)
				.selectable(true),
		)
		.child(work::note(scope));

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
			work::group()
				.child(work::heading(title).text_size(prelude::px(13.5)).selectable(true))
				.child(work::note(dependency).selectable(true))
				.when(step.goal != step.title, |v| v.child(work::body(&step.goal).selectable(true)))
				.child(work::body(format!("Done when: {}", step.criteria)).selectable(true)),
		);
	}

	details
}

fn saved(client: Client, context: Context) -> View {
	let review = prelude::signal(None::<(i64, Option<String>)>);

	prelude::view().flex_1().min_h_0().child(prelude::dynamic(move || {
		let map = match context.page.get() {
			Page::Loading => return prelude::view().child(work::note("Reading plan…")),
			Page::Error(e) => return context.error(e),
			Page::Ready(map) => map,
		};
		let Some(first) = map.page.works.first() else {
			return prelude::view().child(work::note("This plan is no longer available."));
		};
		let Some(label) = &first.plan else { return prelude::view() };
		let plan_id = label.id.clone();
		let Ok(owner) = EntityId::new(&first.owner_agent_id) else {
			return prelude::view().child(work::note("The owner is no longer available."));
		};
		let project = first.project_id.clone();
		let scope = client.snapshot.with(|s| {
			s.as_ref().map_or_else(
				|| "Unavailable".into(),
				|s| scope_label(s, &first.owner_agent_id, project.as_deref()),
			)
		});
		let mut line = work::actions().child(
			prelude::view()
				.flex_1()
				.min_w_0()
				.gap(prelude::px(4.))
				.child(
					work::heading(&label.title)
						.text_size(prelude::px(16.))
						.font_weight(FontWeight::SEMIBOLD)
						.selectable(true),
				)
				.child(work::note(scope)),
		);
		let pane = prelude::view().flex_1().min_h_0().gap(prelude::px(10.));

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

				return pane.child(line).child(work::rows(instructions(&map))).child(
					work::group()
						.child(work::note(
							"Only unfinished outcomes will be assigned. Pauses and input checks still apply.",
						))
						.child(
							work::actions()
								.child(work::primary("Start plan", go).disabled(busy))
								.child(
									work::action("Cancel", move || review.set(None)).disabled(busy),
								),
						),
				);
			}

			let message = if review.get().is_some() {
				"The plan changed. Review the current instructions before starting."
			} else {
				"Saved. No tasks have started."
			};

			line = line
				.child(work::note(message))
				.child(work::primary("Review and start…", move || {
					review.set(Some(version.clone()))
				}));
		} else {
			line = line.child(work::note(progress(&map)));

			if label.started {
				let owner = first.owner_agent_id.clone();

				line = line.child(work::owner_action(client, owner, None));
			}
		}

		pane.child(line).child(flow::panel(client, context))
	}))
}

fn instructions(map: &WorkMap) -> View {
	let mut details = prelude::view().gap(prelude::px(10.));
	let Some(start) = &map.start else { return details };

	for (index, assignment) in start.assignments.iter().enumerate() {
		let Some(row) = map.page.works.iter().find(|w| w.id == assignment.work_id) else {
			continue;
		};

		details = details.child(
			work::group()
				.child(
					work::heading(format!("{}. {}", index + 1, row.title))
						.text_size(prelude::px(13.5))
						.selectable(true),
				)
				.child(work::note(inspector::subtitle(row, map)).selectable(true))
				.when(row.title != assignment.goal, |v| {
					v.child(work::body(&assignment.goal).selectable(true))
				})
				.child(work::body(format!("Done when: {}", assignment.criteria)).selectable(true)),
		);
	}

	details
}
