//! Save a response, save a goal, or explicitly queue a new assignment.
pub(super) mod methods;
mod request;
pub(super) use request::entry;

use super::{action, actions, body, heading, note, primary, response, search};
use crate::{
	Client, Section,
	client::ActionResult,
	timeline::Outline,
	workspace::{self, Dialog},
};
use decodex_protocol::{
	AgentActionDto, AgentSnapshotDto, AgentTimelineContent as Entry, AgentTimelinePage,
	ClientProfile, EntityId,
	work::{
		KeptResponse, RetainedMethod, Work, WorkCommand, WorkRequirements, WorkScope, WorkState,
	},
};
use nsh_core::prelude::{
	Accessible, Element, IntoElement, ParentElement, Signal, Styled, View, dynamic, px, signal,
	view,
};

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Draft {
	id: String,
	request: Option<Signal<String>>,
	profile: Option<ClientProfile>,
	runtime: Option<EntityId>,
	scope: WorkScope,
	owner: Option<String>,
	reply: Option<KeptResponse>,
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
					WorkScope::All => true,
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
		WorkScope::All => snapshot.assistant.agent_id.as_ref(),
		WorkScope::Project(key) =>
			snapshot.projects.iter().find(|p| &p.id == key)?.lead_agent_id.as_ref(),
		WorkScope::Owner(id) => Some(id),
		WorkScope::Plan(_) => None,
	}?;
	choices.iter().any(|(id, _)| id == preferred).then(|| preferred.clone())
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
	if let Some(draft) = new_goal(client, None) {
		client.work_draft.set(Some(draft));
	}
}

pub(crate) fn plan(client: Client) {
	let scope = if client.section.get_untracked() == Section::Work {
		super::overview::current_scope()
	} else {
		WorkScope::All
	};
	let goal = request::draft(&scope).value("goal").unwrap_or_default();
	plan_request(client, &scope, &goal);
}

fn plan_request(client: Client, scope: &WorkScope, goal: &str) {
	if goal.trim().len() > 16_384 {
		client.error("Shorten the request to 16 KiB or less.".into());
		return;
	}
	let Some(snapshot) =
		client.snapshot.get_untracked().filter(|_| client.connected.get_untracked())
	else {
		client.error("Connect before planning Work.".into());
		return;
	};
	let project = scope.project_id();
	if project.is_some_and(|id| !snapshot.projects.iter().any(|p| p.id == id)) {
		client.error("Choose an available project in Work.".into());
		return;
	}
	// An archived Assistant still has an identity but no active conversation.
	// A new project chat can propose a plan without changing that identity.
	let owner = snapshot.assistant.agent_id.as_ref().filter(|id| {
		scope == &WorkScope::All
			&& !snapshot.archived_work_ids.contains(*id)
			&& snapshot.agents.iter().any(|agent| &agent.id == *id)
	});
	client.draft_work_plan(owner.cloned(), project.map(str::to_owned), goal);
}

fn new_goal(client: Client, request: Option<Signal<String>>) -> Option<Draft> {
	let Some(snapshot) =
		client.snapshot.get_untracked().filter(|_| client.connected.get_untracked())
	else {
		client.error("Connect before creating Work.".into());
		return None;
	};
	let scope = super::overview::current_scope();
	let choices = eligible(&snapshot, &scope);
	Some(Draft {
		id: crate::request_id(),
		request,
		profile: client.profile.get_untracked(),
		runtime: snapshot.runtime_source.clone(),
		owner: preferred(&snapshot, &scope, &choices),
		scope,
		reply: None,
		method: None,
		preference: None,
	})
}

