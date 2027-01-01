//! Group only consecutive native facts. A user prompt, attachment,
//! unfinished activity or change of thread breaks the run.
use std::{ops::Range, rc::Rc};

use crate::timeline::{
	metrics,
	model::{Body, Item, Key, Kind, Row, Turn},
	step_labels,
};

pub(super) fn batches(items: &[Rc<Item>]) -> Vec<(Range<usize>, Row)> {
	let mut found = Vec::new();
	let mut offset = 0;

	for run in items.chunk_by(|a, b| {
		!b.separated
			&& (a.quiet_tool().is_some_and(|turn| b.quiet_tool() == Some(turn))
				|| wait_turn(a).is_some_and(|turn| wait_turn(b) == Some(turn)))
	}) {
		let first = offset;

		offset += run.len();

		let Key::Native(turn, id) = &run[0].key else { continue };
		let mut range = first..offset;
		let label = if wait_turn(&run[0]).is_some() && run.len() > 1 {
			wait_label(run)
		} else if run[0].quiet_tool().is_some() {
			let join = first > 0
				&& !run[0].separated
				&& matching_wait(&items[first - 1], items.get(offset), turn)
				&& run
					.iter()
					.all(|i| i.activity.as_deref().is_some_and(|a| a.kind == "commandExecution"));

			if run.len() == 1 && !join {
				continue;
			}

			let follows_agent = !join
				&& !run[0].separated
				&& items[..first]
					.iter()
					.rev()
					.take_while(|i| {
						matches!(&i.key,Key::Native(t,_) if t==turn)
							&& (i.kind == Kind::Reasoning || agent_event(i))
					})
					.any(|i| agent_event(i));
			let mut label = step_labels::operation_summary(
				run.iter().filter_map(|i| i.activity.as_deref()),
				follows_agent,
			);

			if join {
				range = first - 1..offset + 1;

				label.push_str(", then waited for a subagent");
			}

			label
		} else {
			continue;
		};
		// Keep the same key if a matching wait arrives after the commands.
		let key = Key::Tools(turn.clone(), id.clone());
		let compact = range.start > 0 && items[range.start - 1].step();
		let body = Body::Tools { items: items[range.clone()].to_vec(), label };

		found.push((range, Row { key, body, compact }));
	}

	found
}

pub(super) fn nested(items: &[Rc<Item>]) -> Vec<Rc<Row>> {
	let mut out = Vec::new();
	let mut index = 0;
	let mut groups = batches(items).into_iter().peekable();

	while index < items.len() {
		if let Some((range, row)) = groups.next_if(|(range, _)| range.start == index) {
			out.push(Rc::new(row));

			index = range.end;
		} else {
			let item = items[index].clone();

			out.push(Rc::new(Row {
				key: item.key.clone(),
				body: Body::Message(item),
				compact: true,
			}));

			index += 1;
		}
	}

	out
}

fn recipient<'a>(item: &'a Item, tool: &str) -> Option<(&'a Turn, &'a str)> {
	let Key::Native(turn, _) = &item.key else { return None };
	let activity = item.activity.as_ref()?;
	let call = item.collaboration.as_ref()?;
	let [receiver] = call.receiver_thread_ids.as_slice() else { return None };

	(activity.kind == "collabAgentToolCall"
		&& call.tool == tool
		&& item.attachments.is_empty()
		&& activity.status == "completed"
		&& call.results.iter().all(|r| r.status != "failed"))
	.then_some((turn, receiver.as_str()))
}

fn agent_event(item: &Item) -> bool {
	item.activity
		.as_ref()
		.is_some_and(|a| matches!(a.kind.as_str(), "collabAgentToolCall" | "subAgentActivity"))
}

fn wait_turn(item: &Item) -> Option<&Turn> {
	let Key::Native(turn, _) = &item.key else { return None };
	let a = item.activity.as_deref()?;

	(a.kind == "sleep"
		&& matches!(a.status.as_str(), "waiting" | "recorded")
		&& !item.truncated
		&& item.attachments.is_empty()
		&& item.text.trim().is_empty()
		&& item.collaboration.is_none())
	.then_some(turn)
}

fn wait_label(run: &[Rc<Item>]) -> String {
	let total = run.iter().try_fold(0_u64, |ms, item| {
		let a = item.activity.as_ref()?;

		if a.status != "recorded" {
			return None;
		}

		ms.checked_add(a.duration_ms?)
	});
	let mut label = format!("Wait ×{}", run.len());

	if let Some(ms) = total {
		label.push_str(&format!("  {}", metrics::activity_elapsed(ms)));
	}

	label
}

