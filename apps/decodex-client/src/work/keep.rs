//! Save a goal or explicitly queue a new assignment.
pub(super) mod methods;

use super::{action, actions, body, heading, note, primary, response};
use crate::{
	Client,
	client::ActionResult,
	workspace::{self, Dialog},
};
use decodex_protocol::{
	AgentActionDto, AgentSnapshotDto, ClientProfile, EntityId,
	work::{RetainedMethod, Work, WorkCommand, WorkRequirements, WorkScope, WorkState},
};
use nsh_core::prelude::{
	Accessible, IntoElement, ParentElement, Signal, Styled, View, dynamic, px, signal, view,
};

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Draft {
	id: String,
	profile: Option<ClientProfile>,
	runtime: Option<EntityId>,
	scope: WorkScope,
	owner: Option<String>,
	method: Option<RetainedMethod>,
	preference: Option<String>,
}

fn eligible(snapshot: &AgentSnapshotDto, scope: &WorkScope) -> Vec<(String, String)> {
	snapshot
		.agents
		.iter()
		.filter(|agent| {
			!snapshot.archived_work_ids.contains(&agent.id)
				&& match scope {
					WorkScope::All =>
						!snapshot.assistant.is_conversation(&agent.id)
							|| snapshot
								.active_assistant_chat()
								.or(snapshot.assistant.agent_id.as_deref())
								== Some(agent.id.as_str()),
					WorkScope::Plan(_) => false,
					WorkScope::Owner(id) => &agent.id == id,
					WorkScope::Project(id) => snapshot.projects.iter().any(|p| {
						p.id == *id
							&& (p.lead_agent_id.as_ref() == Some(&agent.id)
								|| p.agent_ids.contains(&agent.id))
					}),
				}
		})
		.map(|a| (a.id.clone(), super::owner_label(snapshot, &a.id)))
		.collect()
}

fn preferred(
	snapshot: &AgentSnapshotDto,
	scope: &WorkScope,
	choices: &[(String, String)],
) -> Option<String> {
	if let [(only, _)] = choices {
		return Some(only.clone());
	}
	let preferred = match scope {
		WorkScope::All =>
			snapshot.active_assistant_chat().or(snapshot.assistant.agent_id.as_deref()),
		WorkScope::Project(key) =>
			snapshot.projects.iter().find(|p| &p.id == key)?.lead_agent_id.as_deref(),
		WorkScope::Owner(id) => Some(id.as_str()),
		WorkScope::Plan(_) => None,
	}?;
	choices.iter().any(|(id, _)| id == preferred).then(|| preferred.to_owned())
}

fn available(snapshot: &AgentSnapshotDto, scope: &WorkScope) -> bool {
	(scope == &WorkScope::All && snapshot.assistant.agent_id.is_none())
		|| !eligible(snapshot, scope).is_empty()
}

pub(crate) fn can_create(client: Client) -> bool {
	client.connected.get()
		&& client.snapshot.with(|data| {
			data.as_ref().is_some_and(|s| available(s, &super::overview::current_scope()))
		})
}

pub(crate) fn create(client: Client) {
	if client.work_draft.with_untracked(Option::is_some) {
		return;
	}
	let Some(snapshot) =
		client.snapshot.get_untracked().filter(|_| client.connected.get_untracked())
	else {
		client.error("Connect before creating a task.".into());
		return;
	};
	let scope = super::overview::current_scope();
	let choices = eligible(&snapshot, &scope);
	client.work_draft.set(Some(Draft {
		id: crate::request_id(),
		profile: client.profile.get_untracked(),
		runtime: snapshot.runtime_source.clone(),
		owner: preferred(&snapshot, &scope, &choices),
		scope,
		method: None,
		preference: None,
	}));
}

/// Reuse opens a local draft. Only the explicit start action assigns the new goal.
fn reuse(client: Client, owner: &str, project: Option<&str>) -> Option<Draft> {
	if client.work_draft.with_untracked(Option::is_some) {
		return None;
	}
	let Some(snapshot) =
		client.snapshot.get_untracked().filter(|_| client.connected.get_untracked())
	else {
		client.error("Connect before creating a task.".into());
		return None;
	};
	let scope =
		project.map_or_else(|| WorkScope::Owner(owner.into()), |id| WorkScope::Project(id.into()));
	if !eligible(&snapshot, &scope).iter().any(|(id, _)| id == owner) {
		client.error("The original owner is unavailable for this task.".into());
		return None;
	}
	Some(Draft {
		id: crate::request_id(),
		profile: client.profile.get_untracked(),
		runtime: snapshot.runtime_source.clone(),
		scope,
		owner: Some(owner.into()),
		method: None,
		preference: None,
	})
}

