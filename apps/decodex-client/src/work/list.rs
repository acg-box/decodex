//! Work and the command palette use the same authorized, revision-bound list.
use std::{
	collections::{BTreeMap, HashSet},
	rc::Rc,
};

use nsh_core::prelude::{
	self, ComponentBuilder as _, FluentBuilder as _, FontWeight, IntoElement, Memo,
	ParentElement as _, Points, Resource, Signal, Stored, Styled as _, View,
};

#[cfg(test)] use crate::client::tests;
use crate::{
	Client, catalog, motion, settings,
	work::{self, Inspection, heading, overview, overview::plans},
	workspace,
};
use decodex_protocol::{
	AgentClient, AgentSnapshotDto,
	work::{WorkCard, WorkFilter, WorkNext, WorkPage, WorkQuery, WorkScope, WorkState},
};

/// Keep navigation state with the portfolio. Opening a detail, the map or a
/// search must not collapse the sections the reader just opened.
#[derive(Clone, Copy)]
pub(super) struct Location {
	cursors: Signal<Vec<String>>,
	history: [Signal<bool>; 2],
	offset: Signal<Points>,
	before_search: Stored<Option<(Vec<String>, Points)>>,
}
impl Location {
	pub(super) fn new(client: Client, filter: Memo<WorkQuery>) -> Self {
		let location = Self {
			cursors: prelude::signal(Vec::new()),
			history: [prelude::signal(false), prelude::signal(false)],
			offset: prelude::signal(prelude::px(0.)),
			before_search: prelude::stored(None),
		};
		let session = work::source(client);
		let project = prelude::computed(move || filter.with(|f| f.project_id.clone()));
		let status = prelude::computed(move || filter.with(|f| f.filter));
		let search = prelude::computed(move || filter.with(|f| f.search.clone()));
		let revision = prelude::computed(move || super::version(client));

		prelude::effect(move || {
			session.get();
			project.get();

			for open in location.history {
				open.set(false);
			}
		});
		prelude::effect(move || {
			session.get();
			project.get();
			status.get();
			location.first();
		});

		prelude::effect(move || {
			if search.get().is_empty() {
				if let Some((cursors, offset)) = location.before_search.replace(None) {
					location.cursors.set(cursors);
					location.offset.set(offset);
				}
			} else {
				location.before_search.with(|saved| {
					saved.get_or_insert_with(|| {
						(location.cursors.get_untracked(), location.offset.get_untracked())
					});
				});
				location.cursors.set(Vec::new());
				location.offset.set(prelude::px(0.));
			}
		});

		prelude::effect(move || {
			revision.get();
			location.before_search.replace(None);

			if location.cursors.with_untracked(|v| !v.is_empty()) {
				location.first();
			}
		});

		location
	}

	pub(super) fn first(self) {
		self.before_search.replace(None);
		self.cursors.set(Vec::new());
		self.offset.set(prelude::px(0.));
	}
}

/// Display priority for the list, sidebar, and unlinked items in the map.
/// An assignment does not establish that an Agent is currently running.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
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

pub(crate) fn work_pages(
	client: Client,
	query: impl Fn() -> Option<WorkQuery> + 'static,
) -> Resource<WorkPage, &'static str> {
	let session = work::source(client);
	let key = prelude::computed(move || {
		Some((session.get()?, super::delivery_version(client)?, query()?))
	});

	prelude::resource(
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
				.ok_or("The task list changed or is unavailable. Refresh to try again.")
		},
	)
}

