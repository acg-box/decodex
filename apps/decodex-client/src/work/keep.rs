//! Keep a selected native response without creating a new conversation or starting another turn.
use super::{action, actions, body, heading, note, rows, search};
use crate::{Client, Section, client::ActionResult, workspace};
use decodex_protocol::{
	AgentActionDto, AgentTimelineContent as Entry, AgentTimelinePage, EntityId,
	work::{KeptResponse, WorkCommand},
};
use nsh_core::prelude::{
	Element, IntoElement, ParentElement, Signal, Styled, dynamic, px, signal, view,
};
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Capture {
	owner: EntityId,
	runtime: Option<EntityId>,
	project: Option<String>,
	response: KeptResponse,
}

fn title(value: &str) -> String {
	let first = value.trim().lines().next().unwrap_or("").trim_start_matches(['#', ' ', '*', '>']);
	let mut end = first.len().min(120);
	while !first.is_char_boundary(end) {
		end -= 1;
	}
	first[..end].trim().to_owned()
}

// Page boundaries can split a reply from its terminal event. The same turn
// identifier in another Assistant context must not qualify the current reply.
fn answer<'a>(
	pages: &'a [AgentTimelinePage],
	thread: &str,
	requested: Option<(&str, &str)>,
) -> Option<(&'a str, &'a str, &'a str)> {
	let mut closed = HashSet::new();
	for page in pages {
		if page.thread_id == thread {
			closed.extend(
				page.terminal_turns
					.iter()
					.filter(|(id, v)| {
						v.status == "completed" && page.turn_source(id) == Some(thread)
					})
					.map(|(turn, _)| turn.as_str()),
			);
		}
		for entry in &page.entries {
			if page.source_threads.get(&entry.position).unwrap_or(&page.thread_id) == thread
				&& let Entry::TurnBoundary { turn_id, completed: true, status, .. } = &entry.content
				&& status.as_deref().is_none_or(|s| s == "completed")
			{
				closed.insert(turn_id.as_str());
			}
		}
	}
	for page in pages.iter().rev() {
		for entry in page.entries.iter().rev() {
			if let Entry::Item { turn_id, item_id, kind, phase, text, .. } = &entry.content
				&& kind == "agentMessage"
				&& phase.as_deref() != Some("commentary")
				&& !text.trim().is_empty()
				&& !item_id.is_empty()
				&& closed.contains(turn_id.as_str())
				&& page.source_threads.get(&entry.position).unwrap_or(&page.thread_id) == thread
				&& requested.is_none_or(|(turn, item)| turn == turn_id && item == item_id)
			{
				return Some((turn_id, item_id, text));
			}
		}
	}
	None
}

pub(crate) fn capture(
	client: Client,
	exact: Option<(&str, &str, &str)>,
	passage: &str,
) -> Option<Capture> {
	if client.section.get_untracked() != Section::Chat || !client.connected.get_untracked() {
		return None;
	}
	let owner = client.selected.get_untracked()?;
	let snapshot = client.snapshot.get_untracked()?;
	let agent = snapshot.agents.iter().find(|a| a.id == owner)?;
	let thread = agent.native_thread_id.as_deref()?;
	if exact.is_some_and(|(id, _, _)| id != thread) {
		return None;
	}
	let project = snapshot.projects.iter().find(|p| p.agent_ids.contains(&owner));
	client.timeline.with_untracked(|pages| {
		let (turn, item, text) = answer(pages, thread, exact.map(|(_, turn, item)| (turn, item)))?;
		Some(Capture {
			owner: EntityId::new(owner).ok()?,
			runtime: snapshot.runtime_source.clone(),
			project: project.map(|p| p.name.clone()),
			response: KeptResponse {
				id: crate::request_id(),
				project_id: project.map(|p| p.id.clone()),
				title: title(if passage.trim().is_empty() { text } else { passage }),
				criteria: String::new(),
				thread_id: thread.to_owned(),
				turn_id: turn.into(),
				item_id: item.into(),
				excerpt: KeptResponse::excerpt(text),
			},
		})
	})
}

pub(crate) fn selected(client: Client, thread: &str, turn: &str, item: &str, passage: &str) {
	if let Some(source) = capture(client, Some((thread, turn, item)), passage) {
		client.keep_response.set(Some(source));
	} else {
		client.error(
			"Open the completed response in its original conversation and try again.".into(),
		);
	}
}