/// Reuse opens a local draft. Only the explicit start action assigns the new goal.
fn reuse(client: Client, owner: &str, project: Option<&str>) -> Option<Draft> {
	if client.work_draft.with_untracked(Option::is_some) {
		return None;
	}
	let Some(snapshot) =
		client.snapshot.get_untracked().filter(|_| client.connected.get_untracked())
	else {
		client.error("Connect before creating Work.".into());
		return None;
	};
	let scope =
		project.map_or_else(|| WorkScope::Owner(owner.into()), |id| WorkScope::Project(id.into()));
	if !eligible(&snapshot, &scope).iter().any(|(id, _)| id == owner) {
		client.error("The original owner is unavailable for this Work.".into());
		return None;
	}
	Some(Draft {
		id: crate::request_id(),
		request: None,
		profile: client.profile.get_untracked(),
		runtime: snapshot.runtime_source.clone(),
		scope,
		owner: Some(owner.into()),
		reply: None,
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

fn title(value: &str) -> String {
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

// Page boundaries can split a reply from its terminal event. The same turn
// identifier in another Assistant context must not qualify the current reply.
fn answer<'a>(
	pages: &'a [AgentTimelinePage],
	thread: &'a str,
	turn: &str,
	item: &str,
) -> Option<&'a str> {
	if item.is_empty() {
		return None;
	}

	let terminal = pages
		.iter()
		.rev()
		.filter(|page| page.thread_id == thread && page.turn_source(turn) == Some(thread))
		.find_map(|page| page.terminal_turns.get(turn));
	let completed = terminal.map_or_else(
		|| {
			crate::timeline::own_entries(pages, thread).rev().any(|entry| {
				matches!(entry,Entry::TurnBoundary {turn_id, completed:true,status,..}
				if turn == turn_id && status.as_deref().is_none_or(|s| s == "completed"))
			})
		},
		|state| state.status == "completed",
	);

	if !completed {
		return None;
	}

	crate::timeline::own_entries(pages, thread).rev().find_map(|entry| match entry {
		Entry::Item { turn_id, item_id, kind, phase, text, .. }
			if turn == turn_id
				&& item == item_id
				&& kind == "agentMessage"
				&& phase.as_deref() != Some("commentary")
				&& !text.trim().is_empty() =>
			Some(text.as_str()),
		_ => None,
	})
}

// Keep Work linked to an eligible Agent and its exact native thread. A plain
// conversation can still quote a finished reply into the user's local draft.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum FollowUp {
	Save,
	Quote,
}
impl FollowUp {
	pub(crate) fn label(self) -> &'static str {
		match self {
			Self::Save => "Save this reply as Work…",
			Self::Quote => "Quote this reply in draft",
		}
	}

	pub(crate) fn open(self, client: Client) {
		let Some((thread, turn, id)) = focused_reply(client) else { return };

		if follow_up(client) != Some(self) {
			return;
		}

		match self {
			Self::Save => selected(client, &thread, &turn, &id, ""),
			Self::Quote => {
				if let Some(text) = client
					.timeline
					.with_untracked(|pages| answer(pages, &thread, &turn, &id).map(str::to_owned))
				{
					client.quote_reply(&text);
				} else {
					client.chat_error("Reopen the completed reply to quote it.".into());
				}
			},
		}
	}
}

fn focused_reply(client: Client) -> Option<(String, String, String)> {
	if client.section.get() != Section::Chat
		|| !client.connected.get()
		|| client.browser.is_browsing()
		|| client.browser.reading()
	{
		return None;
	}

	let id = client.selected.get()?;
	let reply = nsh_core::prelude::use_context::<Outline>()?.reply()?;

	client.snapshot.with(|data| {
		let s = data.as_ref()?;
		let item = s.work_items.iter().find(|item| item.id == id)?;

		(!s.archived_work_ids.contains(&id) && item.codex_thread_id.as_ref() == Some(&reply.0))
			.then_some(reply)
	})
}

pub(crate) fn owns_thread(client: Client, thread: &str) -> bool {
	let Some(id) = client.selected.get() else { return false };
	client.snapshot.with(|data| {
		data.as_ref().is_some_and(|s| {
			!s.archived_work_ids.contains(&id)
				&& s.agents
					.iter()
					.any(|a| a.id == id && a.native_thread_id.as_deref() == Some(thread))
		})
	})
}

pub(crate) fn follow_up(client: Client) -> Option<FollowUp> {
	let (thread, _, _) = focused_reply(client)?;

	if owns_thread(client, &thread) {
		Some(FollowUp::Save)
	} else if !crate::composer::blocked(client) && !crate::composer::voice::active(client) {
		Some(FollowUp::Quote)
	} else {
		None
	}
}

