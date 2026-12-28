//! Work and its inspector share a scoped selection. The Agent Dock is independent.
//! A view never changes the Assistant's grants or the active Codex conversation.
mod flow;
mod inspector;
pub(crate) mod plans;
mod tasks;
#[cfg(test)] mod tests;

use super::{
	Client, Inspection, action, actions, note, relations, reset_inspector, source, version,
};
use crate::{Section, settings};
use decodex_protocol::{
	AgentClient, AgentSnapshotDto,
	work::{WorkCard, WorkMap, WorkMapQuery, WorkNext, WorkScope},
};
use nsh_core::prelude::{
	FluentBuilder, IntoElement, Memo, ParentElement, Signal, Styled, View, batch, computed,
	dynamic, effect, global, provide_context, px, resource, signal, use_context, view,
};
use std::rc::Rc;

pub(crate) use inspector::pending_row;
pub(super) use inspector::{overview, preview, selected};
pub(super) use tasks::{active_chats, relationships};

#[derive(Clone, PartialEq)]
enum Page {
	Loading,
	Error(&'static str),
	Ready(Rc<WorkMap>),
}

#[derive(Clone, Copy)]
struct Context {
	visible: Memo<bool>,
	pending: Memo<tasks::Pending>,
	titles: Memo<std::collections::HashMap<String, String>>,
	outcomes: Memo<std::collections::HashMap<String, decodex_protocol::AgentDeliveryKind>>,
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

pub(crate) fn scope(
	snapshot: &AgentSnapshotDto,
	selected: Option<&str>,
	project: Option<String>,
) -> WorkScope {
	if selected.is_some() && snapshot.assistant.agent_id.as_deref() == selected {
		return WorkScope::All;
	}
	let Some(selected) = selected else {
		return project.map_or(WorkScope::All, WorkScope::Project);
	};
	// A managed chat can have no parent. Tasks can have several levels of
	// parents. Stop at the nearest explicit project or persistent Agent.
	// Only a direct visit to the Assistant opens the global overview.
	let mut id = selected;
	let mut visited = std::collections::HashSet::new();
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
	super::drafts::install(client);
	let session = source(client);
	let project = signal(None::<String>);
	let in_work = computed(move || client.surface.get() == Section::Work);
	effect(move || {
		session.get();
		project.set(None);
	});
	let scope = computed(move || {
		if in_work.get() {
			match global::<WorkView>().get() {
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
	});
	let cursors = signal(Vec::<String>::new());
	// The map unmounts while a full task is open. Its history belongs to
	// the same scope and page as the inspector, not to the card grid.
	let map_history = [signal(false), signal(false)];
	let page_cursor = computed(move || cursors.with(|v| v.last().cloned()));
	effect(move || {
		session.get();
		scope.get();
		page_cursor.get();
		for open in map_history {
			open.set(false);
		}
	});
	let retry = signal(0u32);
	let version = computed(move || version(client));
	let map_view = global::<WorkView>();
	effect(move || {
		session.get();
		map_view.set(WorkView::default());
	});
	effect(move || {
		scope.get();
		in_work.get();
		session.get();
		cursors.set(Vec::new());
		if matches!(global::<Inspection>().get_untracked(), Inspection::Outcome { .. }) {
			reset_inspector();
		}
	});
	effect(move || {
		version.get();
		cursors.set(Vec::new());
	});
	let key = computed(move || {
		if !(visible.get() || map_visible(client) || (in_work.get() && reviewing()))
			|| !client.visible.get()
			|| version.get()?.0 == 0
		{
			return None;
		}
		let query = WorkMapQuery { scope: scope.get(), after: page_cursor.get() };
		Some((session.get()?, query, version.get()?, retry.get()))
	});
	let map = resource(
		move || key.get(),
		|key, _| async move {
			let ((profile, _), query, ..) = key.clone();
			let value = read_map(profile, query).await?;
			Ok((key, Rc::new(value)))
		},
	);
	let page = computed(move || {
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
	let pending = computed(move || {
		if client.visible.get()
			&& (visible.get()
				|| in_work.get() && client.work_detail.get().is_none() && !reviewing())
		{
			tasks::pending(client, &scope.get())
		} else {
			tasks::Pending::default()
		}
	});
	let titles = tasks::question_titles(client, pending);
	provide_context(Context {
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
		blocked: signal(true),
		waiting: signal(true),
		ready: signal(true),
		assigned: signal(true),
		paused: signal(false),
		assessment: signal(false),
		show_all_results: signal(false),
	});
}

async fn read_map(
	profile: decodex_protocol::ClientProfile,
	query: WorkMapQuery,
) -> Result<WorkMap, &'static str> {
	crate::background(async move { AgentClient::new(profile).work_map(query).await })
		.await
		.ok()
		.and_then(Result::ok)
		.flatten()
		.ok_or("Couldn’t load tasks. Refresh to try again.")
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

#[derive(Clone, PartialEq)]
pub(crate) struct NoticeLabel {
	pub title: String,
	pub question: Option<String>,
}

// Titles and questions stay out of ordinary chat snapshots. Reuse an open overview or read
// the authorized first page when the bell or an outstanding task question is visible.
pub(crate) fn notification_labels(
	client: Client,
	visible: Memo<bool>,
) -> Memo<std::collections::HashMap<(bool, String), NoticeLabel>> {
	let context = use_context::<Context>();
	let session = source(client);
	let existing = computed(move || {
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
	let key = computed(move || {
		if !visible.get() || existing.get().is_some() {
			return None;
		}
		Some((session.get()?, version(client)?))
	});
	let map = resource(
		move || key.get(),
		|key, _| async move {
			let ((profile, _), _) = key.clone();
			let data =
				read_map(profile, WorkMapQuery { scope: WorkScope::All, after: None }).await?;
			Ok::<_, &'static str>((key, Rc::new(data)))
		},
	);
	computed(move || {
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
		view().gap(px(6.)).child(note(message)).child(actions().child(action(
			"Refresh tasks",
			move || {
				batch(|| {
					self.cursors.set(Vec::new());
					self.retry.update(|n| *n = n.wrapping_add(1));
				});
			},
		)))
	}

	fn pagination(self) -> impl IntoElement {
		dynamic(move || {
			let Page::Ready(map) = self.page.get() else { return None };
			let index = self.cursors.with(Vec::len);
			let more = map.page.next_after.clone();
			if index == 0 && more.is_none() {
				return None;
			}
			Some(
				actions()
					.flex_none()
					.px(px(16.))
					.pb(px(4.))
					.child(note(format!("Page {}", index + 1)))
					.when(index > 0, |v| {
						v.child(action("Previous", move || {
							self.cursors.update(|c| {
								c.pop();
							})
						}))
					})
					.when_some(more, |v, next| {
						v.child(action("Next", move || {
							self.cursors.update(|c| c.push(next.clone()))
						}))
					}),
			)
		})
	}
}

pub(super) fn project_filter() -> Signal<Option<String>> {
	use_context::<Context>().map_or_else(|| signal(None), |context| context.project)
}

pub(super) fn current_scope() -> WorkScope {
	use_context::<Context>().map_or(WorkScope::All, |c| c.scope.get())
}

pub(super) fn created(client: Client, id: String) {
	if client.surface.get_untracked() == Section::Chat && !client.browser.is_browsing() {
		inspect(client, &id);
	} else {
		super::open_work(client, id);
	}
}

pub(super) fn current_prompts() -> Vec<crate::attention::Prompt> {
	use_context::<Context>().map(|ctx| ctx.pending.get().prompts).unwrap_or_default()
}

pub(crate) fn question(key: &str) -> Option<String> {
	use_context::<Context>()?.titles.with(|titles| titles.get(key).cloned())
}

pub(super) fn inspector_visible() -> bool {
	use_context::<Context>().is_some_and(|context| context.visible.get())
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
	batch(|| {
		crate::workspace::panel_surface(client);
		global::<Inspection>().set(Inspection::Outcome { id: id.to_owned(), trail: Vec::new() });
		crate::workspace::examine_graph();
	});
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
	global::<Inspection>().update(|current| *current = deeper(current, next));
}

fn previous(mut trail: Vec<String>) -> Inspection {
	match trail.pop() {
		Some(id) => Inspection::Outcome { id, trail },
		None => Inspection::Overview,
	}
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

pub(super) fn mapping() -> bool {
	global::<WorkView>().get() == WorkView::Map
}

pub(super) fn reviewing() -> bool {
	matches!(global::<WorkView>().get(), WorkView::Plans(..) | WorkView::Plan(_))
}

fn map_visible(client: Client) -> bool {
	client.surface.get() == Section::Work && client.work_detail.get().is_none() && mapping()
}

pub(crate) fn show_pending(client: Client) {
	// Stay in a global chat. Use the existing all-projects Work view when the
	// current conversation is scoped to one project or owner.
	let in_work = client.surface.get_untracked() != Section::Chat
		|| client.browser.is_browsing()
		|| current_scope() != WorkScope::All;
	batch(|| {
		if let Some(c) = use_context::<Context>() {
			c.cursors.set(Vec::new());
		}
		if in_work {
			super::open_all(client);
		} else {
			client.section.set(Section::Chat);
			client.search.set(false);
		}
		crate::workspace::reveal_pending(in_work, nsh_core::element::window().width.0);
	});
}

pub(super) fn request_all() {
	global::<WorkView>().set(WorkView::Pending);
}

pub(super) fn pending_requested() -> bool {
	global::<WorkView>().get() == WorkView::Pending
}

pub(super) fn list_view() {
	global::<WorkView>().set(WorkView::List);
}

pub(super) fn map_view() {
	global::<WorkView>().set(WorkView::Map);
}

pub(crate) fn show_map(client: Client) {
	show_map_in(client, use_context::<Context>());
}

fn show_map_in(client: Client, context: Option<Context>) {
	batch(|| {
		if let Some(context) = context {
			context.project.set(context.scope.get_untracked().project_id().map(str::to_owned));
		}
		client.work_detail.set(None);
		map_view();
		client.search.set(false);
		client.section.set(Section::Work);
		crate::workspace::reveal_work();
	});
}

pub(super) fn map_panel(client: Client) -> View {
	let Some(context) = use_context::<Context>() else { return view() };
	flow::panel(client, context)
}

fn status(card: &WorkCard) -> &'static str {
	if card.review_due_on.is_some() && !matches!(card.next, WorkNext::Decision | WorkNext::Inputs) {
		"Review due"
	} else {
		super::list::status(card.next, card.state)
	}
}

fn color(card: &WorkCard) -> u32 {
	use WorkNext::*;
	let p = settings::palette();
	match card.next {
		Decision | Inputs => p.amber,
		_ if card.review_due_on.is_some() => p.amber,
		Blocked => p.status_warning,
		Ready | Review | Assigned => p.blue,
		Finished if card.state == decodex_protocol::work::WorkState::Completed => p.status_success,
		_ => p.text_muted,
	}
}
