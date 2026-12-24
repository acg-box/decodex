//! Direct business relationships. The native collaboration inspector is independent.
mod check;
mod picker;

use super::{accent, action, actions, body, control, group, heading, icon, muted, note, tint};
use crate::Client;
use decodex_protocol::{
	AgentActionDto, EntityId,
	work::{InputState, Work, WorkCommand, WorkLink, WorkPortfolio, WorkState},
};
use nsh_core::prelude::{
	Bounds, FluentBuilder, Interactive, ParentElement, Points, Signal, Styled, View, computed,
	dynamic, px, rgba, signal, view, when,
};

#[derive(Clone)]
struct Target {
	title: String,
	owner: EntityId,
	id: String,
	revision: String,
	editable: bool,
	checkable: bool,
}
impl Target {
	fn new(work: &Work) -> Option<Self> {
		Some(Self {
			title: work.title.clone(),
			owner: EntityId::new(&work.owner_agent_id).ok()?,
			id: work.id.clone(),
			revision: work.requirements.id.clone(),
			editable: !work.user_hold && matches!(work.state, WorkState::Open | WorkState::Blocked),
			checkable: !work.user_hold && work.state != WorkState::Cancelled,
		})
	}

	fn submit(&self, client: Client, command: WorkCommand) {
		client.action(AgentActionDto::ManageWork { agent_id: self.owner.clone(), command });
	}
}

pub(super) fn review(client: Client, work: &Work, link: &WorkLink) -> Option<View> {
	let target = Target::new(work)?;
	(!link.downstream && link.state == InputState::Review && target.checkable)
		.then(|| check::review(client, &target, link.clone(), None))
}

pub(super) fn status(link: &WorkLink) -> &'static str {
	match (link.downstream, link.state) {
		(_, InputState::Reference) => "Reference",
		(true, InputState::Checked) => "Using this input",
		(true, InputState::Waiting) => "Waiting for this input",
		(true, InputState::Review) if link.changed_feedback_id.is_some() =>
			"Needs to recheck this result",
		(true, InputState::Review) => "Needs to check this input",
		(false, InputState::Waiting) => "Waiting for an answer or an accepted result",
		(false, InputState::Review) if link.changed_feedback_id.is_some() => "Check new evidence",
		(false, InputState::Review) => "Check input",
		(false, InputState::Checked) => "Checked",
	}
}

#[derive(Clone, Copy)]
pub(super) struct Disclosure {
	expanded: Signal<Option<bool>>,
	active: Signal<Option<String>>,
}
impl Disclosure {
	pub(super) fn new(selection: impl Fn() + 'static) -> Self {
		let expanded = signal(None);
		let active = signal(None);
		nsh_core::prelude::effect(move || {
			selection();
			expanded.set(None);
			active.set(None);
		});
		Self { expanded, active }
	}

	fn selected(self, links: &[WorkLink]) -> nsh_core::prelude::Memo<Option<String>> {
		let pending = pending(links);
		computed(
			move || {
				if self.expanded.get().is_none() { pending.clone() } else { self.active.get() }
			},
		)
	}
}

pub(super) fn pending(links: &[WorkLink]) -> Option<String> {
	links.iter().find(|l| !l.downstream && l.state == InputState::Review).map(|l| l.id.clone())
}

fn picker(
	client: Client,
	target: Target,
	links: &[WorkLink],
	add: Signal<bool>,
) -> impl nsh_core::prelude::IntoElement {
	let used = links
		.iter()
		.filter(|l| !l.downstream)
		.map(|l| l.related_work_id.clone())
		.collect::<Vec<_>>();
	when(move || add.get(), move || picker::panel(client, target.clone(), used.clone(), add))
}

pub(super) fn add_input(client: Client, work: &Work, data: &WorkPortfolio) -> Option<View> {
	let target = Target::new(work)?;
	let add = signal(false);
	target.editable.then(|| {
		view()
			.gap(px(6.))
			.child(actions().child(action("Add dependency…", move || add.update(|v| *v = !*v))))
			.child(picker(client, target, &data.links, add))
	})
}

pub(super) fn panel(
	client: Client,
	work: &Work,
	p: &WorkPortfolio,
	disclosure: Disclosure,
) -> Option<View> {
	let target = Target::new(work)?;
	let links = p.links.clone();
	if !target.editable && links.is_empty() {
		return None;
	}
	let blocked = links
		.iter()
		.any(|l| !l.downstream && matches!(l.state, InputState::Waiting | InputState::Review));
	let expanded = computed(move || disclosure.expanded.get().unwrap_or(blocked));
	let add = signal(false);
	let active = disclosure.selected(&links);
	let mut row = actions();
	if !links.is_empty() {
		row = row.child(dynamic(move || {
			action(
				if expanded.get() { "Hide dependencies" } else { "Show dependencies" },
				move || disclosure.expanded.set(Some(!expanded.get_untracked())),
			)
		}));
	}
	if target.editable {
		row = row.child(action("Add dependency…", move || {
			disclosure.expanded.set(Some(true));
			add.update(|open| *open = !*open);
		}));
	}
	let mut panel = view().gap(px(6.)).child(row);
	if target.editable {
		panel = panel.child(picker(client, target.clone(), &links, add));
	}
	if !links.is_empty() {
		let title = work.title.clone();
		let checks = p.input_checks.clone();
		panel = panel.child(when(
			move || expanded.get(),
			move || {
				let related = links.clone();
				let target = target.clone();
				let checks = checks.clone();
				group().child(diagram(title.clone(), links.clone(), disclosure)).child(dynamic(
					move || {
						let id = active.get()?;
						let link = related.iter().find(|l| l.id == id)?.clone();
						Some(check::panel(client, &target, link, &checks, disclosure))
					},
				))
			},
		));
	}
	Some(panel)
}

