use super::{
	super::{project, tests::snapshot},
	*,
};
use decodex_protocol::{AgentTimelineEntry, AgentTimelinePage};
use serde_json::json;

fn evidence(thread: &str, step: Step) -> AgentTimelinePage {
	serde_json::from_value(json!({
		"thread_id": thread, "weather":{},
		"entries":[{"position":1,"content":{
			"type":"item","kind":"commandExecution","turn_id":"turn","item_id":"read","text":"",
			"attachments":[],"truncated":false,
			"activity":{
				"turn_id":"turn","item_id":"read","kind":"commandExecution","status":"completed",
				"label":"Read instructions","detail":"","review":step
			}
		}}]
	}))
	.unwrap()
}

fn message(turn: &str, phase: &str) -> AgentTimelineEntry {
	serde_json::from_value(json!({"position":2,"content":{
		"type":"item","kind":"agentMessage","item_id":"reply","turn_id":turn,"phase":phase,
		"text":"Accessibility review","attachments":[],"truncated":false
	}}))
	.unwrap()
}

#[test]
fn an_inherited_item_an_unrelated_read_or_a_later_message_cannot_establish_a_review() {
	use decodex_protocol::AgentTimelineContent::Item;
	let mut page = evidence("lead", Step::Prepare);
	assert_eq!(Brief::from_page(&page).review, Some(Step::Prepare));
	page.source_threads.insert(1, "earlier".into());
	assert_eq!(Brief::from_page(&page).review, None);
	page.source_threads.clear();
	for (item, turn) in [("wrong", "turn"), ("read", "wrong"), ("read", "turn")] {
		let Item { activity: Some(activity), .. } = &mut page.entries[0].content else {
			unreachable!()
		};
		activity.turn_id = turn.into();
		activity.item_id = item.into();
		assert_eq!(Brief::from_page(&page).review.is_some(), item == "read" && turn == "turn");
	}
	page.entries.push(message("next", "final_answer"));
	assert_eq!(Brief::from_page(&page).review, None);
}

#[test]
fn the_graph_follows_only_the_current_review_and_keeps_native_requests_actionable() {
	let mut snapshot = snapshot();
	snapshot.work_items[0].codex_thread_id = Some("lead".into());
	snapshot.work_items[0].dispatch_state = Dispatch::Running;
	let child = NativeAgentDto {
		thread_id: "worker".into(),
		parent_thread_id: "lead".into(),
		title: "Sal".into(),
		task: "Check access.".into(),
		status: "active".into(),
		model: None,
		reasoning_effort: None,
	};
	let mut children = BTreeMap::from([("owner".into(), vec![child])]);
	let mut page = evidence("worker", Step::Reviewer { role: "screen_reader".into() });
	let mut briefs = HashMap::from([
		("lead".into(), Brief::from_page(&evidence("lead", Step::Assess))),
		("worker".into(), Brief::from_page(&page)),
	]);
	let source = project(&snapshot, &children, &briefs);
	assert_eq!(source.rows[1].task, "Screen reader review");
	assert_eq!(source.rows[0].operations()[0].text, "Waiting for review");
	let owner_phase = |s: &decodex_protocol::AgentSnapshotDto,
	                   children: &[NativeAgentDto],
	                   briefs: &HashMap<String, Brief>| {
		lead_review(&s.work_items[0], children, briefs).map(|(_, phase)| phase.label())
	};
	assert_eq!(owner_phase(&snapshot, &children["owner"], &briefs), Some("Waiting for review"));
	assert_eq!(source.rows[1].operations()[0].text, "Reviewing");
	children.get_mut("owner").unwrap()[0].status = "idle".into();
	page.terminal_turns.insert(
		"turn".into(),
		decodex_protocol::AgentTimelineTurnOutcome { status: "completed".into(), error: None },
	);
	for (phase, state) in [("commentary", "Review paused"), ("final_answer", "Report ready")] {
		page.entries.truncate(1);
		page.entries.push(message("turn", phase));
		briefs.insert("worker".into(), Brief::from_page(&page));
		let source = project(&snapshot, &children, &briefs);
		assert_eq!(source.rows[1].operations()[0].text, state);
	}
	assert_eq!(
		project(&snapshot, &children, &briefs).rows[0].operations()[0].text,
		"Assessing findings"
	);
	assert_eq!(owner_phase(&snapshot, &children["owner"], &briefs), Some("Assessing findings"));
	snapshot.work_items[0].active_turn_id = Some("next".into());
	assert_eq!(owner_phase(&snapshot, &children["owner"], &briefs), None);
	assert!(project(&snapshot, &children, &briefs).rows[0].operations().is_empty());
	briefs.get_mut("lead").unwrap().operation = Some(Operation {
		id: "question".into(),
		kind: OperationKind::Question,
		text: "Input needed".into(),
	});
	assert_eq!(project(&snapshot, &children, &briefs).rows[0].operations()[0].text, "Input needed");
}
