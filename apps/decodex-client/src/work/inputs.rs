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
	owner: EntityId,
	id: String,
	revision: String,
	editable: bool,
	checkable: bool,
}
impl Target {
	fn submit(&self, client: Client, command: WorkCommand) {
		client.action(AgentActionDto::ManageWork { agent_id: self.owner.clone(), command });
	}
}

fn status(link: &WorkLink) -> &'static str {
	match (link.downstream, link.state) {
		(_, InputState::Reference) => "Reference",
		(true, InputState::Checked) => "Using this input",
		(true, InputState::Waiting) => "Waiting for this input",
		(true, InputState::Review) => "Needs to check this input",
		(false, InputState::Waiting) => "Waiting for an answer or a result",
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
}
pub(super) fn panel(
	client: Client,
	work: &Work,
	p: &WorkPortfolio,
	disclosure: Disclosure,
) -> Option<View> {
	let target = Target {
		owner: EntityId::new(&work.owner_agent_id).ok()?,
		id: work.id.clone(),
		revision: work.requirements.id.clone(),
		editable: !work.user_hold && matches!(work.state, WorkState::Open | WorkState::Blocked),
		checkable: !work.user_hold && work.state != WorkState::Cancelled,
	};
	let links = p.links.clone();
	if !target.editable && links.is_empty() {
		return None;
	}
	let blocked = links
		.iter()
		.any(|l| !l.downstream && matches!(l.state, InputState::Waiting | InputState::Review));
	let expanded = computed(move || disclosure.expanded.get().unwrap_or(blocked));
	let add = signal(false);
	let active = disclosure.active;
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
		row = row.child(action("Link Work…", move || {
			disclosure.expanded.set(Some(true));
			add.update(|open| *open = !*open);
		}));
	}
	let mut panel = view().gap(px(6.)).child(row);
	if target.editable {
		let t = target.clone();
		let used = links
			.iter()
			.filter(|l| !l.downstream)
			.map(|l| l.related_work_id.clone())
			.collect::<Vec<_>>();
		panel = panel.child(when(
			move || add.get(),
			move || picker::panel(client, t.clone(), used.clone(), add),
		));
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
				group().child(diagram(title.clone(), links.clone(), active)).child(dynamic(
					move || {
						let id = active.get()?;
						let link = related.iter().find(|l| l.id == id)?.clone();
						Some(check::panel(client, &target, link, &checks))
					},
				))
			},
		));
	}
	Some(panel)
}

fn diagram(title: String, links: Vec<WorkLink>, selection: Signal<Option<String>>) -> View {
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
				map = map.child(column(&links, false, selection, horizontal)).child(arrow());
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
				map = map.child(arrow()).child(column(&links, true, selection, horizontal));
			}
			map
		}))
}

fn column(
	links: &[WorkLink],
	downstream: bool,
	selection: Signal<Option<String>>,
	horizontal: bool,
) -> View {
	let mut column = view()
		.min_w(px(0.))
		.gap(px(5.))
		.when(horizontal, |v| v.flex_1())
		.child(heading(if downstream { "Used by" } else { "Inputs" }));
	for link in links.iter().filter(|l| l.downstream == downstream) {
		let id = link.id.clone();
		let key = id.clone();
		let selected = computed(move || selection.with(|s| s.as_ref() == Some(&key)));
		let label = status(link);
		let tile = control(format!("{} ({label})", link.related_title), move || {
			selection.set(if selected.get_untracked() { None } else { Some(id.clone()) });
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