fn diagram(title: String, links: Vec<WorkLink>, disclosure: Disclosure) -> View {
	let wide = signal(false);
	view()
		.on_layout(move |b: &Bounds<Points>| {
			let horizontal = b.size.width.0 >= 550.;
			if horizontal != wide.get_untracked() {
				wide.set(horizontal);
			}
		})
		.child(dynamic(move || {
			let horizontal = wide.get();
			let mut map =
				view().gap(px(8.)).min_w(px(0.)).when(horizontal, |v| v.flex_row().items_center());
			let arrow = || {
				view().items_center().child(icon(
					if horizontal { "chevron-right" } else { "chevron-down" },
					13.,
					muted,
				))
			};
			if links.iter().any(|l| !l.downstream) {
				map = map.child(column(&links, false, disclosure, horizontal)).child(arrow());
			}
			let center = view()
				.min_w(px(0.))
				.gap(px(3.))
				.p(px(10.))
				.rounded(px(9.))
				.bg(rgba(tint()))
				.when(horizontal, |v| v.flex_1())
				.child(note("Selected Work"))
				.child(heading(&title));
			map = map.child(center);
			if links.iter().any(|l| l.downstream) {
				map = map.child(arrow()).child(column(&links, true, disclosure, horizontal));
			}
			map
		}))
}

fn column(links: &[WorkLink], downstream: bool, disclosure: Disclosure, horizontal: bool) -> View {
	let mut column = view()
		.min_w(px(0.))
		.gap(px(5.))
		.when(horizontal, |v| v.flex_1())
		.child(heading(if downstream { "Used by" } else { "Inputs" }));
	let active = disclosure.selected(links);
	for link in links.iter().filter(|l| l.downstream == downstream) {
		let id = link.id.clone();
		let key = id.clone();
		let selected = computed(move || active.with(|s| s.as_ref() == Some(&key)));
		let label = status(link);
		let tile = control(format!("{} ({label})", link.related_title), move || {
			// A reader opened this link, even when an outstanding check opened
			// the diagram first. Keep the receipt visible after confirmation.
			let open = selected.get_untracked();
			disclosure.active.set(if open { None } else { Some(id.clone()) });
			disclosure.expanded.set(Some(true));
		})
		.min_w(px(0.))
		.gap(px(2.))
		.border_1()
		.border_color(
			move || if selected.get() { nsh_core::prelude::rgb(accent()) } else { rgba(tint()) },
		)
		.child(body(&link.related_title).number_of_lines(3))
		.child(note(label));
		column = column.child(tile);
	}
	column
}

#[cfg(test)]
mod tests {
	use super::{Disclosure, InputState, WorkLink, diagram};
	use nsh_core::{ApproxTextEngine, Core, MountItem, element::Root, prelude::*};

	#[test]
	fn inspecting_an_automatic_input_prompt_keeps_it_open_after_the_check() {
		struct Probe;
		impl Component for Probe {
			type Event = NoEvent;
			type Props = ();

			fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
				let disclosure = Disclosure::new(|| {});
				let link = WorkLink {
					work_id: "budget".into(),
					id: "link".into(),
					downstream: false,
					related_work_id: "survey".into(),
					related_title: "Survey".into(),
					related_requirements_id: "r1".into(),
					state: InputState::Review,
					changed_feedback_id: Some("f1".into()),
				};
				view().child(diagram("Budget".into(), vec![link], disclosure)).child(when(
					move || disclosure.expanded.get().unwrap_or(false),
					|| view().label("reader kept open"),
				))
			}
		}
		let mut core = Core::new(ApproxTextEngine, size(px(512.), px(510.)));
		core.mount_root(&Root::new::<Probe>(|| ()));
		let label = |batch: &nsh_core::MountBatch, name: &str| {
			batch.items.iter().find_map(|item| match item {
				MountItem::ViewProps { id, props }
					if props.accessibility.label.as_deref() == Some(name) =>
					Some(*id),
				_ => None,
			})
		};
		let initial = core.commit().unwrap();
		assert!(label(&initial, "reader kept open").is_none());
		let tile = label(&initial, "Survey (Check new evidence)").unwrap();
		assert!(core.component_event(tile, EventKind::Press, &EventPayload::None));
		assert!(label(&core.commit().unwrap(), "reader kept open").is_some());
	}
}