pub(super) fn panel(
	client: Client,
	filter: Memo<WorkQuery>,
	selected: Signal<Option<String>>,
	location: Location,
) -> impl IntoElement {
	let Location { cursors, offset, .. } = location;
	let session = work::source(client);
	let revision = prelude::computed(move || super::version(client));
	// NSH retains the last page while reply previews refresh. Remount the reader
	// whenever its authority, date, or query (including the cursor) changes.
	let origin = prelude::computed(move || {
		let query =
			WorkQuery { after: cursors.with(|stack| stack.last().cloned()), ..filter.get() };

		Some((session.get()?, revision.get()?, query))
	});

	prelude::dynamic(move || {
		let Some((_, _, query)) = origin.get() else {
			return prelude::view().child(work::note("Connect to view tasks."));
		};
		let request = query.clone();
		let results = work_pages(client, move || Some(request.clone()));
		// Restore the scroll offset only once the content can accommodate it.
		let ready = prelude::computed(move || {
			results.with(|page| page.is_some()) || results.error().is_some()
		});

		prelude::view().flex_1().min_h_0().child(prelude::dynamic(move || {
			if !ready.get() {
				return prelude::view().child(work::note("Loading tasks…"));
			}

			prelude::view().flex_1().min_h_0().child(
				motion::reading_scroll(offset).flex_1().min_h_0().child(
					prelude::view().pb(prelude::px(16.)).child(prelude::dynamic({
						let query = query.clone();

						move || page_content(client, &query, selected, location, results)
					})),
				),
			)
		}))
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

pub(super) fn group(work: &WorkCard) -> Group {
	if work.review_due_on.is_some() {
		return Group::Attention;
	}
	if work.next == WorkNext::Waiting && work.plan.as_ref().is_some_and(|plan| !plan.started) {
		return Group::Saved;
	}

	status_group(work.next, work.state)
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

		if snapshot.assistant.is_conversation(id)
			|| (!snapshot.agents.iter().any(|a| &a.id == id)
				&& !snapshot.work_items.iter().any(|w| &w.id == id))
		{
			return None;
		}

		work::owner_label(snapshot, id)
	};

	(!context.trim().is_empty() && context != work.title).then_some(context)
}

#[test]
fn reading_a_task_or_searching_keeps_history_open_for_the_same_project() {
	tests::run(|client| {
		let query = prelude::signal(WorkQuery::default());
		let place = Location::new(client, prelude::computed(move || query.get()));

		place.history[0].set(true);
		place.offset.set(prelude::px(312.));
		place.cursors.set(vec!["page two".to_owned()]);
		client.work_detail.set(Some("venue".into()));
		client.work_detail.set(None);

		assert!(place.history[0].get());
		assert_eq!(place.offset.get(), prelude::px(312.));
		assert_eq!(place.cursors.with(Vec::len), 1);

		query.update(|q| q.search = "venue".to_owned());

		assert!(place.history[0].get());
		assert!(place.cursors.with(Vec::is_empty));
		assert_eq!(place.offset.get(), prelude::px(0.));

		query.update(|q| q.search.push_str(" capacity"));
		query.update(|q| q.search.clear());

		assert!(place.history[0].get());
		assert_eq!(place.offset.get(), prelude::px(312.));
		assert_eq!(place.cursors.with(Vec::len), 1);

		query.update(|q| q.search.push_str("venue"));

		query.update(|q| q.project_id = Some("another project".into()));

		query.update(|q| q.search.clear());

		assert!(place.cursors.with(Vec::is_empty));
		assert_eq!(place.offset.get(), prelude::px(0.));
		assert!(!place.history[0].get());
	});
}

fn page_content(
	client: Client,
	query: &WorkQuery,
	selected: Signal<Option<String>>,
	location: Location,
	results: Resource<WorkPage, &'static str>,
) -> View {
	let Location { cursors, history, .. } = location;
	let Some(snapshot) = client.snapshot.get() else {
		return prelude::view().child(work::note("Connect to view tasks."));
	};

	if let Some(error) = results.error() {
		let refresh = work::action("Refresh tasks", move || {
			if cursors.with_untracked(Vec::is_empty) {
				results.refetch();
			} else {
				location.first();
			}
		})
		.disabled(move || results.loading());

		return prelude::view()
			.gap(prelude::px(8.))
			.child(work::note(error))
			.child(work::actions().child(refresh));
	}

	results.with(|page| {
		let Some(page) = page else { return prelude::view().child(work::note("Loading tasks…")) };
		let more = page.next_after.clone();
		let back = cursors.with(|items| !items.is_empty());

		prelude::view()
			.gap(prelude::px(12.))
			.when(back || more.is_some(), |v| {
				v.child(
					work::actions()
						.when(back, |line| {
							line.child(work::action("Previous page", move || {
								location.offset.set(prelude::px(0.));

								cursors.update(|items| {
									items.pop();
								})
							}))
						})
						.when_some(more, |line, next| {
							line.child(work::action("Next page", move || {
								location.offset.set(prelude::px(0.));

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
				|v| v.child(work::assistant_summary(client, &snapshot)),
			)
	})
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
	prelude::view()
		.gap(prelude::px(3.))
		.child(heading(label).pl(prelude::px(6.)).text_color(|| prelude::rgb(work::muted())))
}

fn chat_row(
	title: String,
	detail: Option<String>,
	action: &'static str,
	open: impl Fn() + 'static,
) -> impl IntoElement {
	work::control(format!("{title} ({action})"), open)
		.when_some(detail.clone(), |row, text| row.accessibility_description(text))
		.flex_row()
		.items_center()
		.gap(prelude::px(10.))
		.px(prelude::px(6.))
		.py(prelude::px(8.))
		.child(
			prelude::view()
				.flex_1()
				.min_w_0()
				.gap(prelude::px(2.))
				.child(work::body(title).font_weight(FontWeight::MEDIUM).number_of_lines(2))
				.when_some(detail, |v, text| {
					v.child(
						work::note(text)
							.text_size(prelude::px(12.5))
							.line_height(prelude::px(18.))
							.number_of_lines(2),
					)
				}),
		)
		.child(work::note(action).text_color(|| prelude::rgb(work::accent())))
		.child(crate::icon("chevron-right", 11., crate::work::muted))
}

fn work_list(
	client: Client,
	snapshot: &Rc<AgentSnapshotDto>,
	page: &WorkPage,
	query: &WorkQuery,
	selected: Signal<Option<String>>,
	history: [Signal<bool>; 2],
) -> View {
	let mut list = prelude::view().gap(prelude::px(18.));
	let unfiltered = query.search.is_empty() && query.filter == WorkFilter::All;
	let mut groups = BTreeMap::<Group, Vec<_>>::new();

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
				workspace::reveal_request(client, chat.id.clone());
			})
		})));
	}
	if page.works.is_empty() {
		return if !unfiltered {
			list.child(work::note("No matching tasks."))
		} else if query.project_id.is_some() {
			list.child(work::note("No saved tasks in this project."))
		} else {
			list.child(work::note("No saved tasks yet."))
		};
	}

	let mut plans = HashSet::new();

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
				prelude::view()
					.gap(prelude::px(3.))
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
					section = section.child(plans::link(client, plan));
				}

				continue;
			}

			section = section.child(row(client, snapshot, work, selected));
		}

		list = list.child(section);
	}

	list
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
	let date = work.accepted_at_micros.and_then(|at| catalog::reply_end(at, false));

	if let Some(at) = work.accepted_at_micros {
		label.push_str(&format!(" (Accepted {})", catalog::timestamp(at)));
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
	let mut content = prelude::view()
		.flex_1()
		.min_w_0()
		.gap(prelude::px(2.))
		.child(
			work::body(&work.title)
				.text_size(prelude::px(13.5))
				.font_weight(FontWeight::MEDIUM)
				.number_of_lines(2),
		)
		.when_some(detail, |v, text| {
			v.child(
				work::note(text.replace(['\n', '\r'], " "))
					.text_size(prelude::px(12.5))
					.line_height(prelude::px(18.))
					.number_of_lines(if work.next == WorkNext::Blocked { 2 } else { 1 }),
			)
		});

	if let Some(context) = context.filter(|name| Some(name.as_str()) != detail) {
		label.push_str(&format!(" ({context})"));

		content = content.child(work::note(context).number_of_lines(1));
	}

	let sidebar = overview::inspector_visible();
	let key = id.clone();
	let inspected = prelude::computed(move || {
		sidebar
			&& prelude::global::<Inspection>()
				.with(|p| matches!(p, Inspection::Outcome{ id, .. } if id == &key))
	});

	work::control(label, move || {
		if sidebar {
			overview::inspect(client, &id);
		} else {
			selected.set(Some(id.clone()));
		}
	})
	.bg(move || prelude::rgba(if inspected.get() { settings::accent_fill(0x20) } else { 0 }))
	.when_some(detail, |item, excerpt| item.accessibility_description(excerpt.to_owned()))
	.py(prelude::px(9.))
	.px(prelude::px(6.))
	.child(
		prelude::view()
			.flex_row()
			.items_center()
			.gap(prelude::px(10.))
			.child(content)
			.when(!next.is_empty(), |v| {
				v.child(work::note(next).text_color(|| prelude::rgb(work::accent())))
			})
			.when_some(date.filter(|_| next.is_empty()), |v, date| {
				v.child(work::note(date).number_of_lines(1))
			})
			.child(crate::icon("chevron-right", 11., crate::work::muted)),
	)
}