pub(super) fn from_method(client: Client, method: RetainedMethod) {
	if let Some(mut draft) = reuse(client, &method.owner_agent_id, method.project_id.as_deref()) {
		draft.method = Some(method);
		client.work_draft.set(Some(draft));
	}
}

pub(super) fn from_preference(
	client: Client,
	owner: &str,
	project: Option<&str>,
	preference: &str,
) {
	if let Some(mut draft) = reuse(client, owner, project) {
		draft.preference = Some(preference.into());
		client.work_draft.set(Some(draft));
	}
}

pub(super) fn title(value: &str) -> String {
	let first = value
		.trim()
		.lines()
		.map(|line| line.trim_start_matches(['#', ' ', '*', '>']))
		.find(|line| !line.is_empty())
		.unwrap_or_else(|| value.trim().lines().next().unwrap_or_default());
	if first.len() <= 120 {
		return first.trim().to_owned();
	}
	let excerpt = &first[..first.floor_char_boundary(120 - '…'.len_utf8())];
	if let Some((heading, _)) = excerpt.split_once(['｜', '|', '。', '!', '?', '！', '？'])
		&& !heading.trim().is_empty()
	{
		return heading.trim().into();
	}
	format!("{}…", excerpt.trim_end())
}

fn owner_menu(choices: &[(String, String)], choice: Signal<Option<String>>) -> impl IntoElement {
	let choices = choices.to_vec();
	dynamic(move || {
		let current = choice.get();
		let label = choices
			.iter()
			.find(|(id, _)| Some(id) == current.as_ref())
			.map(|(_, name)| name.as_str());
		if choices.len() == 1
			&& let Some(label) = label
		{
			return note(format!("Owner: {label}"))
				.number_of_lines(1)
				.max_w(px(210.))
				.into_element();
		}
		let items = choices
			.iter()
			.map(|(id, name)| {
				super::MenuButtonItem::new(id.clone(), name.clone())
					.checked(Some(id) == current.as_ref())
			})
			.collect();
		super::filter_menu("Owner", label.unwrap_or("Choose owner"), items, move |id| {
			choice.set(Some(id.into()))
		})
	})
}

// A project and an Agent can have the same name. Do not infer the project from
// the owner. Changing this draft must not change the Work list behind it.
fn assignment(
	client: Client,
	snapshot: std::rc::Rc<AgentSnapshotDto>,
	project: Signal<Option<String>>,
	owner: Signal<Option<String>>,
) -> impl IntoElement {
	let options = nsh_core::prelude::computed(move || {
		let scope = project.get().map_or(WorkScope::All, WorkScope::Project);
		let choices = eligible(&snapshot, &scope);
		let default = preferred(&snapshot, &scope, &choices);
		(choices, default)
	});
	nsh_core::prelude::effect(move || {
		let (choices, default) = options.get();
		if !choices.iter().any(|(id, _)| owner.with_untracked(|o| o.as_ref() == Some(id))) {
			owner.set(default);
		}
	});
	actions().child(super::project_menu(client, project, "No project")).child(dynamic(move || {
		let (choices, _) = options.get();
		if choices.is_empty() {
			note("Choose a project with an owner or select No project.").into_element()
		} else {
			owner_menu(&choices, owner).into_element()
		}
	}))
}