fn matching_wait(before: &Item, after: Option<&Rc<Item>>, turn: &Turn) -> bool {
	let Some(after) = after.filter(|i| !i.separated) else { return false };
	let Some(target) = recipient(before, "spawnAgent") else { return false };

	target.0 == turn && recipient(after, "wait") == Some(target)
}

#[cfg(test)]
mod tests {
	use crate::timeline::batches::{self, Body, Item, Key, Kind, Rc, Turn};
	use decodex_protocol::{AgentActivityAction, AgentActivityDto, AgentCollaborationDto};

	fn item(key: &str, kind: &str, action: Option<AgentActivityAction>) -> Rc<Item> {
		let turn = Turn { thread: "root".into(), turn: "analysis".into() };
		let mut item = Item::new(Key::Native(turn, key.into()), Kind::Tool, "");

		item.activity = Some(Box::new(AgentActivityDto {
			action,
			kind: kind.into(),
			label: "已记录".into(),
			turn_id: "analysis".into(),
			item_id: key.into(),
			status: if kind == "sleep" { "recorded" } else { "completed" }.into(),
			detail: String::new(),
			duration_ms: Some(750),
			native_timestamp_ms: None,
			retained_output_lines: None,
			plugin_id: None,
			mcp_progress: None,
			read_only_hint: None,
		}));

		Rc::new(item)
	}

	fn agent(key: &str, tool: &str, receiver: &str) -> Rc<Item> {
		let mut item = item(key, "collabAgentToolCall", None);

		Rc::make_mut(&mut item).collaboration = Some(Rc::new(AgentCollaborationDto {
			model: None,
			reasoning_effort: None,
			results: vec![],
			sender_thread_id: "root".into(),
			receiver_thread_ids: vec![receiver.into()],
			tool: tool.into(),
			status: "completed".into(),
			prompt: String::new(),
		}));

		item
	}

	#[test]
	fn completed_pairs_retain_live_identity_on_wait_and_replay() {
		let mut items = vec![
			agent("launch", "spawnAgent", "reader"),
			item(
				"status",
				"commandExecution",
				Some(AgentActivityAction::Command("git status".into())),
			),
			item("diff", "commandExecution", Some(AgentActivityAction::Command("git diff".into()))),
		];
		let first = batches::nested(&items);

		assert_eq!(first.len(), 2);
		assert!(
			matches!(&first[1].body,Body::Tools{label,..} if label=="Main agent ran git status and git diff")
		);

		items.push(agent("done", "wait", "reader"));

		let rows = batches::nested(&items);

		assert_eq!(rows.len(), 1);
		assert_eq!(first[1].key, rows[0].key);
		assert!(
			matches!(&rows[0].body,Body::Tools{label,items} if label=="Ran git status and git diff, then waited for a subagent" && items.len()==4)
		);

		items[3] = agent("other", "wait", "checker");

		assert_eq!(batches::nested(&items).len(), 3);
	}

	#[test]
	fn an_intervening_input_failed_command_and_read_from_another_thread_break_a_run() {
		let first = item(
			"file1",
			"commandExecution",
			Some(AgentActivityAction::Read(Some("tide.csv".into()))),
		);
		let second = item(
			"file2",
			"commandExecution",
			Some(AgentActivityAction::Read(Some("data.md".into()))),
		);

		assert!(
			matches!(&batches::nested(&[first.clone(),second.clone()])[0].body, Body::Tools{label,..} if label=="Read tide.csv and data.md")
		);

		for variant in ["input", "failed", "declined", "running", "another_thread", "attachment"] {
			let mut after = second.clone();
			let edited = Rc::make_mut(&mut after);

			match variant {
				"input" => edited.separated = true,
				"another_thread" =>
					if let Key::Native(t, _) = &mut edited.key {
						t.thread = "other".into();
					},
				"attachment" =>
					edited.attachments.push(decodex_protocol::AgentTimelineAttachment {
						index: 0,
						kind: "image".into(),
						label: "chart.png".into(),
						source: decodex_protocol::AgentTimelineAttachmentSource::Inline,
					}),
				_ => edited.activity.as_mut().unwrap().status = variant.into(),
			}

			assert!(batches::batches(&[first.clone(), after]).is_empty(), "{variant}");
		}
	}

	#[test]
	fn only_adjacent_complete_waits_report_a_total() {
		let mut items = [item("one", "sleep", None), item("two", "sleep", None)];

		assert!(
			matches!(&batches::nested(&items)[0].body,Body::Tools{label,..} if label=="Wait ×2  1.5s")
		);

		Rc::make_mut(&mut items[1]).activity.as_mut().unwrap().status = "waiting".into();

		assert!(
			matches!(&batches::nested(&items)[0].body,Body::Tools{label,..} if label=="Wait ×2")
		);
	}
}
