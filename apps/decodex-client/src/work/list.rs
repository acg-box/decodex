//! Work and the command palette use the same authorized, revision-bound list.
use decodex_protocol::{
	AgentClient, AgentSnapshotDto,
	work::{WorkCard, WorkFilter, WorkNext, WorkPage, WorkQuery, WorkScope, WorkState},
};
use nsh_core::prelude::{
	ComponentBuilder, FluentBuilder, FontWeight, IntoElement, Memo, ParentElement, Resource,
	Signal, Styled, View, computed, dynamic, effect, global, px, resource, rgb, rgba, signal, view,
};

use super::{
	accent, action, actions, assistant_summary, body, control, heading, icon, muted, note,
	overview, owner_label, rows, source,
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
	let history = [signal(false), signal(false)];
	let session = source(client);
	let revision = computed(move || super::version(client));
	effect(move || {
		revision.get();
		filter.get();
		session.get();
		cursors.set(Vec::new());
	});
	// NSH retains the last page while reply previews refresh. Remount the reader
	// whenever its authority, date, or query (including the cursor) changes.
	let origin = computed(move || {
		let query =
			WorkQuery { after: cursors.with(|stack| stack.last().cloned()), ..filter.get() };
		Some((session.get()?, revision.get()?, query))
	});
	rows(dynamic(move || {
		let Some((_, _, query)) = origin.get() else {
			return view().child(note("Connect to read Work."));
		};
		let request = query.clone();
		let results = work_pages(client, move || Some(request.clone()));
		view().child(dynamic(move || {
			page_content(client, &query, selected, cursors, results, history)
		}))
	}))
}

fn page_content(
	client: Client,
	query: &WorkQuery,
	selected: Signal<Option<String>>,
	cursors: Signal<Vec<String>>,
	results: Resource<WorkPage, &'static str>,
	history: [Signal<bool>; 2],
) -> View {
	let Some(snapshot) = client.snapshot.get() else {
		return view().child(note("Connect to read Work."));
	};
	if let Some(error) = results.error() {
		let refresh = action("Refresh Work", move || {
			if cursors.with_untracked(Vec::is_empty) {
				results.refetch();
			} else {
				cursors.set(Vec::new());
			}
		})
		.disabled(move || results.loading());
		return view().gap(px(8.)).child(note(error)).child(actions().child(refresh));
	}
	results.with(|page| {
		let Some(page) = page else { return view().child(note("Reading Work…")) };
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
			.child(work_list(client, &snapshot, page, query, selected, history))
			.when(
				snapshot.assistant.context_pending
					|| !snapshot.assistant.teams.is_empty()
					|| snapshot.assistant.wakes.iter().any(|w| w.due_at_micros.is_some()),
				|v| v.child(assistant_summary(client, &snapshot)),
			)
	})
}

pub(super) fn status(next: WorkNext, state: WorkState) -> &'static str {
	match next {
		WorkNext::Decision => "Needs your decision",
		WorkNext::Inputs => "Check inputs",
		WorkNext::Saved => "Not started",
		_ => status_group(next, state).heading(),
	}
}

/// Display priority for the list, sidebar, and unlinked items in the map.
/// An assignment does not establish that an Agent is currently running.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Group {
	Attention,
	Blocked,
	Waiting,
	Assessment,
	Assigned,
	Ready,
	Paused,
	Saved,
	Done,
	Cancelled,
}

impl Group {
	pub(super) fn heading(self) -> &'static str {
		match self {
			Self::Attention => "Needs you",
			Self::Blocked => "Blocked",
			Self::Waiting => "Waiting",
			Self::Assessment => "Awaiting assessment",
			Self::Assigned => "Assigned",
			Self::Ready => "Ready",
			Self::Paused => "On hold",
			Self::Saved => "Saved plans",
			Self::Done => "Completed",
			Self::Cancelled => "Cancelled",
		}
	}
}

pub(super) fn group(work: &WorkCard) -> Group {
	if work.review_due_on.is_some() {
		return Group::Attention;
	}
	if work.next == WorkNext::Waiting && work.plan.as_ref().is_some_and(|plan| !plan.started) {
		return Group::Saved;
	}
	status_group(work.next, work.state)
}

