//! Use the selected timeline and the title bar's existing observations. Only the
//! child lists of the other conversations need discovery while the dock is open.
use super::{
	Edge, Kind,
	stream::{Operation, OperationKind},
	wording,
};
use crate::{
	Client,
	islands::{Observations, Roster},
	settings,
};
use decodex_protocol::{
	AgentClient, AgentDispatchStateDto as Dispatch, AgentResourceDto, AgentResourcesResult,
	AgentSnapshotDto, AgentThreadMetrics, AgentTimelineContent as Content,
	AgentWorkStatusDto as Status, EntityId, NativeAgentDto,
};
use nsh_core::prelude::{Memo, computed, effect, signal, spawn, timer, use_context};
use std::{
	collections::{BTreeMap, BTreeSet, HashMap},
	rc::Rc,
	time::{Duration, Instant},
};

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Brief {
	pub(super) tokens: Option<u64>,
	pub(crate) breakdown: Option<decodex_protocol::AgentThreadTokenBreakdown>,
	pub(crate) citations: Vec<std::path::PathBuf>,
	pub(super) stats: Option<AgentThreadMetrics>,
	pub(crate) read_at: Option<Instant>,
	turn: String,
	task: String,
	operation: Option<Operation>,
	review: Option<decodex_protocol::AgentReviewActivity>,
	calls: Vec<std::sync::Arc<calls::Call>>,
}
mod calls;
pub(in crate::work) mod reviews;

pub(in crate::work) fn native_label(call: &decodex_protocol::AgentCollaborationDto) -> &str {
	calls::Call::kind(call).1
}

pub(in crate::work) fn native_source(call: &decodex_protocol::AgentCollaborationDto) -> String {
	let observer = &call.sender_thread_id;
	let others = call.receiver_thread_ids.join(", ");
	let participants = if calls::Call::kind(call).0 == Kind::Returned {
		format!("Completed by  {others}\nReported to  {observer}")
	} else {
		format!("Sender  {observer}\nRecipients  {others}")
	};
	format!("Event  {}\n{participants}", calls::Call::event(call))
}

impl Brief {
	// A fork can inherit entries from another owner. They remain readable in history,
	// but cannot establish the current Agent’s role, task or collaboration events.
	pub(crate) fn from_page(page: &decodex_protocol::AgentTimelinePage) -> Self {
		Self::read(
			crate::timeline::own_entries(std::slice::from_ref(page), &page.thread_id),
			|turn| {
				page.terminal_turns.get(turn).is_some_and(|state| state.status == "completed")
					&& page.turn_source(turn) == Some(page.thread_id.as_str())
			},
		)
	}

