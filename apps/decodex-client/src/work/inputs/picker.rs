//! Find an existing local outcome, then choose the effect of the link.
use super::{Target, action, actions, body, control, heading, note};
use crate::{
	Client,
	work::{owner_label, search, work_pages},
};
use decodex_protocol::work::{WorkCard, WorkCommand, WorkQuery, WorkState};
use nsh_core::prelude::{
	Element, FluentBuilder, ParentElement, Signal, Styled, View, dynamic, effect, px, signal, view,
};

pub(super) fn panel(client: Client, target: Target, used: Vec<String>, show: Signal<bool>) -> View {
	let value = signal(String::new());
	let pages = signal(Vec::<String>::new());
	let pick = signal(None::<String>);
	effect(move || {
		value.get();
		pages.set(Vec::new());
		pick.set(None);
	});
	let candidates = work_pages(client, move || {
		Some(WorkQuery {
			search: value.get().trim().into(),
			after: pages.with(|p| p.last().cloned()),
			..Default::default()
		})
	});
	let results = dynamic(move || {
		if candidates.loading() {
			return view().child(note("Finding Work…"));
		}
		if let Some(error) = candidates.error() {
			return view()
				.child(note(error))
				.child(actions().child(action("Try again", move || candidates.refetch())));
		}
		let Some(snapshot) = client.snapshot.get() else {
			return view().child(note("Connect to find Work."));
		};
		candidates.with(|page| {
			let Some(page) = page else {
				return view();
			};
			if let Some(id) = pick.get()
				&& let Some(card) = page.works.iter().find(|w| w.id == id && !used.contains(&w.id))
			{
				return choices(client, &target, card)
					.child(actions().child(action("Choose another", move || pick.set(None))));
			}
			let mut list = view().gap(px(5.));
			let mut included = 0;
			let mut next = page.next_after.clone();
			let mut last = None;
			for card in page.works.iter().filter(|w| w.id != target.id && !used.contains(&w.id)) {
				if included == 6 {
					next = last;
					break;
				}
				included += 1;
				last = Some(card.id.clone());
				let project = card
					.project_id
					.as_ref()
					.and_then(|id| snapshot.projects.iter().find(|p| &p.id == id));
				let owner = owner_label(&snapshot, &card.owner_agent_id);
				let id = card.id.clone();
				list = list.child(
					control(format!("Select {}", card.title), move || pick.set(Some(id.clone())))
						.child(body(&card.title))
						.when_some(project, |v, p| v.child(note(format!("Project: {}", p.name))))
						.child(note(format!("Owner: {owner}"))),
				);
			}
			if included == 0 {
				list = list.child(note("No other matching Work on this page."));
			}
			let mut nav = actions();
			if pages.with(|p| !p.is_empty()) {
				nav = nav.child(action("Previous matches", move || {
					pages.update(|p| {
						p.pop();
					});
					pick.set(None);
				}));
			}
			if let Some(cursor) = &next {
				let cursor = cursor.clone();
				nav = nav.child(action("More matches", move || {
					pages.update(|p| p.push(cursor.clone()));
					pick.set(None);
				}));
			}
			list.child(nav)
		})
	});
	view()
		.gap(px(6.))
		.child(heading("Add an input"))
		.child(note(
			"Choose saved Work. Require its result or decision to proceed, or keep it as a reference.",
		))
		.child(search("Search Work by title", value).auto_focus(true))
		.child(actions().child(action("Cancel link", move || show.set(false))))
		.child(results)
}

fn choices(client: Client, target: &Target, card: &WorkCard) -> View {
	let save = |required| {
		let target = target.clone();
		let command = WorkCommand::LinkInput {
			id: crate::request_id(),
			work_id: target.id.clone(),
			expected_requirements: target.revision.clone(),
			input_work_id: card.id.clone(),
			expected_input_requirements: card.requirements_id.clone(),
			required,
		};
		action(if required { "Require input" } else { "Add reference" }, move || {
			target.submit(client, command.clone())
		})
		.disabled(move || client.busy.get())
	};
	let required = card.state != WorkState::Cancelled;
	let explanation = if required {
		"To proceed, you must check a recorded answer or an accepted result. A reference does not block progress."
	} else {
		"Cancelled Work is available as a reference only."
	};
	let reached = nsh_core::prelude::element_ref();
	nsh_core::element::after_render(move || reached.reveal(nsh_core::RevealOptions::default()));
	view()
		.element_ref(&reached)
		.gap(px(4.))
		.child(heading(&card.title))
		.child(note(explanation))
		.child(actions().when(required, |v| v.child(save(true))).child(save(false)))
}
