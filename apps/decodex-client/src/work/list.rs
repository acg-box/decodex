//! Work and the command palette use the same authorized, revision-bound list.
use decodex_protocol::{
	AgentClient, AgentSnapshotDto,
	work::{WorkCard, WorkFilter, WorkNext, WorkPage, WorkQuery, WorkState},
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
	let key = computed(move || Some((session.get()?, super::delivery_version(client)?, query()?)));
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
				.when(
					snapshot.assistant.context_pending
						|| !snapshot.assistant.teams.is_empty()
						|| snapshot.assistant.wakes.iter().any(|w| w.due_at_micros.is_some()),
					|v| v.child(assistant_summary(client, &snapshot)),
				)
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Group {
	Attention,
	Active,
	Saved,
	Done,
	Cancelled,
}

fn group(work: &WorkCard) -> Group {
	if work.review_due_on.is_some()
		|| matches!(work.next, WorkNext::Decision | WorkNext::Inputs | WorkNext::Review)
	{
		return Group::Attention;
	}
	match work.next {
		WorkNext::Finished if work.state == WorkState::Completed => Group::Done,
		WorkNext::Finished => Group::Cancelled,
		WorkNext::Ready | WorkNext::Saved => Group::Saved,
		_ if work.plan.as_ref().is_some_and(|p| !p.started) => Group::Saved,
		_ => Group::Active,
	}
}

fn work_list(
	client: Client,
	snapshot: &AgentSnapshotDto,
	page: &WorkPage,
	query: &WorkQuery,
	selected: Signal<Option<String>>,
) -> View {
	let mut list = view().gap(px(18.));
	if page.works.is_empty() {
		return if !query.search.is_empty() || query.filter != WorkFilter::All {
			list.child(note("No matching work."))
		} else if query.project_id.is_some() {
			list.child(note("No saved work in this project."))
		} else {
			list
		};
	}
	let unfiltered = query.search.is_empty() && query.filter == WorkFilter::All;
	for (kind, title) in [
		(Group::Attention, "Needs you"),
		(Group::Active, "In progress"),
		(Group::Saved, "Saved"),
		(Group::Done, "Completed"),
		(Group::Cancelled, "Cancelled"),
	] {
		let mut section = view().gap(px(3.)).child(heading(title).text_color(|| rgb(muted())));
		let mut plans = std::collections::HashSet::new();
		let mut any = false;
		for work in page.works.iter().filter(|w| group(w) == kind) {
			any = true;
			if let Some(plan) = &work.plan
				&& !plan.started
				&& unfiltered
			{
				if plans.insert(&plan.id) {
					section = section.child(super::overview::plans::link(client, plan));
				}
				continue;
			}
			section = section.child(row(snapshot, work, selected));
		}
		if any {
			list = list.child(section);
		}
	}
	list
}

fn row(
	snapshot: &AgentSnapshotDto,
	work: &WorkCard,
	selected: Signal<Option<String>>,
) -> impl IntoElement {
	let id = work.id.clone();
	let state = status(work.next, work.state);
	let next = match work.next {
		WorkNext::Decision => "Answer",
		WorkNext::Inputs => "Check input",
		_ if work.draft_preview.is_some() => "Review feedback",
		_ if work.review_due_on.is_some() => "Review due",
		WorkNext::Review => "Review result",
		WorkNext::Ready | WorkNext::Finished => "",
		_ => state,
	};
	let mut label = format!("{} ({state})", work.title);
	if !next.is_empty() && state != next {
		label.push_str(&format!(" {next}"));
	}
	let owner = owner_label(snapshot, &work.owner_agent_id);
	let context = work
		.plan
		.as_ref()
		.map(|p| p.title.as_str())
		.or_else(|| {
			work.project_id.as_deref().map(|id| {
				snapshot
					.projects
					.iter()
					.find(|p| p.id == id)
					.map_or("Unavailable project", |p| &p.name)
			})
		})
		.or_else(|| {
			(snapshot.assistant.agent_id.as_ref() != Some(&work.owner_agent_id))
				.then_some(owner.as_str())
		});
	let detail = work
		.search_excerpt
		.as_deref()
		.or(work.question.as_deref())
		.or(work.draft_preview.as_deref())
		.or(work.reason.as_deref())
		.or(work.delivery_preview.as_deref())
		.filter(|s| s.trim() != work.title);
	let mut content = view().flex_1().min_w_0().gap(px(2.));
	if let Some(context) = context {
		label.push_str(&format!(" ({context})"));
		content = content.child(note(context).number_of_lines(1));
	}
	let attention = group(work) == Group::Attention || work.draft_preview.is_some();
	control(label, move || selected.set(Some(id.clone()))).py(px(9.)).px(px(6.)).child(
		view()
			.flex_row()
			.items_center()
			.gap(px(10.))
			.child(
				content
					.child(
						body(&work.title)
							.text_size(px(13.5))
							.font_weight(FontWeight::MEDIUM)
							.number_of_lines(2),
					)
					.when_some(detail, |v, text| {
						v.child(
							note(text.replace(['\n', '\r'], " "))
								.text_size(px(12.5))
								.line_height(px(18.))
								.number_of_lines(1),
						)
					}),
			)
			.when(!next.is_empty(), |v| {
				v.child(note(next).when(attention, |t| t.text_color(|| rgb(accent()))))
			})
			.child(icon("chevron-right", 11., muted)),
	)
}