	fn read<'a>(
		entries: impl IntoIterator<Item = &'a Content>,
		completed: impl FnOnce(&str) -> bool,
	) -> Self {
		let mut brief = Self::default();
		let mut final_message = None;
		let mut answer = None;
		for entry in entries {
			match entry {
				Content::Item {
					turn_id,
					item_id,
					kind,
					phase,
					text,
					activity,
					collaboration,
					..
				} => {
					if let Some(call) = collaboration {
						brief.calls.push(calls::Call::new(turn_id, item_id, call));
					}
					if turn_id != &brief.turn {
						brief.turn.clone_from(turn_id);
						brief.operation = None;
						brief.review = None;
						answer = None;
						final_message = None;
					}
					if kind == "userMessage" {
						brief.task = wording::purpose(text);
					} else if let Some(a) = activity {
						if let Some(step) = &a.review
							&& a.turn_id == *turn_id
							&& a.item_id == *item_id
						{
							brief.review = Some(step.clone());
						}
						if !a.label.trim().is_empty() {
							brief.operation = Some(Operation {
								id: item_id.clone(),
								text: a.label.clone(),
								kind: OperationKind::Action,
							});
						}
					} else if kind == "agentMessage" && !text.trim().is_empty() {
						let message = Operation {
							id: item_id.clone(),
							text: wording::message(text),
							kind: OperationKind::Message,
						};
						if phase.as_deref() == Some("commentary") {
							brief.operation = Some(message);
						} else {
							answer = Some(message);
							final_message = Some(text);
						}
					}
				},
				Content::TurnBoundary { turn_id, completed: true, status, .. }
					if turn_id == &brief.turn && status.as_deref() == Some("completed") =>
				{
					if let Some(op) = &mut answer {
						op.kind = OperationKind::Result;
					}
				},
				_ => {},
			}
		}
		if let Some(mut answer) = answer {
			if completed(&brief.turn) {
				answer.kind = OperationKind::Result;
			}
			brief.operation = Some(answer);
			if let Some(text) = final_message {
				brief.citations = super::super::context::citations(text);
			}
		}
		brief
	}

	/// A completed native reply is useful even if the task is still open.
	pub(in crate::work) fn reply(&self) -> Option<&str> {
		self.operation
			.as_ref()
			.filter(|op| op.kind == OperationKind::Result)
			.map(|op| op.text.as_str())
	}

	fn has_question(&self) -> bool {
		self.operation.as_ref().is_some_and(|op| op.kind == OperationKind::Question)
	}

	pub(crate) fn metrics(&mut self, tokens: Option<u64>, stats: Option<AgentThreadMetrics>) {
		self.tokens = tokens;
		self.stats = stats;
	}
}

#[derive(Clone, PartialEq)]
pub(super) struct Row {
	pub key: String,
	pub work: String,
	pub workspace: Option<String>,
	pub thread: Option<String>,
	pub title: String,
	pub number: String,
	pub status: String,
	pub native: Option<NativeAgentDto>,
	pub task: String,
	pub scope: String,
	pub brief: Brief,
}
impl Row {
	pub fn color(&self) -> u32 {
		let palette = settings::palette();
		match self.status.as_str() {
			"Running" | "Starting" => palette.blue,
			"Needs you" | "Waiting" | "Paused" => palette.status_warning,
			"Failed" | "Stopped" => palette.status_error,
			"Marked complete" => palette.status_success,
			_ => palette.text_muted,
		}
	}

	pub fn operations(&self) -> &[Operation] {
		self.brief.operation.as_slice()
	}
}

#[derive(Clone, Default, PartialEq)]
pub(super) struct Source {
	pub rows: Vec<Row>,
	pub resources: BTreeMap<String, Vec<AgentResourceDto>>,
	pub edges: Vec<Edge>,
	pub projects: Vec<decodex_protocol::ProjectDto>,
}
fn status(dispatch: Dispatch, state: Status) -> &'static str {
	match dispatch {
		Dispatch::Running => "Running",
		Dispatch::Dispatching => "Starting",
		Dispatch::Unknown => "Needs you",
		Dispatch::Idle => match state {
			Status::Resolved => "Marked complete",
			Status::UserDecision => "Needs you",
			Status::Wait => "Waiting",
			_ => "Idle",
		},
	}
}

