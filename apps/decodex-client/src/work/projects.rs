//! Saved folders have explicit memberships. Choosing a lead reuses an existing Agent.
use decodex_protocol::{AgentActionDto, AgentSnapshotDto, EntityId, ProjectDto};
use nsh_core::{
	file_dialog::OpenDialog,
	prelude::{
		Element, FluentBuilder, ParentElement, Signal, Styled, View, dynamic, pick_paths, px, rgba,
		signal, spawn, view,
	},
};

use super::{action, actions, control, group, heading, muted, note, page, rows, search, title};
use crate::{Client, icon};

#[derive(Clone, Eq, PartialEq)]
enum Choice {
	Lead(String),
	Remove(String),
}

pub(super) fn panel(client: Client) -> View {
	let query = signal(String::new());
	let choice = signal(None);
	page("Projects")
		.child(
			view()
				.flex_row()
				.items_center()
				.gap(px(8.))
				.child(search("Search projects and chats", query).flex_1().min_w(px(0.)))
				.child(action("Add Project", move || add_project(client))),
		)
		.child(rows(dynamic(move || {
			let Some(snapshot) = client.snapshot.get() else {
				return view().child(note("Connect to see projects."));
			};
			let query = query.get().trim().to_lowercase();
			let mut list = view().gap(px(12.));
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
					let name = title(&snapshot, item);
					if show_all || name.to_lowercase().contains(&query) {
						let chat = id.clone();
						chats.push(
							control(format!("Open {name}"), move || client.open(chat.clone()))
								.child(
									view()
										.flex_row()
										.items_center()
										.gap(px(6.))
										.child(icon("navigation-chats", 14., muted()))
										.child(super::body(name).flex_1()),
								),
						);
					}
				}
				if show_all || !chats.is_empty() {
					empty = false;
					list = list.child(
						project_header(client, &snapshot, project, choice)
							.child(view().pl(px(14.)).children(chats)),
					);
				}
			}
			list.when(empty, |v| {
				v.child(note(if query.is_empty() {
					"Add a project folder to group related chats."
				} else {
					"No matching projects or chats."
				}))
			})
		})))
}

pub(crate) fn add_project(client: Client) {
	spawn(async move {
		let paths = pick_paths(OpenDialog::folders().button_label("Add Project")).await;
		match paths {
			Ok(Some(paths)) =>
				if let Some(directory) = paths.first().and_then(|p| p.to_str()) {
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
	let panel = group()
		.child(
			actions().child(icon("navigation-folder", 16., muted())).child(heading(&project.name)),
		)
		.child(note(&project.directory).selectable(true))
		.when_some(name, |v, name| v.child(note(format!("Project Lead: {name}"))))
		.child(
			actions()
				.child(action("New chat", move || client.new_chat(Some(chat.clone()))))
				.child(action(
					if name.is_some() { "Change lead" } else { "Choose lead" },
					move || choice.set((!choosing).then(|| lead.clone())),
				))
				.child(action("Remove project", move || choice.set(Some(remove.clone())))),
		);

	let Ok(project_id) = EntityId::new(&project.id) else {
		return panel.child(note("This project is unavailable. Refresh the project list."));
	};
	if confirming {
		return panel.child(note("Removing this project keeps its chats, Work and files.")).child(
			actions().child(action("Cancel", move || choice.set(None))).child(action(
				"Confirm removal",
				move || {
					choice.set(None);
					client.action(AgentActionDto::DeleteProject { project_id: project_id.clone() });
				},
			)),
		);
	}
	if !choosing {
		return panel;
	}
	let mut menu = actions();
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
			control(format!("Set {} as Project Lead", agent.name), move || {
				choice.set(None);
				client.action(AgentActionDto::SetProjectLead {
					project_id: project_id.clone(),
					agent_id: agent_id.clone(),
				});
			})
			.bg(rgba(super::tint()))
			.child(super::body(&agent.name)),
		);
	}
	panel
		.when(empty, |v| v.child(note("Start a new chat to add another Agent.")))
		.child(menu.child(action("Cancel", move || choice.set(None))))
}
