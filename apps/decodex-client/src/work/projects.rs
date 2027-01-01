//! Saved folders have explicit memberships. Choosing a lead reuses an existing Agent.
use nsh_core::prelude::{
	self, Element as _, FluentBuilder as _, ParentElement as _, Signal, Styled as _, View,
};

use crate::{
	Client,
	work::{self, muted},
};
use decodex_protocol::{AgentActionDto, AgentSnapshotDto, EntityId, ProjectDto};

#[derive(Clone, Eq, PartialEq)]
enum Choice {
	Lead(String),
	Remove(String),
}

pub(super) fn panel(client: Client) -> View {
	let query = prelude::signal(String::new());
	let choice = prelude::signal(None);

	work::page("Projects")
		.child(
			prelude::view()
				.flex_row()
				.items_center()
				.gap(prelude::px(8.))
				.child(
					work::search("Search projects and chats", query)
						.flex_1()
						.min_w(prelude::px(0.)),
				)
				.child(work::action("Add Project", move || add_project(client))),
		)
		.child(work::rows(prelude::dynamic(move || {
			let Some(snapshot) = client.snapshot.get() else {
				return prelude::view().child(work::note("Connect to see projects."));
			};
			let query = query.get().trim().to_lowercase();
			let mut list = prelude::view().gap(prelude::px(12.));
			let mut empty = true;

			for project in &snapshot.projects {
				let show_all = query.is_empty()
					|| project.name.to_lowercase().contains(&query)
					|| project.directory.to_lowercase().contains(&query);
				let mut chats = Vec::new();

				for id in &project.agent_ids {
					if snapshot.archived_work_ids.contains(id)
						|| snapshot.side_chat_sources.contains_key(id)
					{
						continue;
					}

					let Some(item) = snapshot.work_items.iter().find(|item| item.id == *id) else {
						continue;
					};
					let name = work::title(&snapshot, item);

					if show_all || name.to_lowercase().contains(&query) {
						let chat = id.clone();

						chats.push(
							work::control(format!("Open {name}"), move || {
								client.open(chat.clone())
							})
							.child(
								prelude::view()
									.flex_row()
									.items_center()
									.gap(prelude::px(6.))
									.child(crate::icon("navigation-chats", 14., muted))
									.child(super::body(name).flex_1()),
							),
						);
					}
				}

				if show_all || !chats.is_empty() {
					empty = false;
					list = list.child(
						project_header(client, &snapshot, project, choice)
							.child(prelude::view().pl(prelude::px(14.)).children(chats)),
					);
				}
			}

			list.when(empty, |v| {
				v.child(work::note(if query.is_empty() {
					"Add a project folder to group related chats."
				} else {
					"No matching projects or chats."
				}))
			})
		})))
}

pub(crate) fn add_project(client: Client) {
	prelude::spawn(async move {
		match prelude::file_dialog().button_label("Add Project").open_folder().await {
			Ok(Some(path)) =>
				if let Some(directory) = path.to_str() {
					client.add_project(directory);
				} else {
					client.error("Choose a folder with a readable path.".into());
				},
			Ok(None) => {},
			Err(_) => client.error("The folder picker could not open. Try again.".into()),
		}
	});
}

fn project_header(
	client: Client,
	snapshot: &AgentSnapshotDto,
	project: &ProjectDto,
	choice: Signal<Option<Choice>>,
) -> View {
	let chat = project.id.clone();
	let lead = Choice::Lead(chat.clone());
	let remove = Choice::Remove(chat.clone());
	let current = choice.get();
	let choosing = current.as_ref() == Some(&lead);
	let confirming = current.as_ref() == Some(&remove);
	let name = project.lead_agent_id.as_ref().map(|id| super::agent_name(snapshot, id));
	let panel = work::group()
		.child(
			work::actions()
				.child(crate::icon("navigation-folder", 16., muted))
				.child(work::heading(&project.name)),
		)
		.child(work::note(&project.directory).selectable(true))
		.when_some(name, |v, name| v.child(work::note(format!("Project Lead: {name}"))))
		.child(
			work::actions()
				.child(work::action("New chat", move || client.new_chat(Some(chat.clone()))))
				.child(work::action(
					if name.is_some() { "Change lead" } else { "Choose lead" },
					move || choice.set((!choosing).then(|| lead.clone())),
				))
				.child(work::action("Remove project", move || choice.set(Some(remove.clone())))),
		);
	let Ok(project_id) = EntityId::new(&project.id) else {
		return panel.child(work::note("This project is unavailable. Refresh the project list."));
	};

	if confirming {
		return panel
			.child(work::note("Removing this project keeps its chats, tasks and files."))
			.child(work::actions().child(work::action("Cancel", move || choice.set(None))).child(
				work::action("Confirm removal", move || {
					choice.set(None);
					client.action(AgentActionDto::DeleteProject { project_id: project_id.clone() });
				}),
			));
	}
	if !choosing {
		return panel;
	}

	let mut menu = work::actions();
	let mut empty = true;

	for agent in snapshot.agents.iter() {
		if snapshot.archived_work_ids.contains(&agent.id)
			|| project.lead_agent_id.as_ref() == Some(&agent.id)
		{
			continue;
		}

		let Ok(agent_id) = EntityId::new(&agent.id) else { continue };
		let project_id = project_id.clone();

		empty = false;
		menu = menu.child(
			work::control(format!("Set {} as Project Lead", agent.name), move || {
				choice.set(None);
				client.action(AgentActionDto::SetProjectLead {
					project_id: project_id.clone(),
					agent_id: agent_id.clone(),
				});
			})
			.bg(prelude::rgba(super::tint()))
			.child(super::body(&agent.name)),
		);
	}

	panel
		.when(empty, |v| v.child(work::note("Start a new chat to add another Agent.")))
		.child(menu.child(work::action("Cancel", move || choice.set(None))))
}
