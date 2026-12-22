//! The right sidebar and Dock share one local, read-only Work selection.
//! A view never changes the Assistant's grants or the active Codex conversation.
mod flow;
mod inspector;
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

pub(super) use inspector::{overview, preview, selected};
pub(super) use tasks::relationships;

#[derive(Clone, Copy, Default, Eq, PartialEq)]
enum Dock {
	#[default]
	Automatic,
	Work,
	Agents,
}

#[derive(Clone, PartialEq)]
enum Page {
	Loading,
	Error(&'static str),
	Ready(Rc<WorkMap>),
}

#[derive(Clone, Copy)]
struct Context {
	project: Signal<Option<String>>,
	scope: Memo<WorkScope>,
	page: Memo<Page>,
	cursors: Signal<Vec<String>>,
	retry: Signal<u32>,
}

fn scope(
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
			return project.get().map_or(WorkScope::All, WorkScope::Project);
		}
		client.snapshot.with(|data| {
			data.as_ref().map_or(WorkScope::All, |snapshot| {
				scope(snapshot, client.selected.get().as_deref(), client.project.get())
			})
		})
	});
	let cursors = signal(Vec::<String>::new());
	let retry = signal(0u32);
	let version = computed(move || version(client));
	let dock = global::<Dock>();
	effect(move || {
		scope.get();
		in_work.get();
		session.get();
		cursors.set(Vec::new());
		dock.set(Dock::Automatic);
		if matches!(global::<Inspection>().get_untracked(), Inspection::Outcome(_)) {
			reset_inspector();
		}
	});
	effect(move || {
		version.get();
		cursors.set(Vec::new());
	});
	let key = computed(move || {
		if !visible.get() || !client.visible.get() || version.get()?.0 == 0 {
			return None;
		}
		let query = WorkMapQuery { scope: scope.get(), after: cursors.with(|v| v.last().cloned()) };
		Some((session.get()?, query, version.get()?, retry.get()))
	});
	let map = resource(
		move || key.get(),
		|key, _| async move {
			let ((profile, _), query, ..) = key.clone();
			let value =
				crate::background(async move { AgentClient::new(profile).work_map(query).await })
					.await
					.ok()
					.and_then(Result::ok)
					.flatten()
					.ok_or("Couldn’t read Work. Refresh to try again.")?;
			Ok((key, Rc::new(value)))
		},
	);
	let page = computed(move || {
		if session.get().is_none() {
			return Page::Error("Connect to read Work.");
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
	provide_context(Context { project, scope, page, cursors, retry });
}

impl Context {
	fn title(self, client: Client) -> String {
		match self.scope.get() {
			WorkScope::All => "All work".into(),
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
		}
	}

	fn error(self, message: &'static str) -> View {
		view().gap(px(6.)).child(note(message)).child(actions().child(action(
			"Refresh Work",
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

fn add(client: Client) -> View {
	relations::dock_button("New Work…", move || super::keep::create(client)).child(crate::icon(
		"plus",
		14.,
		super::muted,
	))
}

pub(super) fn project_filter() -> Signal<Option<String>> {
	use_context::<Context>().map_or_else(|| signal(None), |context| context.project)
}

pub(super) fn current_scope() -> WorkScope {
	use_context::<Context>().map_or(WorkScope::All, |c| c.scope.get_untracked())
}

pub(super) fn created(client: Client, id: String) {
	if client.surface.get_untracked() == Section::Chat && !client.browser.is_browsing() {
		switch(Dock::Work);
		inspect(client, &id);
	} else {
		super::open_work(client, id);
	}
}

fn inspect(client: Client, id: &str) {
	if client.surface.get_untracked() == Section::Work {
		super::open_work(client, id.to_owned());
		return;
	}
	batch(|| {
		global::<Inspection>().set(Inspection::Outcome(id.to_owned()));
		crate::workspace::examine_graph();
	})
}

pub(crate) fn agents() {
	global::<Dock>().set(Dock::Agents);
}

fn switch(target: Dock) {
	batch(|| {
		if !matches!(global::<Inspection>().get_untracked(), Inspection::Overview) {
			reset_inspector();
		}
		global::<Dock>().set(target);
	});
}

pub(in crate::work) fn tabs(agents: bool) -> impl IntoElement {
	settings::segmented(
		"Dock view",
		&[(Dock::Work, "Work"), (Dock::Agents, "Agents")],
		if agents { Dock::Agents } else { Dock::Work },
		Some(54.),
		move |mode, _| switch(mode),
	)
}

pub(in crate::work) fn compact_switch() -> View {
	super::relations::dock_button("Show Work map", || switch(Dock::Work)).child(crate::icon(
		"activity-work",
		14.,
		super::ink,
	))
}

pub(super) fn dock(client: Client) -> View {
	let Some(context) = use_context::<Context>() else { return relations::panel(client) };
	let mode = computed(move || match global::<Dock>().get() {
		Dock::Automatic => match context.page.get() {
			Page::Ready(data)
				if !data.page.works.is_empty() || client.surface.get() == Section::Work =>
				Dock::Work,
			Page::Loading => Dock::Automatic,
			_ => Dock::Agents,
		},
		mode => mode,
	});
	view().flex_1().min_h_0().min_w_0().child(dynamic(move || match mode.get() {
		Dock::Automatic => view().p(px(16.)).child(note("Reading Work…")),
		Dock::Agents => relations::panel(client),
		Dock::Work => flow::panel(client, context),
	}))
}

fn status(card: &WorkCard) -> &'static str {
	match card.next {
		WorkNext::Review => "Awaiting assessment",
		WorkNext::Decision => "Needs your decision",
		_ if card.review_due_on.is_some() => "Review due",
		_ => super::list::status(card.next, card.state),
	}
}

fn color(card: &WorkCard) -> u32 {
	use WorkNext::*;
	let p = settings::palette();
	match card.next {
		Decision | Inputs => p.amber,
		_ if card.review_due_on.is_some() => p.amber,
		Blocked => p.status_warning,
		Ready | Review => p.blue,
		Finished if card.state == decodex_protocol::work::WorkState::Completed => p.status_success,
		_ => p.text_muted,
	}
}