fn project(
	snapshot: &AgentSnapshotDto,
	children: &BTreeMap<String, Vec<NativeAgentDto>>,
	briefs: &HashMap<String, Brief>,
) -> Source {
	let mut rows = Vec::new();
	let mut edges = Vec::new();
	let mut seen: BTreeSet<_> =
		snapshot.work_items.iter().filter_map(|w| w.codex_thread_id.clone()).collect();
	let slot = |key: &str| {
		snapshot.agent_slots.get(key).map_or_else(|| "—".to_string(), |slot| format!("A{slot}"))
	};
	let mut owner = BTreeMap::new();
	for agent in snapshot.agents.iter() {
		for id in &agent.managed_conversation_ids {
			owner.insert(id, &agent.id);
		}
	}
	for w in &snapshot.work_items {
		if snapshot.archived_work_ids.contains(&w.id) {
			continue;
		}
		let workspace = snapshot
			.projects
			.iter()
			.find(|p| p.agent_ids.contains(&w.id) || p.lead_agent_id.as_ref() == Some(&w.id))
			.map(|p| p.id.clone());
		let thread = w.codex_thread_id.as_deref().unwrap_or(&w.id);
		let mut brief = briefs.get(thread).cloned().unwrap_or_default();
		if w.active_turn_id.as_ref().is_some_and(|turn| turn != &brief.turn) {
			if !brief.has_question() {
				brief.operation = None;
			}
			brief.review = None;
			brief.turn = w.active_turn_id.clone().unwrap_or_default();
		}
		let scope = format!("{thread}:{}", brief.turn);
		let number = slot(&w.id);
		let title = super::super::actor_title(snapshot, w).to_owned();
		let purpose = snapshot
			.assignment_previews
			.get(thread)
			.map(|t| wording::purpose(t))
			.or_else(|| {
				(w.parent_goal_id.is_some() && !brief.task.is_empty()).then(|| brief.task.clone())
			})
			.unwrap_or_else(|| wording::purpose(&w.title));
		let task = if purpose == number || purpose == title && w.parent_goal_id.is_some() {
			String::new()
		} else {
			purpose
		};
		let state = match crate::islands::progress::task_state(snapshot, w) {
			Some((_, "Waiting on work" | "Scheduled check")) => "Waiting",
			Some((_, "Not running")) if brief.reply().is_some() => "Reply received",
			Some((_, "Not running")) | None => status(w.dispatch_state, w.status),
			Some((_, label)) => label,
		};
		rows.push(Row {
			key: w.id.clone(),
			work: w.id.clone(),
			workspace: workspace.clone(),
			thread: w.codex_thread_id.clone(),
			title,
			number,
			status: state.into(),
			native: None,
			task,
			scope,
			brief,
		});
		if !snapshot.agents.iter().any(|a| a.id == w.id)
			&& let Some(parent) = owner.get(&w.id).copied().or(w.parent_goal_id.as_ref())
		{
			let title = if owner.contains_key(&w.id) { "Responsible Agent" } else { "Owner" };
			edges.push(Edge::new(parent, &w.id, Kind::Assigned, title, &w.title));
		}
		for child in children.get(&w.id).into_iter().flatten() {
			if !seen.insert(child.thread_id.clone()) {
				continue;
			}
			let id = child.display_slot_key(&w.id);
			let brief = briefs.get(&child.thread_id).cloned().unwrap_or_default();
			let state = match child.status.as_str() {
				"running" | "active" | "inProgress" => "Running",
				"waitingOnApproval" | "waitingOnUserInput" => "Needs you",
				"failed" | "error" => "Failed",
				"stopped" | "cancelled" | "interrupted" => "Stopped",
				"waiting" | "pendingInit" => "Waiting",
				"completed" => "Marked complete",
				_ => "Idle",
			};
			rows.push(Row {
				number: slot(&id),
				scope: format!("{}:{}", child.thread_id, brief.turn),
				key: id,
				work: w.id.clone(),
				workspace: workspace.clone(),
				thread: Some(child.thread_id.clone()),
				title: child.title.clone(),
				status: state.into(),
				task: wording::purpose(&child.task),
				native: Some(child.clone()),
				brief,
			});
		}
	}
	reviews::annotate(&mut rows, briefs, children);
	connect(snapshot, &rows, &mut edges);
	Source { rows, edges, projects: snapshot.projects.clone(), resources: BTreeMap::new() }
}

