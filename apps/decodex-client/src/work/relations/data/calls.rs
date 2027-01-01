//! Preserve each native observation. The canvas combines routes for a pair of
//! agents. It must still be possible to inspect the separate calls and replies.
use std::{collections::BTreeMap, rc::Rc, sync::Arc};

use crate::work::{
	graph::{self, EventSource, LatestReply},
	relations::data::{Edge, Kind, Row},
};
use decodex_protocol::AgentCollaborationDto;

#[derive(Debug, PartialEq)]
pub(super) struct Call {
	turn: String,
	item: String,
	record: AgentCollaborationDto,
}
impl Call {
	pub(super) fn new(turn: &str, item: &str, record: &AgentCollaborationDto) -> Arc<Self> {
		Arc::new(Self { turn: turn.into(), item: item.into(), record: record.clone() })
	}

	pub(super) fn event(record: &AgentCollaborationDto) -> String {
		if record.tool.strip_prefix("subAgentActivity/") == Some(record.status.as_str()) {
			record.tool.clone()
		} else {
			format!("{} ({})", record.tool, record.status)
		}
	}

	pub(super) fn kind(record: &AgentCollaborationDto) -> (Kind, &str) {
		let tool = record.tool.as_str();
		let (kind, label) = match tool {
			"subAgentActivity/started" | "spawnAgent" => (Kind::Spawned, "Started agent"),
			"subAgentActivity/interacted" => (Kind::Message, "Sent a message"),
			"subAgentActivity/completed" => (Kind::Returned, "Turn completed"),
			"subAgentActivity/interrupted" => (Kind::Control, "Interrupted"),
			"sendInput" | "sendMessage" | "followupTask" => (Kind::Message, "Sent input"),
			"wait" => (Kind::Wait, "Waited"),
			"resumeAgent" => (Kind::Control, "Resume"),
			"closeAgent" => (Kind::Control, "Close"),
			"interruptAgent" => (Kind::Control, "Interrupt"),
			_ => (Kind::Control, tool),
		};

		(
			kind,
			match record.status.as_str() {
				"failed" => "Call failed",
				"running" | "inProgress" => match kind {
					Kind::Wait => "Waiting",
					Kind::Spawned => "Starting agent",
					Kind::Message => "Sending input",
					_ => "In progress",
				},
				"interrupted" if kind != Kind::Control => "Call interrupted",
				_ => label,
			},
		)
	}

	fn detail(&self, kind: Kind, target: &Row) -> String {
		let c = &self.record;
		let mut parts = Vec::new();

		if kind == Kind::Spawned
			&& let Some(child) = &target.native
			&& child.parent_thread_id == c.sender_thread_id
		{
			parts.push(graph::child_detail(child));
		}

		if let Some(settings) = graph::creation_label(c) {
			parts.push(settings);
		}

		parts.extend(graph::message_note(c).map(str::to_owned));

		if !c.prompt.is_empty() && !parts.iter().any(|s| s.ends_with(&c.prompt)) {
			parts.push(c.prompt.clone());
		}

		parts.join("\n\n")
	}
}

pub(super) fn connect(rows: &[Row], edges: &mut Vec<Edge>) {
	let threads: BTreeMap<_, _> =
		rows.iter().filter_map(|r| Some((r.thread.as_ref()?, r))).collect();

	for call in rows.iter().flat_map(|r| &r.brief.calls) {
		let c = &call.record;
		let Some(sender) = threads.get(&c.sender_thread_id) else { continue };
		let (kind, label) = Call::kind(c);

		for receiver in &c.receiver_thread_ids {
			let Some(child) = threads.get(receiver) else { continue };
			let key = serde_json::json!([c.sender_thread_id, call.turn, call.item, receiver]);
			// A completion event is observed in the parent's thread. The result
			// travels from the child back to the parent.
			let (from, to) = if kind == Kind::Returned { (child, sender) } else { (sender, child) };
			let mut edge = Edge::new(&from.key, &to.key, kind, label, &call.detail(kind, child));

			edge.id = format!("call:{key}");

			let source = format!(
				"Event  {}\nTurn  {}\nSource item  {}",
				Call::event(c),
				call.turn,
				call.item
			);
			let latest = if sender.native.is_none()
				&& child.native.as_ref().is_some_and(|a| a.parent_thread_id == c.sender_thread_id)
			{
				LatestReply::for_event(&sender.work, &call.turn, &call.item, c)
			} else {
				None
			};

			edge.source = Some(Rc::new(EventSource { text: source.clone(), latest }));
			edge.in_progress = matches!(c.status.as_str(), "running" | "inProgress");

			edges.push(edge);

			if let Some(result) = c
				.results
				.iter()
				.find(|result| &result.thread_id == receiver && !result.message.is_empty())
			{
				let label =
					if result.status == "errored" { "Error observed" } else { "Result available" };
				let mut reply = Edge::new(
					&to.key,
					&from.key,
					Kind::Returned,
					label,
					&format!("{}\n\nThis reply may belong to an earlier turn.", result.message),
				);

				reply.source = Some(Rc::new(EventSource {
					text: format!("{source}\nObserved state  {}", result.status),
					latest: None,
				}));
				reply.id = format!("reply:{key}");

				edges.push(reply);
			}
		}
	}
}