fn set_up_owner(
	client: Client,
	choice: Signal<Option<String>>,
	feedback: Signal<Option<&'static str>>,
) -> impl IntoElement {
	// Keep the new goal mounted until the service reports the new Assistant.
	let available = nsh_core::prelude::computed(move || {
		client.snapshot.with(|snapshot| {
			let snapshot = snapshot.as_ref()?;
			let id = snapshot.active_assistant_chat().or(snapshot.assistant.agent_id.as_deref())?;
			eligible(snapshot, &WorkScope::All).into_iter().find(|(owner, _)| owner == id)
		})
	});
	nsh_core::prelude::effect(move || {
		choice.set(available.get().map(|(id, _)| id));
	});
	dynamic(move || {
		if let Some((_, name)) = available.get() {
			return view().child(note(format!("Owner: {name}")));
		}
		if client.busy.get() {
			return view().child(note("Preparing Assistant…"));
		}
		let create = action("Set up Assistant", move || {
			if client.busy.get_untracked() {
				return;
			}
			let Ok(agent_id) = EntityId::new(crate::request_id()) else { return };
			feedback.set(None);
			client.track(AgentActionDto::CreateAssistant { agent_id }, move |result| {
				if !matches!(result, ActionResult::Accepted(_)) {
					feedback.try_set(Some("Check the Assistant setup before saving this goal."));
				}
			});
		})
		.disabled(move || client.busy.get() || !client.connected.get());
		view()
			.gap(px(5.))
			.child(note("Set up a local Assistant to own this goal."))
			.child(actions().child(create))
	})
}

pub(crate) fn dialog(client: Client) -> impl IntoElement {
	dynamic(move || {
		let source = client.work_draft.get()?;
		let close = move || client.work_draft.set(None);
		let snapshot = client.snapshot.get_untracked()?;
		let name = "New task";
		let subtitle = source
			.scope
			.project_id()
			.and_then(|id| snapshot.projects.iter().find(|p| p.id == id))
			.map_or_else(|| "No project".into(), |p| format!("Project: {}", p.name));
		let mut choices = eligible(&snapshot, &source.scope);
		if source.preference.is_some() {
			choices.retain(|(id, _)| Some(id) == source.owner.as_ref());
		}
		let setup = choices.is_empty()
			&& source.scope == WorkScope::All
			&& snapshot.assistant.agent_id.is_none();
		if choices.is_empty() && !setup {
			let content = view()
				.size_full()
				.p(px(18.))
				.gap(px(10.))
				.child(heading(name))
				.child(note(subtitle))
				.child(body(
					"This owner is no longer available. Check Archived to restore the chat.",
				))
				.child(actions().child(action("Cancel", close)).child(action(
					"Open Archived",
					move || {
						close();
						crate::sidebar::archive(client);
					},
				)));
			return Some(workspace::dialog(name, Dialog::Notice, close, content));
		}
		let owner = signal(source.owner.clone());
		let project = signal(source.scope.project_id().map(str::to_owned));
		let (title, criteria) = source.fields();
		let method = signal(source.method.clone());
		let feedback = signal(None);
		let disabled = move || {
			!client.connected.get()
				|| client.busy.get()
				|| owner.with(Option::is_none)
				|| !valid(title, 16_384)
				|| criteria.with(|s| {
					s.trim().len() > 16_384 || (method.with(Option::is_some) && s.trim().is_empty())
				})
		};
		// Keep the project and owner visible when a long example or the keyboard
		// scrolls the fields. The save controls stay outside this scroll area too.
		let context = if setup {
			note(subtitle).into_element()
		} else if source.scope == WorkScope::All && !snapshot.projects.is_empty() {
			assignment(client, snapshot, project, owner).into_element()
		} else {
			actions()
				.gap(px(14.))
				.child(note(subtitle))
				.child(owner_menu(&choices, owner))
				.into_element()
		};
		let mut fields = view().gap(px(6.));
		if setup {
			fields = fields.child(set_up_owner(client, owner, feedback));
		} else if source.preference.is_none() {
			fields = fields.child(methods::picker(client, project, owner, method, criteria));
		}
		let save = move |start: bool| {
			let source = source.clone();
			move || {
				if disabled() {
					return;
				}
				let Some(chosen) = owner.get_untracked() else { return };
				feedback.set(None);
				let mut draft = source.clone();
				if draft.scope == WorkScope::All {
					draft.scope =
						project.get_untracked().map_or(WorkScope::All, WorkScope::Project);
				}
				draft.method = method.get_untracked();
				draft.save(
					client,
					chosen,
					title.get_untracked(),
					criteria.get_untracked(),
					feedback,
					start,
				);
			}
		};
		let controls = actions().child(action("Cancel", close));
		let controls = controls
			.child(action("Save task", save(false)).disabled(disabled))
			.child(primary("Save and start", save(true)).disabled(disabled));
		let content = view()
			.size_full()
			.p(px(18.))
			.gap(px(8.))
			.child(heading(name))
			.child(context)
			.child(request_fields(fields, title, criteria, method))
			.child(save_hint(client, title, criteria, feedback))
			.child(controls);

		Some(workspace::dialog(name, Dialog::Form, close, content))
	})
}

