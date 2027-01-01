//! Work and its inspector share a scoped selection. The Agent Dock is independent.
//! A view never changes the Assistant's grants or the active Codex conversation.
pub(crate) mod plans;

mod flow;
mod inspector;
mod tasks;

pub(crate) use inspector::pending_row;

pub(super) use self::{
	inspector::{overview, preview, selected},
	tasks::{active_chats, relationships},
};

use std::{
	collections::{HashMap, HashSet},
	rc::Rc,
};

use nsh_core::{
	element,
	prelude::{self, FluentBuilder, IntoElement, Memo, ParentElement, Signal, Styled, View},
};

use crate::{
	Section,
	attention::Prompt,
	settings,
	work::{self, Client, Inspection, drafts, list, relations},
	workspace,
};
use decodex_protocol::{
	AgentClient, AgentDeliveryKind, AgentSnapshotDto, ClientProfile,
	work::{WorkCard, WorkMap, WorkMapQuery, WorkNext, WorkScope, WorkState},
};

#[derive(Clone, PartialEq)]
enum Page {
	Loading,
	Error(&'static str),
	Ready(Rc<WorkMap>),
}

#[derive(Clone, Default, Eq, PartialEq)]
enum WorkView {
	#[default]
	List,
	Pending,
	Map,
	Plans(Option<String>, WorkScope),
	Plan(String),
}

#[derive(Clone, PartialEq)]
pub(crate) struct NoticeLabel {
	pub title: String,
	pub question: Option<String>,
}

#[derive(Clone, Copy)]
struct Context {
	visible: Memo<bool>,
	pending: Memo<tasks::Pending>,
	titles: Memo<HashMap<String, String>>,
	outcomes: Memo<HashMap<String, AgentDeliveryKind>>,
	project: Signal<Option<String>>,
	scope: Memo<WorkScope>,
	page: Memo<Page>,
	cursors: Signal<Vec<String>>,
	map_history: [Signal<bool>; 2],
	retry: Signal<u32>,
	blocked: Signal<bool>,
	waiting: Signal<bool>,
	ready: Signal<bool>,
	assigned: Signal<bool>,
	paused: Signal<bool>,
	assessment: Signal<bool>,
	show_all_results: Signal<bool>,
}
impl Context {
	fn title(self, client: Client) -> Option<String> {
		Some(match self.scope.get() {
			WorkScope::All => return None,
			WorkScope::Plan(_) => "This plan".into(),
			WorkScope::Project(id) => client.snapshot.with(|data| {
				data.as_ref()
					.and_then(|s| s.projects.iter().find(|p| p.id == id))
					.map_or_else(|| "Project".into(), |p| p.name.clone())
			}),
			WorkScope::Owner(id) => client.snapshot.with(|data| {
				data.as_ref()
					.filter(|s| s.agents.iter().any(|a| a.id == id))
					.map_or_else(|| "This chat".into(), |s| super::owner_label(s, &id))
			}),
		})
	}

	fn error(self, message: &'static str) -> View {
		prelude::view().gap(prelude::px(6.)).child(work::note(message)).child(
			work::actions().child(work::action("Refresh tasks", move || {
				prelude::batch(|| {
					self.cursors.set(Vec::new());

					self.retry.update(|n| *n = n.wrapping_add(1));
				});
			})),
		)
	}

