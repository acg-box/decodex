//! Direct business relationships. The native collaboration inspector is independent.
mod check;
mod picker;

use nsh_core::prelude::{
	self, Bounds, FluentBuilder, Interactive, Memo, ParentElement, Points, Signal, Styled, View,
	view,
};

use crate::{
	Client,
	work::{self, muted},
};
use decodex_protocol::{
	AgentActionDto, EntityId,
	work::{InputState, Work, WorkCommand, WorkLink, WorkPortfolio, WorkState},
};

#[derive(Clone, Copy)]
pub(super) struct Disclosure {
	expanded: Signal<Option<bool>>,
	active: Signal<Option<String>>,
}
impl Disclosure {
	pub(super) fn new(selection: impl Fn() + 'static) -> Self {
		let expanded = prelude::signal(None);
		let active = prelude::signal(None);

		prelude::effect(move || {
			selection();

			expanded.set(None);
			active.set(None);
		});

		Self { expanded, active }
	}

	fn selected(self, links: &[WorkLink]) -> Memo<Option<String>> {
		let pending = pending(links);

		prelude::computed(move || {
			if self.expanded.get().is_none() { pending.clone() } else { self.active.get() }
		})
	}
}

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

pub(super) fn pending(links: &[WorkLink]) -> Option<String> {
	links.iter().find(|l| !l.downstream && l.state == InputState::Review).map(|l| l.id.clone())
}

pub(super) fn add_input(
	client: Client,
	work: &Work,
	data: &WorkPortfolio,
	close: impl Fn() + 'static,
) -> Option<View> {
	let target = Target::new(work)?;

	if !target.editable {
		return None;
	}

	let used =
		data.links.iter().filter(|l| !l.downstream).map(|l| l.related_work_id.clone()).collect();

	Some(picker::panel(client, target, used, close))
}

pub(super) fn panel(
	client: Client,
	work: &Work,
	p: &WorkPortfolio,
	disclosure: Disclosure,
) -> Option<View> {
	let target = Target::new(work)?;
	let links = p.links.clone();

	if links.is_empty() {
		return None;
	}

	let blocked = links
		.iter()
		.any(|l| !l.downstream && matches!(l.state, InputState::Waiting | InputState::Review));
	let expanded = prelude::computed(move || disclosure.expanded.get().unwrap_or(blocked));
	let active = disclosure.selected(&links);
	let title = work.title.clone();
	let checks = p.input_checks.clone();
	let row = work::actions().child(prelude::dynamic(move || {
		work::action(
			if expanded.get() { "Hide dependencies" } else { "Show dependencies" },
			move || disclosure.expanded.set(Some(!expanded.get_untracked())),
		)
	}));

	Some(view().gap(prelude::px(6.)).child(row).child(prelude::when(
		move || expanded.get(),
		move || {
			let related = links.clone();
			let target = target.clone();
			let checks = checks.clone();

			work::group().child(diagram(title.clone(), links.clone(), disclosure)).child(
				prelude::dynamic(move || {
					let id = active.get()?;
					let link = related.iter().find(|l| l.id == id)?.clone();

					Some(check::panel(client, &target, link, &checks, disclosure))
				}),
			)
		},
	)))
}

fn diagram(title: String, links: Vec<WorkLink>, disclosure: Disclosure) -> View {
	let wide = prelude::signal(false);

	view()
		.on_layout(move |b: &Bounds<Points>| {
			let horizontal = b.size.width.0 >= 550.;

			if horizontal != wide.get_untracked() {
				wide.set(horizontal);
			}
		})
		.child(prelude::dynamic(move || {
			let horizontal = wide.get();
			let mut map = view()
				.gap(prelude::px(8.))
				.min_w(prelude::px(0.))
				.when(horizontal, |v| v.flex_row().items_center());
			let arrow = || {
				view().items_center().child(crate::icon(
					if horizontal { "chevron-right" } else { "chevron-down" },
					13.,
					muted,
				))
			};

			if links.iter().any(|l| !l.downstream) {
				map = map.child(column(&links, false, disclosure, horizontal)).child(arrow());
			}

			let center = view()
				.min_w(prelude::px(0.))
				.gap(prelude::px(3.))
				.p(prelude::px(10.))
				.rounded(prelude::px(9.))
				.bg(prelude::rgba(work::tint()))
				.when(horizontal, |v| v.flex_1())
				.child(work::note("Selected task"))
				.child(work::heading(&title));

			map = map.child(center);

			if links.iter().any(|l| l.downstream) {
				map = map.child(arrow()).child(column(&links, true, disclosure, horizontal));
			}

			map
		}))
}

fn column(links: &[WorkLink], downstream: bool, disclosure: Disclosure, horizontal: bool) -> View {
	let mut column = view()
		.min_w(prelude::px(0.))
		.gap(prelude::px(5.))
		.when(horizontal, |v| v.flex_1())
		.child(work::heading(if downstream { "Used by" } else { "Inputs" }));
	let active = disclosure.selected(links);

	for link in links.iter().filter(|l| l.downstream == downstream) {
		let id = link.id.clone();
		let key = id.clone();
		let selected = prelude::computed(move || active.with(|s| s.as_ref() == Some(&key)));
		let label = status(link);
		let tile = work::control(format!("{} ({label})", link.related_title), move || {
			// A reader opened this link, even when an outstanding check opened
			// the diagram first. Keep the receipt visible after confirmation.
			let open = selected.get_untracked();

			disclosure.active.set(if open { None } else { Some(id.clone()) });
			disclosure.expanded.set(Some(true));
		})
		.min_w(prelude::px(0.))
		.gap(prelude::px(2.))
		.border_1()
		.border_color(move || {
			if selected.get() { prelude::rgb(work::accent()) } else { prelude::rgba(work::tint()) }
		})
		.child(work::body(&link.related_title).number_of_lines(3))
		.child(work::note(label));

		column = column.child(tile);
	}

	column
}

#[cfg(test)]
mod tests {
	use nsh_core::{
		ApproxTextEngine, Core, MountItem,
		element::Root,
		prelude::{
			self, Accessible as _, Component, EventKind, EventPayload, IntoElement, NoEvent,
			ParentElement as _, Scope, view,
		},
	};

	use crate::work::inputs::{self, Disclosure, InputState, WorkLink};

	struct ProbeFixture;
	impl Component for ProbeFixture {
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

			view().child(inputs::diagram("Budget".into(), vec![link], disclosure)).child(
				prelude::when(
					move || disclosure.expanded.get().unwrap_or(false),
					|| view().label("reader kept open"),
				),
			)
		}
	}

	#[test]
	fn inspecting_an_automatic_input_prompt_keeps_it_open_after_the_check() {
		let mut core =
			Core::new(ApproxTextEngine, prelude::size(prelude::px(512.), prelude::px(510.)));

		core.mount_root(&Root::new::<ProbeFixture>(|| ()));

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
