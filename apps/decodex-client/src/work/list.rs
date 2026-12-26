//! Work and the command palette use the same authorized, revision-bound list.
use decodex_protocol::{
	AgentClient, AgentSnapshotDto,
	work::{WorkFilter, WorkNext, WorkPage, WorkQuery, WorkState},
};
use nsh_core::prelude::{
	FluentBuilder, FontWeight, IntoElement, Memo, ParentElement, Resource, Signal, Styled, View,
	computed, dynamic, effect, px, resource, rgb, signal, view,
};

use super::{
	accent, action, actions, assistant_summary, body, control, heading, icon, muted, note,
	owner_label, rows, source,
};
use crate::Client;

pub(crate) fn work_pages(
	client: Client,
	query: impl Fn() -> Option<WorkQuery> + 'static,
) -> Resource<WorkPage, &'static str> {
	let session = source(client);
	let key = computed(move || Some((session.get()?, super::version(client)?, query()?)));
	resource(
		move || key.get(),
		|((profile, _), _, query), _| async move {
			if !query.is_valid() {
				return Err("Shorten the search and try again.");
			}
			crate::background(async move { AgentClient::new(profile).work_page(query).await })
				.await
				.ok()
				.and_then(Result::ok)
				.flatten()
				.ok_or("Work changed or is unavailable. Refresh to try again.")
		},
	)
}

pub(super) fn panel(
	client: Client,
	filter: Memo<WorkQuery>,
	selected: Signal<Option<String>>,
) -> impl IntoElement {
	let cursors = signal(Vec::<String>::new());
	let session = source(client);
	let revision = computed(move || super::version(client));
	effect(move || {
		revision.get();
		filter.get();
		session.get();
		cursors.set(Vec::new());
	});
	let results = work_pages(client, move || {
		Some(WorkQuery { after: cursors.with(|stack| stack.last().cloned()), ..filter.get() })
	});
	rows(dynamic(move || {
		let Some(snapshot) = client.snapshot.get().filter(|_| session.get().is_some()) else {
			return view().child(note("Connect to read Work."));
		};
		if results.loading() {
			return view().child(note("Reading Work…"));
		}
		if let Some(error) = results.error() {
			return view().gap(px(8.)).child(note(error)).child(actions().child(action(
				"Refresh Work",
				move || {
					cursors.set(Vec::new());
					results.refetch();
				},
			)));
		}
		results.with(|page| {
			let Some(page) = page else { return view() };
			let more = page.next_after.clone();
			let back = cursors.with(|items| !items.is_empty());
			view()
				.gap(px(12.))
				.when(back || more.is_some(), |v| {
					v.child(
						actions()
							.when(back, |line| {
								line.child(action("Previous page", move || {
									cursors.update(|items| {
										items.pop();
									})
								}))
							})
							.when_some(more, |line, next| {
								line.child(action("Next page", move || {
									cursors.update(|items| items.push(next.clone()))
								}))
							}),
					)
				})
				.child(work_list(client, &snapshot, page, &filter.get(), selected))
				.when(snapshot.assistant.agent_id.is_some(), |v| {
					v.child(assistant_summary(client, &snapshot))
				})
		})
	}))
}

pub(super) fn status(next: WorkNext, state: WorkState) -> &'static str {
	match next {
		WorkNext::Decision => "Needs your decision",
		WorkNext::Inputs => "Check inputs",
		WorkNext::Paused => "On hold",
		WorkNext::Review => "Open (awaiting assessment)",
		WorkNext::Blocked => "Blocked",
		WorkNext::Waiting => "Waiting",
		WorkNext::Ready => "Ready",
		WorkNext::Assigned => "Assigned",
		WorkNext::Saved => "Not started",
		WorkNext::Finished if state == WorkState::Completed => "Completed",
		WorkNext::Finished => "Cancelled",
	}
}

fn work_list(
	client: Client,
	snapshot: &AgentSnapshotDto,
	page: &WorkPage,
	query: &WorkQuery,
	selected: Signal<Option<String>>,
) -> View {
	let mut list = view().gap(px(12.));
	if page.works.is_empty() {
		return list.child(note(if !query.search.is_empty() || query.filter != WorkFilter::All {
			"No matching work."
		} else if query.project_id.is_some() {
			"No saved work in this project."
		} else if snapshot.work_status.first(decodex_protocol::work::WorkNoticeKind::Plan).is_some()
		{
			"A plan is ready for review."
		} else {
			"Start with a goal and what you want delivered."
		}));
	}
	// Order project sections by their first result. A missing project name must not hide a Work.
	let mut seen = std::collections::HashSet::new();
	for first in &page.works {
		let project = first.project_id.as_deref();
		if !seen.insert(project) {
			continue;
		}
		let name = project.map_or("No Project", |id| {
			snapshot.projects.iter().find(|p| p.id == id).map_or("Unavailable project", |p| &p.name)
		});
		let mut section = view().gap(px(4.)).child(heading(name));
		let project_rows = || page.works.iter().filter(|w| w.project_id.as_deref() == project);
		let mut shown = std::collections::HashSet::new();
		for first in project_rows() {
			let key = first.plan.as_ref().map(|p| &p.id);
			if !shown.insert(key) {
				continue;
			}
			if let Some(plan) = first.plan.as_ref() {
				section = section.child(super::overview::plans::link(client, plan));
			}
			for work in project_rows().filter(|w| w.plan.as_ref().map(|p| &p.id) == key) {
				let id = work.id.clone();
				let owner = owner_label(snapshot, &work.owner_agent_id);
				let status = status(work.next, work.state);
				let label = match work.review_due_on.as_ref() {
					Some(date) => format!("{} ({status}) Review due {date}", work.title),
					None => format!("{} ({status})", work.title),
				};
				let attention = matches!(
					work.next,
					WorkNext::Decision
						| WorkNext::Inputs
						| WorkNext::Review
						| WorkNext::Blocked
						| WorkNext::Paused
				);
				section = section.child(
					control(label, move || selected.set(Some(id.clone())))
						.ml(px(if key.is_some() { 16. } else { 0. }))
						.child(
							view()
								.flex_row()
								.items_center()
								.gap(px(10.))
								.child(icon("activity-work", 15., muted))
								.child(
									view()
										.flex_1()
										.min_w(px(0.))
										.gap(px(2.))
										.child(
											body(work.title.clone())
												.font_weight(FontWeight::MEDIUM),
										)
										.child(note(format!("Owner: {owner}")))
										.when_some(work.search_excerpt.as_ref(), |v, hit| {
											v.child(note(hit).number_of_lines(2))
										})
										.when_some(work.review_due_on.as_ref(), |v, on| {
											v.child(
												note(format!("Review due {on}"))
													.text_color(|| rgb(accent())),
											)
										})
										.when_some(
											work.question.as_ref().or(work.reason.as_ref()),
											|v, reason| v.child(note(reason).number_of_lines(2)),
										),
								)
								.child(
									note(status)
										.when(attention, |t| t.text_color(|| rgb(accent()))),
								)
								.child(icon("forward", 12., muted)),
						),
				);
			}
		}
		list = list.child(section);
	}
	list
}