fn request_fields(
	fields: View,
	title: Signal<String>,
	criteria: Signal<String>,
	method: Signal<Option<RetainedMethod>>,
) -> impl IntoElement {
	let caption = move || {
		if method.with(Option::is_some) {
			"Completion criteria"
		} else {
			"Completion criteria (optional)"
		}
	};
	crate::motion::scroll().flex_1().min_h(px(0.)).child(
		fields
			.child(heading("Goal"))
			.child(response("Goal", title).auto_focus(true))
			.child(dynamic(move || heading(caption())))
			.child(response("Leave blank to check against your request.", criteria).label(caption)),
	)
}

fn save_hint(
	client: Client,
	title: Signal<String>,
	criteria: Signal<String>,
	feedback: Signal<Option<&'static str>>,
) -> impl IntoElement {
	let help = "Save and start sends the goal to the owner and uses account quota.";
	dynamic(move || {
		if !client.connected.get() {
			note("Reconnect before saving the task.")
		} else if title.with(|s| s.trim().len() > 16_384) {
			note("Shorten the goal to 16 KiB or less.")
		} else if criteria.with(|s| s.trim().len() > 16_384) {
			note("Shorten the completion criteria to 16 KiB or less.")
		} else {
			note(feedback.get().unwrap_or(help))
		}
	})
}

fn valid(field: Signal<String>, limit: usize) -> bool {
	field.with(|s| !s.trim().is_empty() && s.trim().len() <= limit)
}

impl Draft {
	// Edit a copy so cancelling leaves the example and saved preference intact.
	fn fields(&self) -> (Signal<String>, Signal<String>) {
		let criteria = self
			.preference
			.clone()
			.or_else(|| self.method.as_ref().map(|m| m.criterion.clone()))
			.unwrap_or_default();
		(signal(String::new()), signal(criteria))
	}

	fn save(
		self,
		client: Client,
		agent: String,
		goal: String,
		criteria: String,
		feedback: Signal<Option<&'static str>>,
		start: bool,
	) {
		let Ok(agent_id) = EntityId::new(&agent) else { return };
		let from_method = self.method.is_some();
		if self.method.as_ref().is_some_and(|m| {
			m.owner_agent_id != agent || m.project_id.as_deref() != self.scope.project_id()
		}) {
			feedback.set(Some("Choose a method for this owner and project."));
			return;
		}
		if (self.preference.is_some() && self.owner.as_ref() != Some(&agent))
			|| self.profile != client.profile.get_untracked()
			|| !client.snapshot.with_untracked(|s| {
				s.as_ref().is_some_and(|s| {
					s.runtime_source == self.runtime
						&& eligible(s, &self.scope).iter().any(|(id, _)| id == &agent)
				})
			}) {
			feedback.set(Some("The workspace changed. Open the original view and try again."));
			return;
		}
		let goal = goal.trim().to_owned();
		let criteria = if criteria.trim().is_empty() && !from_method {
			goal.clone()
		} else {
			criteria.trim().to_owned()
		};
		let work = self.id;
		let command = {
			let work = Work {
				id: work.clone(),
				project_id: self.scope.project_id().map(str::to_owned),
				owner_agent_id: agent.clone(),
				title: title(&goal),
				requirements: WorkRequirements {
					id: crate::request_id(),
					goal,
					criteria,
					source: self
						.method
						.as_ref()
						.map_or_else(|| "user".into(), RetainedMethod::reference),
				},
				state: WorkState::Open,
				reason: None,
				resume_condition: None,
				user_hold: false,
				assessment: None,
			};
			if start { WorkCommand::Assign { work } } else { WorkCommand::Create { work } }
		};
		client.track(AgentActionDto::ManageWork { agent_id, command }, move |result| {
			if !client.work_draft.with_untracked(|v| v.as_ref().is_some_and(|d| d.id == work)) {
				return;
			}
			match result {
				ActionResult::Accepted(_) => {
					client.work_draft.set(None);
					if start {
						client.open(agent);
					} else {
						super::overview::created(client, work);
					}
				},
				ActionResult::Rejected => {
					feedback.try_set(Some(if from_method {
						"Could not save the task. Check the original review or remove the method."
					} else {
						"Could not save the task. Refresh the workspace and try again."
					}));
				},
				ActionResult::Unknown => {
					feedback.try_set(Some(
						"Save status is unknown. Check All tasks before trying again.",
					));
				},
			}
		});
	}
}