fn status_group(next: WorkNext, state: WorkState) -> Group {
	match next {
		WorkNext::Decision | WorkNext::Inputs => Group::Attention,
		WorkNext::Saved => Group::Saved,
		WorkNext::Waiting => Group::Waiting,
		WorkNext::Paused => Group::Paused,
		WorkNext::Blocked => Group::Blocked,
		WorkNext::Review => Group::Assessment,
		WorkNext::Assigned => Group::Assigned,
		WorkNext::Ready => Group::Ready,
		WorkNext::Finished if state == WorkState::Completed => Group::Done,
		WorkNext::Finished => Group::Cancelled,
	}
}

fn section(label: &str) -> View {
	view().gap(px(3.)).child(heading(label).pl(px(6.)).text_color(|| rgb(muted())))
}

fn chat_row(
	title: String,
	detail: Option<String>,
	action: &'static str,
	open: impl Fn() + 'static,
) -> impl IntoElement {
	control(format!("{title} ({action})"), open)
		.when_some(detail.clone(), |row, text| row.accessibility_description(text))
		.flex_row()
		.items_center()
		.gap(px(10.))
		.px(px(6.))
		.py(px(8.))
		.child(
			view()
				.flex_1()
				.min_w_0()
				.gap(px(2.))
				.child(body(title).font_weight(FontWeight::MEDIUM).number_of_lines(2))
				.when_some(detail, |v, text| {
					v.child(note(text).text_size(px(12.5)).line_height(px(18.)).number_of_lines(2))
				}),
		)
		.child(note(action).text_color(|| rgb(accent())))
		.child(icon("chevron-right", 11., muted))
}

fn work_list(
	client: Client,
	snapshot: &std::rc::Rc<AgentSnapshotDto>,
	page: &WorkPage,
	query: &WorkQuery,
	selected: Signal<Option<String>>,
	history: [Signal<bool>; 2],
) -> View {
	let mut list = view().gap(px(18.));
	let unfiltered = query.search.is_empty() && query.filter == WorkFilter::All;
	let mut groups = std::collections::BTreeMap::<Group, Vec<_>>::new();
	for work in &page.works {
		groups.entry(group(work)).or_default().push(work);
	}
	let mut prompts = Vec::new();
	let mut chats = Vec::new();
	if unfiltered && query.after.is_none() && client.connected.get() {
		let scope = query.project_id.clone().map_or(WorkScope::All, WorkScope::Project);
		prompts = overview::current_prompts();
		chats = overview::active_chats(snapshot, &scope, &prompts);
	}
	let decisions = groups.remove(&Group::Attention).unwrap_or_default();
	let fold_past = unfiltered
		&& query.after.is_none()
		&& (!prompts.is_empty()
			|| !chats.is_empty()
			|| !decisions.is_empty()
			|| groups.keys().any(|k| !matches!(k, Group::Done | Group::Cancelled)));
	if !prompts.is_empty() || !decisions.is_empty() {
		let global = query.project_id.is_none();
		list = list.child(
			section(Group::Attention.heading())
				.children(prompts.into_iter().map(|p| {
					let question = overview::question(&p.key);
					let action = if question.is_some() { "Answer" } else { p.kind.verb() };
					chat_row(p.caption(global), question, action, move || p.open(client))
				}))
				.children(decisions.into_iter().map(|w| row(client, snapshot, w, selected))),
		);
	}
	if !chats.is_empty() {
		list = list.child(section("Active chats").children(chats.into_iter().map(|chat| {
			chat_row(chat.title, None, chat.status, move || {
				crate::workspace::reveal_request(client, chat.id.clone());
			})
		})));
	}
	if page.works.is_empty() {
		return if !unfiltered {
			list.child(note("No matching work."))
		} else if query.project_id.is_some() {
			list.child(note("No saved work in this project."))
		} else {
			list.child(note("No saved work yet."))
		};
	}
	let mut plans = std::collections::HashSet::new();
	for (kind, mut works) in groups {
		if fold_past
			&& matches!(kind, Group::Done | Group::Cancelled)
			&& works.iter().all(|w| w.draft_preview.is_none())
		{
			let label = format!("{} ({})", kind.heading(), works.len());
			let expanded = history[usize::from(kind == Group::Cancelled)];
			let snapshot = snapshot.clone();
			let items: Vec<_> = works.into_iter().cloned().collect();
			list = list.child(super::disclosure_with(label, expanded, move || {
				view()
					.gap(px(3.))
					.children(items.iter().map(|work| row(client, &snapshot, work, selected)))
			}));
			continue;
		}
		if kind == Group::Done {
			// A suggested note is optional. Keep it visible without inventing a request.
			works.sort_by_key(|w| w.draft_preview.is_none());
		}
		let mut section = if kind == Group::Saved {
			section(kind.heading())
		} else {
			section(&format!("{} ({})", kind.heading(), works.len()))
		};
		for work in works {
			if kind == Group::Saved
				&& unfiltered
				&& let Some(plan) = &work.plan
			{
				if plans.insert(&plan.id) {
					section = section.child(overview::plans::link(client, plan));
				}
				continue;
			}
			section = section.child(row(client, snapshot, work, selected));
		}
		list = list.child(section);
	}
	list
}