fn connect(snapshot: &AgentSnapshotDto, rows: &[Row], edges: &mut Vec<Edge>) {
	let keys: BTreeSet<_> = rows.iter().map(|r| &r.key).collect();
	let threads: BTreeMap<_, _> =
		rows.iter().filter_map(|r| Some((r.thread.as_ref()?, &r.key))).collect();
	calls::connect(rows, edges);
	for row in rows {
		if let Some(child) = &row.native
			&& let Some(from) = threads.get(&child.parent_thread_id)
			&& !edges.iter().any(|e| e.kind == Kind::Spawned && &e.from == *from && e.to == row.key)
		{
			edges.push(Edge::new(
				from,
				&row.key,
				Kind::Spawned,
				"Started agent",
				&format!(
					"{} ({})\n{}",
					child.title,
					child.status,
					super::super::graph::child_detail(child)
				),
			));
		}
	}
	for e in &snapshot.context_references {
		if threads.get(&e.source_thread_id).is_some_and(|k| *k == &e.source_work_id) {
			let label =
				if e.delivery_turn_id.is_some() { "Shared context" } else { "Context queued" };
			let turn = e.delivery_turn_id.as_deref().unwrap_or("Not delivered");
			let mut edge = Edge::new(
				&e.source_work_id,
				&e.recipient_work_id,
				Kind::Context,
				label,
				&format!(
					"Source thread  {}\nInput receipt  {}\nReceiving turn  {turn}\n\nRead status and content version are unknown.",
					e.source_thread_id, e.event_id
				),
			);
			edge.id =
				format!("context:{}:{}:{}", e.event_id, e.recipient_work_id, e.source_thread_id);
			edges.push(edge);
		}
	}
	for e in &snapshot.dependencies {
		let complete = snapshot
			.work_items
			.iter()
			.find(|w| w.id == e.depends_on_id)
			.is_some_and(|item| super::super::graph::ready(item.dispatch_state, item.status));
		let source = snapshot.agent_slots.get(&e.depends_on_id);
		let target = snapshot.agent_slots.get(&e.work_item_id);
		let detail = match (complete, source, target) {
			(true, Some(a), _) => format!("A{a} has finished."),
			(true, None, _) => "The prerequisite is complete.".to_owned(),
			(false, Some(a), Some(b)) => format!("A{a} must finish before A{b} can start."),
			(false, _, _) => "The prerequisite must finish before this task can start.".to_owned(),
		};
		// A blocked prerequisite is not a running Codex call.
		edges.push(Edge::new(
			&e.depends_on_id,
			&e.work_item_id,
			Kind::Dependency { pending: !complete },
			"Dependency",
			&detail,
		));
	}
	let spawned: BTreeSet<_> = edges
		.iter()
		.filter(|e| e.kind == Kind::Spawned)
		.map(|e| (e.from.clone(), e.to.clone()))
		.collect();
	let mut ids = BTreeSet::new();
	edges.retain(|e| {
		e.from != e.to
			&& keys.contains(&e.from)
			&& keys.contains(&e.to)
			&& (e.kind != Kind::Assigned || !spawned.contains(&(e.from.clone(), e.to.clone())))
			&& ids.insert(e.id.clone())
	});
}

impl Edge {
	fn new(from: &str, to: &str, kind: Kind, label: &str, detail: &str) -> Self {
		Self {
			id: format!("{from}:{label}:{to}"),
			from: from.into(),
			to: to.into(),
			kind,
			color: kind.color(),
			in_progress: false,
			label: label.into(),
			detail: detail.into(),
			source: None,
		}
	}
}

#[derive(Clone, PartialEq)]
struct Discovery {
	thread: String,
	stamp: i64,
	agents: Vec<NativeAgentDto>,
	resources: Vec<AgentResourceDto>,
}