pub(crate) fn dialog(client: Client) -> impl IntoElement {
	dynamic(move || {
		let source = client.keep_response.get()?;
		let close = move || client.keep_response.set(None);
		let title = signal(source.response.title.clone());
		let criteria = signal(String::new());
		let feedback = signal(None);
		let disabled = move || {
			!client.connected.get()
				|| client.busy.get()
				|| !valid(title, 120)
				|| !valid(criteria, 16_384)
		};
		let subtitle = source
			.project
			.clone()
			.map_or_else(|| "Current conversation".into(), |project| format!("Project: {project}"));
		let content = view()
			.size_full()
			.p(px(18.))
			.gap(px(10.))
			.child(heading("Save response as Work"))
			.child(rows(
				view()
					.gap(px(8.))
					.child(note(subtitle))
					.child(body(&source.response.excerpt).number_of_lines(3).selectable(true))
					.child(heading("Goal"))
					.child(search("Goal", title).auto_focus(true))
					.child(heading("Completion criteria"))
					.child(search("What will you check?", criteria))
					.child(dynamic(move || {
						if !client.connected.get() {
							note("Reconnect before saving this response.")
						} else if title.with(|s| s.trim().len() > 120) {
							note("Shorten the goal to fit the Work title.")
						} else if criteria.with(|s| s.trim().len() > 16_384) {
							note("Shorten the completion criteria to 16 KiB or less.")
						} else {
							note(feedback.get().unwrap_or(
								"Saves an excerpt and a link to the original response. This does not assign a task or start a new turn.",
							))
						}
					})),
			))
			.child(
				actions().child(action("Cancel", close)).child(
					action("Save Work", move || {
						if disabled() {
							return;
						}
						feedback.set(None);
						source.clone().save(
							client,
							title.get_untracked(),
							criteria.get_untracked(),
							feedback,
						)
					})
					.disabled(disabled),
				),
			);
		Some(workspace::dialog("Save response as Work", workspace::Dialog::Palette, close, content))
	})
}

fn valid(field: Signal<String>, limit: usize) -> bool {
	field.with(|s| !s.trim().is_empty() && s.trim().len() <= limit)
}

impl Capture {
	fn save(
		mut self,
		client: Client,
		title: String,
		criteria: String,
		feedback: Signal<Option<&'static str>>,
	) {
		self.response.title = title.trim().into();
		self.response.criteria = criteria.trim().into();
		let work = self.response.id.clone();
		let agent = self.owner.as_str().to_owned();
		if client.section.get_untracked() != Section::Chat
			|| client.selected.get_untracked().as_ref() != Some(&agent)
			|| !client
				.snapshot
				.with_untracked(|s| s.as_ref().is_some_and(|s| s.runtime_source == self.runtime))
		{
			feedback.set(Some("Return to the original conversation before saving."));
			return;
		}
		client.track(
			AgentActionDto::ManageWork {
				agent_id: self.owner,
				command: WorkCommand::KeepResponse { response: self.response },
			},
			move |result| {
				if !client
					.keep_response
					.with_untracked(|c| c.as_ref().is_some_and(|c| c.response.id == work))
				{
					return;
				}
				match result {
					ActionResult::Accepted(_) => {
						client.keep_response.set(None);
						if client.section.get_untracked() == Section::Chat
							&& client.selected.get_untracked().as_ref() == Some(&agent)
						{
							super::open_work(client, work);
						}
					},
					ActionResult::Rejected => {
						feedback.try_set(Some(
							"Could not save this response. Refresh the chat and try again.",
						));
					},
					ActionResult::Unknown => {
						feedback.try_set(Some(
							"Save status is unknown. Check Work before trying again.",
						));
					},
				}
			},
		);
	}
}

#[cfg(test)]
mod tests {
	use super::{AgentTimelinePage, answer, title};
	use serde_json::{Value, json};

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
		assert_eq!(answer(&pages, "parent", None), Some(("same", "answer", "answer")));
		assert_eq!(answer(&pages, "parent", Some(("same", "foreign"))), None);
		assert_eq!(answer(&pages, "parent", Some(("same", "progress"))), None);
		assert_eq!(answer(&pages, "elsewhere", None), None);
		pages[1].source_threads.insert(4, "elsewhere".into());
		assert_eq!(answer(&pages, "parent", None), None);
		pages[1] = serde_json::from_value(json!({"thread_id":"parent","weather":{},"entries":[],
            "terminal_turns":{"same":{"status":"interrupted"}}}))
		.unwrap();
		assert_eq!(answer(&pages, "parent", None), None);
		pages[1].terminal_turns.get_mut("same").unwrap().status = "completed".into();
		assert_eq!(
			answer(&pages, "parent", Some(("same", "answer"))),
			Some(("same", "answer", "answer"))
		);
	}

	#[test]
	fn a_default_title_stops_at_a_character_boundary_and_omits_markdown_heading_syntax() {
		let text = format!("  # A{}\nmore", "站".repeat(42));
		assert_eq!(title(&text), format!("A{}", "站".repeat(39)));
	}
}