#[cfg(test)]
mod tests {
	use super::{WorkScope, eligible, preferred, title};

	#[test]
	fn opening_a_manual_task_keeps_the_chat_draft_and_waits_for_an_explicit_action() {
		crate::client::tests::run(|client| {
			client.connected.set(true);
			client.snapshot.set(Some(crate::client::tests::snapshot(&[]).into()));
			client.draft.set("Unsent travel dates".into());
			client.section.set(crate::Section::Work);
			assert!(super::can_create(client));
			super::create(client);
			let draft = client.work_draft.get().unwrap();
			assert_eq!(draft.scope, WorkScope::All);
			assert!(draft.owner.is_none());
			super::create(client);
			assert_eq!(client.work_draft.get(), Some(draft));
			assert_eq!(client.section.get(), crate::Section::Work);
			assert_eq!(client.draft.get(), "Unsent travel dates");
			assert!(!client.busy.get());
			assert!(client.pending.get().is_none());
		});
	}

	#[test]
	fn new_goals_use_only_available_owners_in_the_original_scope() {
		let mut snapshot = crate::client::tests::snapshot(&[]);

		assert!(super::available(&snapshot, &WorkScope::All));
		assert!(!super::available(&snapshot, &WorkScope::Owner("ordinary-chat".into())));
		snapshot.assistant.agent_id = Some("home".into());
		assert!(!super::available(&snapshot, &WorkScope::All));
		for id in ["home", "lead", "analyst", "editor"] {
			snapshot.agents.push(decodex_protocol::work::Agent {
				id: id.into(),
				name: id.into(),
				native_thread_id: None,
				assistant: id == "home",
				managed_conversation_ids: vec![],
				scheduled_wakes: vec![],
			});
		}
		snapshot.projects.push(decodex_protocol::ProjectDto {
			id: "survey".into(),
			name: "Survey".into(),
			directory: "/survey".into(),
			native_project_id: None,
			lead_agent_id: Some("lead".into()),
			agent_ids: vec!["analyst".into(), "editor".into()],
		});
		let project = WorkScope::Project("survey".into());
		let default = |scope| preferred(&snapshot, &scope, &eligible(&snapshot, &scope));
		assert_eq!(default(WorkScope::All).as_deref(), Some("home"));
		assert_eq!(default(project.clone()).as_deref(), Some("lead"));
		assert_eq!(default(WorkScope::Owner("editor".into())).as_deref(), Some("editor"));
		snapshot.archived_work_ids.insert("lead".into());
		assert!(eligible(&snapshot, &WorkScope::Owner("lead".into())).is_empty());
		let available = eligible(&snapshot, &project);
		assert_eq!(available.len(), 2);
		assert_eq!(preferred(&snapshot, &project, &available), None);
		snapshot.agents[2].name = "Morgan".into();
		snapshot.agents[3].name = "Morgan".into();
		snapshot.agent_slots.insert("analyst".into(), 12);
		snapshot.agent_slots.insert("editor".into(), 6);
		assert_eq!(
			eligible(&snapshot, &project),
			[
				("analyst".to_owned(), "Morgan (A12)".to_owned()),
				("editor".to_owned(), "Morgan (A6)".to_owned()),
			]
		);
		snapshot.archived_work_ids.insert("editor".into());
		assert_eq!(
			preferred(&snapshot, &project, &eligible(&snapshot, &project)).as_deref(),
			Some("analyst")
		);
		assert!(super::available(&snapshot, &project));

		snapshot.archived_work_ids.insert("analyst".into());

		assert!(!super::available(&snapshot, &project));
	}

	#[test]
	fn a_default_title_stops_at_a_character_boundary_and_omits_markdown_heading_syntax() {
		let text = format!("  # A{}\nmore", "站".repeat(42));
		assert_eq!(title(&text), format!("A{}…", "站".repeat(38)));
		assert_eq!(title(&format!("旧金山潮汐展签｜{text}")), "旧金山潮汐展签");
		assert_eq!(title("##\n> 旧金山午后展签\n补充信息"), "旧金山午后展签");
		assert_eq!(title("***"), "***");
	}
}