fn discover(
	client: Client,
	has_roster: bool,
) -> nsh_core::prelude::Signal<BTreeMap<String, Discovery>> {
	let session = super::super::source(client);
	let discovered = signal(BTreeMap::<String, Discovery>::new());
	effect(move || {
		session.get();
		discovered.set(BTreeMap::new());
	});
	let bound = computed(move || {
		if !client.visible.get() {
			return None;
		}
		let snapshot = client.snapshot.get()?;
		let owners = snapshot
			.work_items
			.iter()
			.filter_map(|w| {
				if snapshot.archived_work_ids.contains(&w.id) {
					return None;
				}
				Some((
					w.id.clone(),
					w.codex_thread_id.clone()?,
					w.active_turn_id.clone(),
					w.updated_at_micros,
				))
			})
			.collect::<Vec<_>>();
		Some((session.get()?, owners))
	});
	effect(move || {
		let Some(((profile, _), owners)) = bound.get() else {
			discovered.set(BTreeMap::new());
			return;
		};
		discovered.update(|map| {
			map.retain(|id, data| {
				owners.iter().any(|(work, thread, _, _)| work == id && thread == &data.thread)
			});
		});
		// A new service snapshot invalidates the affected owner only. While
		// a turn runs, read its native children on a bounded cadence.
		spawn(async move {
			let mut initial = true;
			loop {
				let mut updates = Vec::new();
				for (owner, thread, turn, stamp) in &owners {
					let cached = discovered.with_untracked(|map| map.get(owner).cloned());
					let changed = cached.as_ref().is_none_or(|v| v.stamp != *stamp);
					if !changed && (turn.is_none() || initial) {
						continue;
					}
					let Ok(work) = EntityId::new(owner) else { continue };
					let read_agents =
						!has_roster || client.selected.get_untracked().as_ref() != Some(owner);
					let profile = profile.clone();
					let Ok((agents, resources)) = crate::background(async move {
						let agents = if read_agents {
							super::super::native_descendants(profile.clone(), work.clone())
								.await
								.ok()
								.map(|(agents, _)| agents)
						} else {
							None
						};
						let resources = if changed {
							match AgentClient::new(profile).resources(work).await {
								Ok(AgentResourcesResult::Available { resources }) =>
									Some(resources),
								_ => None,
							}
						} else {
							None
						};
						(agents, resources)
					})
					.await
					else {
						continue;
					};
					let mut data = cached.unwrap_or_else(|| Discovery {
						thread: thread.clone(),
						stamp: *stamp,
						agents: Vec::new(),
						resources: Vec::new(),
					});
					data.stamp = *stamp;
					if let Some(agents) = agents {
						data.agents = agents;
					}
					if let Some(resources) = resources {
						data.resources = resources;
					}
					updates.push((owner.clone(), data));
					if updates.len() == 4 {
						discovered.update(|map| map.extend(std::mem::take(&mut updates)));
						timer(Duration::from_millis(110)).await;
					}
				}
				if !updates.is_empty() {
					discovered.update(|map| map.extend(updates));
				}
				if !owners.iter().any(|(_, _, active, _)| active.is_some()) {
					break;
				}
				initial = false;
				timer(Duration::from_secs(10)).await;
			}
		});
	});
	discovered
}

fn has_request(client: Client, id: &str) -> bool {
	client.request.with(|r| {
		r.as_ref().is_some_and(|(_, req)| {
			matches!(req.as_ref(),
			decodex_protocol::AgentRequestResult::Available{work_id,..} if work_id==id)
		})
	})
}

pub(super) fn observe(client: Client) -> Memo<Rc<Source>> {
	let observations = use_context::<Observations>();
	let roster = use_context::<Roster>();
	let discovered = discover(client, roster.is_some());
	computed(move || {
		let Some(snapshot) = client.snapshot.get() else {
			return Rc::default();
		};
		let mut children: BTreeMap<_, _> = discovered.with(|source| {
			source.iter().map(|(id, data)| (id.clone(), data.agents.clone())).collect()
		});
		if let Some(current) = roster.and_then(|r| r.0.get()) {
			children.insert(current.owner, current.agents);
		}
		let mut briefs = observations.map(|o| o.0.get()).unwrap_or_default();
		if let Some(selected) = client.selected.get()
			&& let Some(work) = snapshot.work_items.iter().find(|w| w.id == selected)
			&& let Some(thread) = &work.codex_thread_id
		{
			let brief = briefs.entry(thread.clone()).or_default();
			if has_request(client, &selected) {
				brief.operation = Some(Operation {
					id: "question".into(),
					text: "Input needed".into(),
					kind: OperationKind::Question,
				});
			}
		}
		let mut source = project(&snapshot, &children, &briefs);
		source.resources = discovered.with(|saved| {
			saved
				.iter()
				.filter(|(_, d)| !d.resources.is_empty())
				.map(|(id, d)| (id.clone(), d.resources.clone()))
				.collect()
		});
		Rc::new(source)
	})
}