fn capture(client: Client, thread: &str, turn: &str, item: &str, passage: &str) -> Option<Draft> {
	if client.section.get_untracked() != Section::Chat || !client.connected.get_untracked() {
		return None;
	}
	let owner = client.selected.get_untracked()?;
	let snapshot = client.snapshot.get_untracked()?;
	let agent = snapshot.agents.iter().find(|a| a.id == owner)?;

	if agent.native_thread_id.as_deref() != Some(thread)
		|| snapshot.archived_work_ids.contains(&owner)
	{
		return None;
	}
	let project = snapshot
		.projects
		.iter()
		.find(|p| p.agent_ids.contains(&owner) || p.lead_agent_id.as_ref() == Some(&owner));
	client.timeline.with_untracked(|pages| {
		let text = answer(pages, thread, turn, item)?;
		let id = crate::request_id();
		Some(Draft {
			id: id.clone(),
			request: None,
			profile: client.profile.get_untracked(),
			scope: project.map_or_else(
				|| WorkScope::Owner(owner.clone()),
				|p| WorkScope::Project(p.id.clone()),
			),
			owner: Some(owner),
			runtime: snapshot.runtime_source.clone(),
			method: None,
			preference: None,
			reply: Some(KeptResponse {
				id,
				project_id: project.map(|p| p.id.clone()),
				title: title(if passage.trim().is_empty() { text } else { passage }),
				criteria: String::new(),
				thread_id: thread.to_owned(),
				turn_id: turn.into(),
				item_id: item.into(),
				excerpt: KeptResponse::excerpt(text),
			}),
		})
	})
}

