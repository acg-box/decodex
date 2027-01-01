//! Find an existing local outcome, then choose the effect of the link.
use nsh_core::{
	RevealOptions, element,
	prelude::{
		self, Element as _, FluentBuilder as _, ParentElement as _, Signal, Styled as _, View,
	},
};

use crate::{
	Client,
	work::{
		inputs::Target,
		{self},
	},
};
use decodex_protocol::work::{WorkCard, WorkCommand, WorkQuery, WorkState};

pub(super) fn panel(
	client: Client,
	target: Target,
	used: Vec<String>,
	close: impl Fn() + 'static,
) -> View {
	let value = prelude::signal(String::new());
	let pages = prelude::signal(Vec::<String>::new());
	let pick = prelude::signal(None::<String>);

	prelude::effect(move || {
		value.get();
		pages.set(Vec::new());
		pick.set(None);
	});

	let candidates = work::work_pages(client, move || {
		Some(WorkQuery {
			search: value.get().trim().into(),
			after: pages.with(|p| p.last().cloned()),
			..Default::default()
		})
	});
	let results = prelude::dynamic(move || {
		if candidates.loading() {
			return prelude::view().child(work::note("Finding tasks…"));
		}

		if let Some(error) = candidates.error() {
			return prelude::view().child(work::note(error)).child(
				work::actions().child(work::action("Try again", move || candidates.refetch())),
			);
		}

		let Some(snapshot) = client.snapshot.get() else {
			return prelude::view().child(work::note("Connect to find tasks."));
		};

		candidates.with(|page| {
			let Some(page) = page else {
				return prelude::view();
			};

			if let Some(id) = pick.get()
				&& let Some(card) = page.works.iter().find(|w| w.id == id && !used.contains(&w.id))
			{
				return choices(client, &target, card).child(
					work::actions().child(work::action("Choose another", move || pick.set(None))),
				);
			}

			let mut list = prelude::view().gap(prelude::px(5.));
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
				let owner = work::owner_label(&snapshot, &card.owner_agent_id);
				let id = card.id.clone();

				list = list.child(
					work::control(format!("Select {}", card.title), move || {
						pick.set(Some(id.clone()))
					})
					.child(work::body(&card.title))
					.when_some(project, |v, p| v.child(work::note(format!("Project: {}", p.name))))
					.child(work::note(format!("Owner: {owner}"))),
				);
			}

			if included == 0 {
				list = list.child(work::note("No other matching tasks on this page."));
			}

			list.child(page_controls(pages, pick, next))
		})
	});

	prelude::view()
		.gap(prelude::px(6.))
		.child(work::heading("Add dependency"))
		.child(work::note("Choose a task to wait for or use as a reference."))
		.child(
			work::actions()
				.child(
					work::search("Search tasks", value)
						.auto_focus(true)
						.flex_1()
						.min_w(prelude::px(128.)),
				)
				.child(work::action("Cancel", close)),
		)
		.child(results)
}

fn page_controls(
	pages: Signal<Vec<String>>,
	pick: Signal<Option<String>>,
	next: Option<String>,
) -> View {
	let mut nav = work::actions();

	if pages.with(|p| !p.is_empty()) {
		nav = nav.child(work::action("Previous matches", move || {
			pages.update(|p| {
				p.pop();
			});
			pick.set(None);
		}));
	}

	if let Some(cursor) = next {
		nav = nav.child(work::action("More matches", move || {
			pages.update(|p| p.push(cursor.clone()));
			pick.set(None);
		}));
	}

	nav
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

		work::action(if required { "Require input" } else { "Add reference" }, move || {
			target.submit(client, command.clone())
		})
		.disabled(move || client.busy.get())
	};
	let required = card.state != WorkState::Cancelled;
	let explanation = if required {
		"To proceed, you must check a recorded answer or an accepted result. A reference does not block progress."
	} else {
		"You can only use a cancelled task as a reference."
	};
	let reached = prelude::element_ref();

	element::after_render(move || reached.reveal(RevealOptions::default()));

	prelude::view()
		.element_ref(&reached)
		.gap(prelude::px(4.))
		.child(work::heading(&card.title))
		.child(work::note(explanation))
		.child(work::actions().when(required, |v| v.child(save(true))).child(save(false)))
}