#[cfg(test)]
mod tests {
	use super::*;
	use decodex_protocol::{AgentDependencyDto, AgentWorkItemDto, AgentWorkKindDto};

	pub(super) fn snapshot() -> AgentSnapshotDto {
		let work_items = ["owner", "source", "result", "finished", "other"]
			.into_iter()
			.map(|id| AgentWorkItemDto {
				id: id.to_owned(),
				parent_goal_id: (!matches!(id, "owner" | "other")).then(|| "owner".into()),
				kind: AgentWorkKindDto::Task,
				title: id.to_owned(),
				codex_thread_id: None,
				active_turn_id: None,
				dispatch_state: Dispatch::Idle,
				status: if matches!(id, "source" | "finished") {
					Status::Resolved
				} else {
					Status::Open
				},
				next_check_at_micros: None,
				created_at_micros: 0,
				updated_at_micros: 0,
			})
			.collect();
		AgentSnapshotDto {
			assistant: Default::default(),
			agents: Default::default(),
			guardian: Default::default(),
			work_status: Default::default(),
			archived_work_ids: Default::default(),
			side_chat_sources: Default::default(),
			agent_slots: Default::default(),
			conversation_titles: Default::default(),
			assignment_previews: Default::default(),
			context_references: vec![],
			connection_initializing: false,
			runtime_source: None,
			projects: vec![],
			work_items,
			dependencies: vec![edge("source", "result")],
			pending_events: vec![],
		}
	}
	fn edge(from: &str, to: &str) -> AgentDependencyDto {
		AgentDependencyDto { depends_on_id: from.into(), work_item_id: to.into() }
	}