// Preserve the exact identity in details. A raw owner key gives no context
// when the agent and conversation have both disappeared from this snapshot.
pub(super) fn context(snapshot: &AgentSnapshotDto, work: &WorkCard) -> Option<String> {
	let context = if let Some(plan) = &work.plan {
		plan.title.clone()
	} else if let Some(id) = &work.project_id {
		snapshot
			.projects
			.iter()
			.find(|p| &p.id == id)
			.map_or_else(|| "Unavailable project".into(), |p| p.name.clone())
	} else {
		let id = &work.owner_agent_id;
		if snapshot.assistant.agent_id.as_ref() == Some(id)
			|| (!snapshot.agents.iter().any(|a| &a.id == id)
				&& !snapshot.work_items.iter().any(|w| &w.id == id))
		{
			return None;
		}
		owner_label(snapshot, id)
	};
	(!context.trim().is_empty() && context != work.title).then_some(context)
}

fn row(
	client: Client,
	snapshot: &AgentSnapshotDto,
	work: &WorkCard,
	selected: Signal<Option<String>>,
) -> impl IntoElement {
	let id = work.id.clone();
	let state = status(work.next, work.state);
	let next = match work.next {
		WorkNext::Decision => "Answer",
		WorkNext::Inputs => "Check inputs",
		_ if work.review_due_on.is_some() => "Review due",
		_ if work.draft_preview.is_some() => "Review feedback",
		_ => "",
	};
	let mut label = format!("{} ({state})", work.title);
	let date = work.accepted_at_micros.and_then(|at| crate::catalog::reply_end(at, false));
	if let Some(at) = work.accepted_at_micros {
		label.push_str(&format!(" (Accepted {})", crate::catalog::timestamp(at)));
	}
	if !next.is_empty() && state != next {
		label.push_str(&format!(" {next}"));
	}
	let context = context(snapshot, work);
	let detail = [
		work.search_excerpt.as_deref(),
		work.question.as_deref(),
		work.draft_preview.as_deref(),
		work.resume_condition.as_deref(),
		work.delivery_preview.as_deref(),
		work.reason.as_deref(),
	]
	.into_iter()
	.flatten()
	.find(|s| !s.trim().is_empty() && s.trim() != work.title && s.trim() != state);
	let mut content = view()
		.flex_1()
		.min_w_0()
		.gap(px(2.))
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
					.number_of_lines(if work.next == WorkNext::Blocked { 2 } else { 1 }),
			)
		});
	if let Some(context) = context.filter(|name| Some(name.as_str()) != detail) {
		label.push_str(&format!(" ({context})"));
		content = content.child(note(context).number_of_lines(1));
	}
	let sidebar = overview::inspector_visible();
	let key = id.clone();
	let inspected = computed(move || {
		sidebar
			&& global::<super::Inspection>()
				.with(|p| matches!(p, super::Inspection::Outcome { id, .. } if id == &key))
	});
	control(label, move || {
		if sidebar {
			overview::inspect(client, &id);
		} else {
			selected.set(Some(id.clone()));
		}
	})
	.bg(move || rgba(if inspected.get() { crate::settings::accent_fill(0x20) } else { 0 }))
	.when_some(detail, |item, excerpt| item.accessibility_description(excerpt.to_owned()))
	.py(px(9.))
	.px(px(6.))
	.child(
		view()
			.flex_row()
			.items_center()
			.gap(px(10.))
			.child(content)
			.when(!next.is_empty(), |v| v.child(note(next).text_color(|| rgb(accent()))))
			.when_some(date.filter(|_| next.is_empty()), |v, date| {
				v.child(note(date).number_of_lines(1))
			})
			.child(icon("chevron-right", 11., muted)),
	)
}