pub(crate) fn selected(client: Client, thread: &str, turn: &str, item: &str, passage: &str) {
	if let Some(source) = capture(client, thread, turn, item, passage) {
		client.work_draft.set(Some(source));
	} else {
		client.chat_error(
			"Open the completed response in its original conversation and try again.".into(),
		);
	}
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
			let id = snapshot.assistant.agent_id.as_ref()?;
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
		let name = if source.reply.is_some() { "Save response as Work" } else { "New Work" };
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
		if source.reply.is_none() && choices.is_empty() && !setup {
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
		let from_reply = source.reply.is_some();
		let method = signal(source.method.clone());
		let feedback = signal(None);
		let disabled = move || {
			!client.connected.get()
				|| client.busy.get()
				|| owner.with(Option::is_none)
				|| !valid(title, if from_reply { 120 } else { 16_384 })
				|| criteria.with(|s| {
					s.trim().len() > 16_384
						|| ((from_reply || method.with(Option::is_some)) && s.trim().is_empty())
				})
		};
		// Keep the project and owner visible when a long example or the keyboard
		// scrolls the fields. The save controls stay outside this scroll area too.
		let context = if source.reply.is_some() || setup {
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
		if let Some(reply) = &source.reply {
			fields = fields.child(body(&reply.excerpt).number_of_lines(3).selectable(true));
		} else if setup {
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
		let controls = if from_reply {
			controls.child(primary("Save Work", save(false)).disabled(disabled))
		} else {
			controls
				.child(action("Save Work", save(false)).disabled(disabled))
				.child(primary("Save and start", save(true)).disabled(disabled))
		};
		let content = view()
			.size_full()
			.p(px(18.))
			.gap(px(8.))
			.child(heading(name))
			.child(context)
			.child(request_fields(fields, from_reply, title, criteria, method))
			.child(save_hint(client, from_reply, title, criteria, feedback))
			.child(controls);

		Some(workspace::dialog(name, Dialog::Form, close, content))
	})
}

fn request_fields(
	fields: View,
	from_reply: bool,
	title: Signal<String>,
	criteria: Signal<String>,
	method: Signal<Option<RetainedMethod>>,
) -> impl IntoElement {
	let (label, goal) = if from_reply {
		("Title", search("Title", title))
	} else {
		("Goal", response("Goal", title))
	};
	let caption = move || {
		if from_reply || method.with(Option::is_some) {
			"Completion criteria"
		} else {
			"Completion criteria (optional)"
		}
	};
	crate::motion::scroll().flex_1().min_h(px(0.)).child(
		fields
			.child(heading(label))
			.child(goal.auto_focus(true))
			.child(dynamic(move || heading(caption())))
			.child(
				response(
					if from_reply {
						"What will you check?"
					} else {
						"Leave blank to check against your request."
					},
					criteria,
				)
				.label(caption),
			),
	)
}

fn save_hint(
	client: Client,
	from_reply: bool,
	title: Signal<String>,
	criteria: Signal<String>,
	feedback: Signal<Option<&'static str>>,
) -> impl IntoElement {
	let help = if from_reply {
		"Saves an excerpt and a link to the original response. This does not assign a task or start a new turn."
	} else {
		"Save and start sends the goal to the owner and uses account quota."
	};
	dynamic(move || {
		if !client.connected.get() {
			note("Reconnect before saving Work.")
		} else if from_reply && title.with(|s| s.trim().len() > 120) {
			note("Shorten the title to 120 bytes or less.")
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
	// Edit a copy so cancelling never changes the request, example or saved preference.
	fn fields(&self) -> (Signal<String>, Signal<String>) {
		let title = self
			.reply
			.as_ref()
			.map(|r| r.title.clone())
			.or_else(|| self.request.and_then(|v| v.try_get()))
			.unwrap_or_default();
		let criteria = self
			.preference
			.clone()
			.or_else(|| self.method.as_ref().map(|m| m.criterion.clone()))
			.unwrap_or_default();
		(signal(title), signal(criteria))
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
		let from_reply = self.reply.is_some();
		let from_method = self.method.is_some();
		if self.method.as_ref().is_some_and(|m| {
			m.owner_agent_id != agent || m.project_id.as_deref() != self.scope.project_id()
		}) {
			feedback.set(Some("Choose a method for this owner and project."));
			return;
		}
		let original = || {
			client.section.get_untracked() == Section::Chat
				&& client.selected.get_untracked().as_ref() == Some(&agent)
		};
		if (from_reply && (!original() || self.owner.as_ref() != Some(&agent)))
			|| (self.preference.is_some() && self.owner.as_ref() != Some(&agent))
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
		let criteria = if criteria.trim().is_empty() && !from_reply && !from_method {
			goal.clone()
		} else {
			criteria.trim().to_owned()
		};
		let request = self.request;
		let initial = request.and_then(|v| v.try_get());
		let dialog = client.work_draft.with_untracked(|v| v.is_some());
		let work = self.id;
		let command = if let Some(mut response) = self.reply {
			response.title = goal;
			response.criteria = criteria;
			WorkCommand::KeepResponse { response }
		} else {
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
			if dialog
				&& !client.work_draft.with_untracked(|v| v.as_ref().is_some_and(|d| d.id == work))
			{
				return;
			}
			match result {
				ActionResult::Accepted(_) => {
					if let Some(field) = request {
						if field.try_get() == initial {
							field.try_set(String::new());
						} else if !dialog {
							return;
						}
					}
					if dialog {
						client.work_draft.set(None);
					}
					if start {
						client.open(agent);
					} else if !from_reply {
						super::overview::created(client, work);
					} else if client.section.get_untracked() == Section::Chat
						&& client.selected.get_untracked().as_ref() == Some(&agent)
					{
						super::open_work(client, work);
					}
				},
				ActionResult::Rejected => {
					feedback.try_set(Some(if from_method {
						"Could not save Work. Check the original review or remove the method."
					} else {
						"Could not save Work. Refresh the workspace and try again."
					}));
				},
				ActionResult::Unknown => {
					feedback
						.try_set(Some("Save status is unknown. Check Work before trying again."));
				},
			}
		});
	}
}

#[cfg(test)]
mod tests {
	use super::{AgentTimelinePage, WorkScope, answer, eligible, preferred, title};
	use serde_json::{Value, json};

	#[test]
	fn planning_without_an_active_assistant_uses_a_draft_without_creating_an_owner() {
		for state in ["new", "missing", "archived", "active"] {
			crate::client::tests::run(|client| {
				let mut snapshot = crate::client::tests::snapshot(&[]);
				if state != "new" {
					snapshot.assistant.agent_id = Some("home".into());
				}
				if matches!(state, "archived" | "active") {
					snapshot.agents.push(decodex_protocol::work::Agent {
						id: "home".into(),
						name: "Assistant".into(),
						native_thread_id: None,
						assistant: true,
						managed_conversation_ids: vec![],
						scheduled_wakes: vec![],
					});
				}
				if state == "archived" {
					snapshot.archived_work_ids.insert("home".into());
				}
				client.connected.set(true);
				client.snapshot.set(Some(snapshot.into()));
				client.section.set(crate::Section::Work);
				super::plan_request(
					client,
					&WorkScope::All,
					"  Compare trains and hotels in Japan  ",
				);
				assert_eq!(client.section.get(), crate::Section::Chat);
				assert_eq!(client.selected.get().as_deref(), (state == "active").then_some("home"));
				assert!(client.draft.get().ends_with("Compare trains and hotels in Japan"));
				assert!(client.draft.get().contains("Wait for approval"));
				assert!(!client.busy.get());
				assert!(client.pending.get().is_none());
				assert!(client.work_draft.get().is_none());
				assert!(client.workspace_alert.get().is_none());
			});
		}
	}

	#[test]
	fn a_project_without_owners_keeps_its_scope_and_existing_chat_draft() {
		crate::client::tests::run(|client| {
			let mut snapshot = crate::client::tests::snapshot(&[]);
			snapshot.projects.push(decodex_protocol::ProjectDto {
				id: "travel".into(),
				name: "Travel".into(),
				directory: "/travel".into(),
				native_project_id: None,
				lead_agent_id: None,
				agent_ids: vec![],
			});
			client.connected.set(true);
			client.snapshot.set(Some(snapshot.into()));
			client.draft.set("Unrelated notes".into());
			client.section.set(crate::Section::Work);
			super::plan_request(client, &WorkScope::Project("removed".into()), "Budget");
			assert_eq!(client.section.get(), crate::Section::Work);
			assert_eq!(client.draft.get(), "Unrelated notes");
			let project = WorkScope::Project("travel".into());
			super::plan_request(client, &project, "Budget");
			assert_eq!(client.project.get().as_deref(), Some("travel"));
			assert!(client.draft.get().ends_with("Budget"));
			client.draft.set("Unsent travel dates".into());
			client.new_chat(None);
			assert_eq!(client.draft.get(), "Unrelated notes");
			super::plan_request(client, &project, "Hotels");
			assert_eq!(client.draft.get(), "Unsent travel dates");
			assert!(client.chat_alert.get().is_some());
			assert!(client.pending.get().is_none());
		});
	}

	#[test]
	fn new_goals_use_only_available_owners_in_the_original_scope() {
		let mut snapshot = crate::client::tests::snapshot(&[]);

		assert!(super::available(&snapshot, &WorkScope::All));
		assert!(!super::available(&snapshot, &WorkScope::Owner("ordinary-chat".into())));
		snapshot.assistant.agent_id = Some("home".into());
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

	fn page(thread: &str, entries: Value) -> AgentTimelinePage {
		serde_json::from_value(json!({"thread_id":thread,"weather":{},"entries":entries})).unwrap()
	}

	fn message(id: &str, phase: &str) -> Value {
		json!({"type":"item","kind":"agentMessage","item_id":id,"turn_id":"same","phase":phase,
               "text":id,"attachments":[],"truncated":false})
	}

	#[test]
	fn only_a_completed_public_answer_in_the_selected_context_can_be_saved() {
		let mut pages = vec![
			page(
				"parent",
				json!([
					{"position":1,"content":message("answer","final_answer")},
					{"position":2,"content":message("progress","commentary")},
					{"position":3,"content":message("foreign","final_answer")}
				]),
			),
			page(
				"parent",
				json!([{"position":4,"content":{"type":"turn_boundary","turn_id":"same","completed":true,"status":"completed"}}]),
			),
		];
		pages[0].source_threads.insert(3, "elsewhere".into());

		assert_eq!(answer(&pages, "parent", "same", "answer"), Some("answer"));
		assert_eq!(answer(&pages, "parent", "same", "foreign"), None);
		assert_eq!(answer(&pages, "parent", "same", "progress"), None);
		assert_eq!(answer(&pages, "elsewhere", "same", "answer"), None);
		assert_eq!(answer(&pages, "parent", "same", "missing"), None);
		assert_eq!(answer(&pages, "parent", "other", "answer"), None);
		pages[1].source_threads.insert(4, "elsewhere".into());

		assert_eq!(answer(&pages, "parent", "same", "answer"), None);
		pages[1] = serde_json::from_value(json!({"thread_id":"parent","weather":{},"entries":[],
            "terminal_turns":{"same":{"status":"interrupted"}}}))
		.unwrap();

		assert_eq!(answer(&pages, "parent", "same", "answer"), None);
		pages[1].terminal_turns.get_mut("same").unwrap().status = "completed".into();

		assert_eq!(answer(&pages, "parent", "same", "answer"), Some("answer"));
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
