//! Find an existing local outcome, then choose the effect of the link.
use super::{Target, action, actions, body, control, heading, note};
use crate::{
	Client,
	work::{agent_name, search, work_pages},
};
use decodex_protocol::work::{WorkCard, WorkCommand, WorkQuery, WorkState};
use nsh_core::prelude::{
	FluentBuilder, ParentElement, Signal, Styled, View, dynamic, effect, px, signal, view,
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
				let owner = agent_name(&snapshot, &card.owner_agent_id);
				let label = project.map_or_else(
					|| format!("Owner: {owner}"),
					|p| format!("Project: {}\nOwner: {owner}", p.name),
				);
				let id = card.id.clone();
				let select =
					control(format!("Select {}", card.title), move || pick.set(Some(id.clone())))
						.child(body(&card.title))
						.child(note(label));
				let t = target.clone();
				let card = card.clone();
				list = list.child(select).child(dynamic(move || {
					if pick.with(|s| s.as_ref() != Some(&card.id)) {
						return None;
					}
					Some(choices(client, &t, &card))
				}));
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
		.child(heading("Link Work"))
		.child(search("Search for a source", value).auto_focus(true))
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
		"A required input pauses new assignments and completion until you check a result or decision. A reference does not block progress."
	} else {
		"Cancelled Work is available as a reference only."
	};
	view()
		.gap(px(4.))
		.child(note(explanation))
		.child(actions().when(required, |v| v.child(save(true))).child(save(false)))
}