	#[test]
	fn a_native_child_keeps_distinct_calls_replies_and_its_own_configuration() {
		use decodex_protocol::{AgentCollaborationDto, AgentCollaborationResultDto};
		let mut s = snapshot();
		s.work_items[0].codex_thread_id = Some("main".into());
		let child = NativeAgentDto {
			thread_id: "worker".into(),
			parent_thread_id: "main".into(),
			title: "Check sample".into(),
			task: "Verify counts.".into(),
			status: "idle".into(),
			model: Some("saved model".into()),
			reasoning_effort: None,
		};
		let call = |item: &str, tool: &str, prompt: &str| Content::Item {
			item_id: item.into(),
			turn_id: "turn".into(),
			kind: "subAgentActivity".into(),
			phase: None,
			text: String::new(),
			truncated: false,
			activity: None,
			attachments: Vec::new(),
			collaboration: Some(AgentCollaborationDto {
				sender_thread_id: "main".into(),
				receiver_thread_ids: vec!["worker".into()],
				tool: tool.into(),
				status: "completed".into(),
				prompt: prompt.into(),
				model: tool.ends_with("started").then(|| "creation model".into()),
				reasoning_effort: None,
				results: if tool == "wait" {
					vec![AgentCollaborationResultDto {
						thread_id: "worker".into(),
						status: "completed".into(),
						message: "Observed reply".into(),
					}]
				} else {
					vec![]
				},
			}),
		};
		let items = [
			call("one", "subAgentActivity/started", ""),
			call("two", "sendMessage", "Check numerator"),
			call("three", "sendMessage", "Check denominator"),
			call("three", "sendMessage", "Check denominator"),
			call("four", "wait", ""),
			call("five", "subAgentActivity/completed", ""),
			call("six", "subAgentActivity/interrupted", ""),
			call("seven", "subAgentActivity/interacted", ""),
		];
		let data = project(
			&s,
			&BTreeMap::from([("owner".into(), vec![child])]),
			&HashMap::from([("main".into(), Brief::read(&items, |_| false))]),
		);
		let edges: Vec<_> = data
			.edges
			.iter()
			.filter(|e| e.from.starts_with("native:") || e.to.starts_with("native:"))
			.collect();
		assert_eq!(edges.len(), 8);
		let Content::Item { collaboration: Some(completed), .. } =
			call("five", "subAgentActivity/completed", "")
		else {
			unreachable!()
		};
		let source = super::native_source(&completed);
		assert!(source.contains("Completed by  worker") && source.contains("Reported to  main"));
		assert!(!source.contains("Sender") && !source.contains("(completed)"));
		let spawn = edges.iter().find(|e| e.kind == Kind::Spawned).unwrap();
		assert_eq!(spawn.label, "Started agent");
		assert!(!spawn.detail.contains("subAgentActivity"));
		let source = &spawn.source.as_deref().unwrap().text;
		assert!(source.contains("subAgentActivity/started") && source.contains("one"));
		let messages: Vec<_> = edges.iter().filter(|e| e.kind == Kind::Message).collect();
		assert_eq!(messages[0].detail, "Check numerator");
		assert_eq!(messages[1].detail, "Check denominator");
		assert!(messages[0].source != messages[1].source);
		let latest =
			edges.iter().filter_map(|e| e.source.as_ref()?.latest.as_ref()).collect::<Vec<_>>();
		assert_eq!(latest.len(), 1);
		assert_eq!(latest[0].work, "owner");
		let (thread, turn, item) = &latest[0].source;
		assert_eq!((thread.as_str(), turn.as_str(), item.as_str()), ("main", "turn", "five"));
		for part in ["saved model", "creation model", "Verify counts.", "unknown"] {
			assert!(spawn.detail.contains(part), "{}", spawn.detail);
		}
		assert_eq!(messages.len(), 3);
		assert_eq!(messages[2].label, "Sent a message");
		assert!(messages[2].detail.contains("did not include the message text"));
		assert!(edges.iter().any(|e| e.kind == Kind::Control && e.label == "Interrupted"));
		let returned: Vec<_> = edges.iter().filter(|e| e.kind == Kind::Returned).collect();
		assert_eq!(returned.len(), 2);
		assert!(returned.iter().all(|e| e.to == "owner"));
		assert!(returned.iter().any(|e| e.detail.contains("Observed reply")));
	}

	#[test]
	fn relationships_keep_prerequisites_distinct_from_ownership_and_survive_cycles() {
		let mut data = snapshot();
		let make = |s: &AgentSnapshotDto| project(s, &BTreeMap::new(), &HashMap::new());
		data.agent_slots.insert("source".into(), 4);
		data.agent_slots.insert("result".into(), 5);
		let first = make(&data);
		assert_eq!(first.rows.len(), 5);
		assert!(first.edges.iter().any(|e| matches!(e.kind, Kind::Dependency { pending: false })
			&& e.from == "source"
			&& e.to == "result"
			&& !e.in_progress));
		assert!(
			first
				.edges
				.iter()
				.any(|e| e.kind == Kind::Assigned && e.from == "owner" && e.to == "result")
		);
		data.work_items[1].dispatch_state = Dispatch::Unknown;
		data.dependencies.push(edge("result", "source"));
		let cycle = make(&data);
		assert!(cycle.edges.iter().any(|e| matches!(e.kind, Kind::Dependency { pending: true })
			&& e.from == "source"
			&& !e.in_progress
			&& e.detail.contains("must finish")));
		assert!(cycle.edges.iter().any(|e| matches!(e.kind, Kind::Dependency { pending: true })
			&& e.from == "source"
			&& e.detail == "A4 must finish before A5 can start."));
		assert_eq!(cycle.edges.iter().filter(|e| e.kind.dependency()).count(), 2);
		data.archived_work_ids.insert("source".into());
		let archived = make(&data);
		assert!(archived.edges.iter().all(|e| e.from != "source" && e.to != "source"));
	}
}