	fn pagination(self) -> impl IntoElement {
		prelude::dynamic(move || {
			let Page::Ready(map) = self.page.get() else { return None };
			let index = self.cursors.with(Vec::len);
			let more = map.page.next_after.clone();

			if index == 0 && more.is_none() {
				return None;
			}

			Some(
				work::actions()
					.flex_none()
					.px(prelude::px(16.))
					.pb(prelude::px(4.))
					.child(work::note(format!("Page {}", index + 1)))
					.when(index > 0, |v| {
						v.child(work::action("Previous", move || {
							self.cursors.update(|c| {
								c.pop();
							})
						}))
					})
					.when_some(more, |v, next| {
						v.child(work::action("Next", move || {
							self.cursors.update(|c| c.push(next.clone()))
						}))
					}),
			)
		})
	}
}

pub(crate) fn scope(
	snapshot: &AgentSnapshotDto,
	selected: Option<&str>,
	project: Option<String>,
) -> WorkScope {
	if selected.is_some_and(|id| snapshot.assistant.is_conversation(id)) {
		return WorkScope::All;
	}

	let Some(selected) = selected else {
		return project.map_or(WorkScope::All, WorkScope::Project);
	};
	// A managed chat can have no parent. Tasks can have several levels of
	// parents. Stop at the nearest explicit project or persistent Agent.
	// Only a direct visit to the Assistant opens the global overview.
	let mut id = selected;
	let mut visited = HashSet::new();

	while visited.insert(id) {
		if let Some(project) = snapshot
			.projects
			.iter()
			.find(|p| p.agent_ids.iter().any(|a| a == id) || p.lead_agent_id.as_deref() == Some(id))
		{
			return WorkScope::Project(project.id.clone());
		}

		if snapshot.agents.iter().any(|a| a.id == id) {
			return WorkScope::Owner(id.into());
		}

		if let Some(owner) = snapshot
			.agents
			.iter()
			.find(|a| a.managed_conversation_ids.iter().any(|chat| chat == id))
		{
			id = &owner.id;

			continue;
		}

		let Some(parent) = snapshot
			.work_items
			.iter()
			.find(|w| w.id == id)
			.and_then(|w| w.parent_goal_id.as_deref())
		else {
			return WorkScope::Owner(id.into());
		};

		id = parent;
	}

	WorkScope::Owner(selected.into())
}

pub(crate) fn install(client: Client, visible: Memo<bool>) {
	drafts::install(client);

	let session = work::source(client);
	let project = prelude::signal(None::<String>);
	let in_work = prelude::computed(move || client.surface.get() == Section::Work);

	prelude::effect(move || {
		session.get();
		project.set(None);
	});

	let scope = observe_scope(client, in_work, project);
	let cursors = prelude::signal(Vec::<String>::new());
	// The map unmounts while a full task is open. Its history belongs to
	// the same scope and page as the inspector, not to the card grid.
	let map_history = [prelude::signal(false), prelude::signal(false)];
	let page_cursor = prelude::computed(move || cursors.with(|v| v.last().cloned()));

	prelude::effect(move || {
		session.get();
		scope.get();
		page_cursor.get();

		for open in map_history {
			open.set(false);
		}
	});

	let retry = prelude::signal(0_u32);
	let version = prelude::computed(move || work::version(client));
	let map_view = prelude::global::<WorkView>();

	prelude::effect(move || {
		session.get();
		map_view.set(WorkView::default());
	});
	prelude::effect(move || {
		scope.get();
		in_work.get();
		session.get();
		cursors.set(Vec::new());

		if matches!(prelude::global::<Inspection>().get_untracked(), Inspection::Outcome { .. }) {
			work::reset_inspector();
		}
	});
	prelude::effect(move || {
		version.get();
		cursors.set(Vec::new());
	});

	let key = prelude::computed(move || {
		if !(visible.get() || map_visible(client) || (in_work.get() && reviewing()))
			|| !client.visible.get()
			|| version.get()?.0 == 0
		{
			return None;
		}

		let query = WorkMapQuery { scope: scope.get(), after: page_cursor.get() };

		Some((session.get()?, query, version.get()?, retry.get()))
	});
	let map = prelude::resource(
		move || key.get(),
		|key, _| async move {
			let ((profile, _), query, ..) = key.clone();
			let value = read_map(profile, query).await?;

			Ok((key, Rc::new(value)))
		},
	);
	let page = prelude::computed(move || {
		if session.get().is_none() {
			return Page::Error("Connect to view tasks.");
		}
		if version.get().is_some_and(|(rev, _)| rev == 0) {
			return Page::Ready(Rc::default());
		}

		let Some(current) = key.get() else { return Page::Loading };

		if let Some(error) = map.error() {
			return Page::Error(error);
		}

		map.with(|result| {
			result
				.filter(|(origin, _)| origin == &current)
				.map_or(Page::Loading, |(_, data)| Page::Ready(data.clone()))
		})
	});
	let pending = observe_pending(client, visible, in_work, scope);
	let titles = tasks::question_titles(client, pending);

	prelude::provide_context(Context {
		pending,
		titles,
		outcomes: tasks::outcomes(client, visible, scope),
		visible,
		project,
		scope,
		page,
		cursors,
		map_history,
		retry,
		blocked: prelude::signal(true),
		waiting: prelude::signal(true),
		ready: prelude::signal(true),
		assigned: prelude::signal(true),
		paused: prelude::signal(false),
		assessment: prelude::signal(false),
		show_all_results: prelude::signal(false),
	});
}

// Titles and questions stay out of ordinary chat snapshots. Reuse an open overview or read
// the authorized first page when the bell or an outstanding task question is visible.
pub(crate) fn notification_labels(
	client: Client,
	visible: Memo<bool>,
) -> Memo<HashMap<(bool, String), NoticeLabel>> {
	let context = prelude::use_context::<Context>();
	let session = work::source(client);
	let existing = prelude::computed(move || {
		if !visible.get() {
			return None;
		}

		let c = context?;

		if c.scope.get() == WorkScope::All
			&& c.cursors.with(Vec::is_empty)
			&& let Page::Ready(map) = c.page.get()
		{
			return Some(map);
		}

		None
	});
	let key = prelude::computed(move || {
		if !visible.get() || existing.get().is_some() {
			return None;
		}

		Some((session.get()?, work::version(client)?))
	});
	let map = prelude::resource(
		move || key.get(),
		|key, _| async move {
			let ((profile, _), _) = key.clone();
			let data =
				read_map(profile, WorkMapQuery { scope: WorkScope::All, after: None }).await?;

			Ok::<_, &'static str>((key, Rc::new(data)))
		},
	);

	prelude::computed(move || {
		let data = existing.get().or_else(|| {
			let current = key.get()?;

			map.with(|result| {
				result.filter(|(origin, _)| origin == &current).map(|(_, data)| data.clone())
			})
		});
		let Some(data) = data else { return Default::default() };

		data.page
			.works
			.iter()
			.map(|w| {
				(
					(false, w.id.clone()),
					NoticeLabel {
						title: caption(client, w.project_id.as_deref(), &w.title),
						question: inspector::decision(w).map(str::to_owned),
					},
				)
			})
			.chain(data.proposals.iter().map(|p| {
				(
					(true, p.id.clone()),
					NoticeLabel {
						title: caption(client, p.project_id.as_deref(), &p.title),
						question: None,
					},
				)
			}))
			.collect()
	})
}

pub(crate) fn question(key: &str) -> Option<String> {
	prelude::use_context::<Context>()?.titles.with(|titles| titles.get(key).cloned())
}

// The same row always opens in the inspector. Only an explicit request for the
// full record changes the page under it.
pub(crate) fn inspect(client: Client, id: &str) {
	if !matches!(client.surface.get_untracked(), Section::Work | Section::Chat)
		|| client.browser.is_browsing() && client.surface.get_untracked() == Section::Chat
	{
		super::open_work(client, id.to_owned());

		return;
	}

	prelude::batch(|| {
		workspace::panel_surface(client);
		prelude::global::<Inspection>()
			.set(Inspection::Outcome { id: id.to_owned(), trail: Vec::new() });
		workspace::examine_graph();
	});
}

pub(crate) fn show_pending(client: Client) {
	// Stay in a global chat. Use the existing all-projects Work view when the
	// current conversation is scoped to one project or owner.
	let in_work = client.surface.get_untracked() != Section::Chat
		|| client.browser.is_browsing()
		|| current_scope() != WorkScope::All;

	prelude::batch(|| {
		if let Some(c) = prelude::use_context::<Context>() {
			c.cursors.set(Vec::new());
		}

		if in_work {
			super::open_all(client);
		} else {
			client.section.set(Section::Chat);
			client.search.set(false);
		}

		workspace::reveal_pending(in_work, element::window().width.0);
	});
}

pub(crate) fn show_map(client: Client) {
	show_map_in(client, prelude::use_context::<Context>());
}

pub(super) fn project_filter() -> Signal<Option<String>> {
	prelude::use_context::<Context>()
		.map_or_else(|| prelude::signal(None), |context| context.project)
}

pub(super) fn current_scope() -> WorkScope {
	prelude::use_context::<Context>().map_or(WorkScope::All, |c| c.scope.get())
}

pub(super) fn created(client: Client, id: String) {
	if client.surface.get_untracked() == Section::Chat && !client.browser.is_browsing() {
		inspect(client, &id);
	} else {
		super::open_work(client, id);
	}
}

pub(super) fn current_prompts() -> Vec<Prompt> {
	prelude::use_context::<Context>().map(|ctx| ctx.pending.get().prompts).unwrap_or_default()
}

pub(super) fn inspector_visible() -> bool {
	prelude::use_context::<Context>().is_some_and(|context| context.visible.get())
}

pub(super) fn mapping() -> bool {
	prelude::global::<WorkView>().get() == WorkView::Map
}

pub(super) fn reviewing() -> bool {
	matches!(prelude::global::<WorkView>().get(), WorkView::Plans(..) | WorkView::Plan(_))
}

pub(super) fn request_all() {
	prelude::global::<WorkView>().set(WorkView::Pending);
}

pub(super) fn pending_requested() -> bool {
	prelude::global::<WorkView>().get() == WorkView::Pending
}

pub(super) fn list_view() {
	prelude::global::<WorkView>().set(WorkView::List);
}

pub(super) fn map_view() {
	prelude::global::<WorkView>().set(WorkView::Map);
}

pub(super) fn map_panel(client: Client) -> View {
	let Some(context) = prelude::use_context::<Context>() else { return prelude::view() };

	flow::panel(client, context)
}

fn observe_scope(
	client: Client,
	in_work: Memo<bool>,
	project: Signal<Option<String>>,
) -> Memo<WorkScope> {
	prelude::computed(move || {
		if in_work.get() {
			match prelude::global::<WorkView>().get() {
				WorkView::Plans(_, scope) => return scope,
				WorkView::Plan(id) => return WorkScope::Plan(id),
				_ => (),
			}

			return project.get().map_or(WorkScope::All, WorkScope::Project);
		}

		client.snapshot.with(|data| {
			data.as_ref().map_or(WorkScope::All, |snapshot| {
				scope(snapshot, client.selected.get().as_deref(), client.project.get())
			})
		})
	})
}

fn observe_pending(
	client: Client,
	visible: Memo<bool>,
	in_work: Memo<bool>,
	scope: Memo<WorkScope>,
) -> Memo<tasks::Pending> {
	prelude::computed(move || {
		if client.visible.get()
			&& (visible.get()
				|| in_work.get() && client.work_detail.get().is_none() && !reviewing())
		{
			tasks::pending(client, &scope.get())
		} else {
			tasks::Pending::default()
		}
	})
}

fn caption(client: Client, project: Option<&str>, title: &str) -> String {
	client.snapshot.with(|s| {
		let project =
			s.as_ref().and_then(|s| s.projects.iter().find(|p| Some(p.id.as_str()) == project));

		project.map_or_else(|| title.to_owned(), |p| format!("{} / {title}", p.name))
	})
}

fn scoped_caption(client: Client, project: Option<&str>, title: &str) -> String {
	if current_scope().project_id().is_some() {
		return title.to_owned();
	}

	caption(client, project, title)
}

fn deeper(from: &Inspection, next: &str) -> Inspection {
	let mut path = Vec::new();

	if let Inspection::Outcome { id, trail } = from {
		if next == id {
			return from.clone();
		}

		path.clone_from(trail);

		if let Some(index) = path.iter().position(|x| x == next) {
			path.truncate(index);
		} else {
			path.push(id.clone());
		}
	}

	Inspection::Outcome { id: next.to_owned(), trail: path }
}

fn follow(next: &str) {
	prelude::global::<Inspection>().update(|current| *current = deeper(current, next));
}

fn previous(mut trail: Vec<String>) -> Inspection {
	match trail.pop() {
		Some(id) => Inspection::Outcome { id, trail },
		None => Inspection::Overview,
	}
}

fn map_visible(client: Client) -> bool {
	client.surface.get() == Section::Work && client.work_detail.get().is_none() && mapping()
}

fn show_map_in(client: Client, context: Option<Context>) {
	prelude::batch(|| {
		if let Some(context) = context {
			context.project.set(context.scope.get_untracked().project_id().map(str::to_owned));
		}

		client.work_detail.set(None);

		map_view();

		client.search.set(false);
		client.section.set(Section::Work);

		workspace::reveal_work();
	});
}

fn status(card: &WorkCard) -> &'static str {
	if card.review_due_on.is_some() && !matches!(card.next, WorkNext::Decision | WorkNext::Inputs) {
		"Review due"
	} else {
		list::status(card.next, card.state)
	}
}

fn color(card: &WorkCard) -> u32 {
	let p = settings::palette();

	match card.next {
		WorkNext::Decision | WorkNext::Inputs => p.amber,
		_ if card.review_due_on.is_some() => p.amber,
		WorkNext::Blocked => p.status_warning,
		WorkNext::Ready | WorkNext::Review | WorkNext::Assigned => p.blue,
		WorkNext::Finished if card.state == WorkState::Completed => p.status_success,
		_ => p.text_muted,
	}
}

async fn read_map(profile: ClientProfile, query: WorkMapQuery) -> Result<WorkMap, &'static str> {
	crate::background(async move { AgentClient::new(profile).work_map(query).await })
		.await
		.ok()
		.and_then(Result::ok)
		.flatten()
		.ok_or("Couldn’t load tasks. Refresh to try again.")
}

#[cfg(test)] mod tests;
