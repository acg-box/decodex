//! Fixtures use native IDs rather than text to distinguish later revisions and repeated prompts.
use std::{rc::Rc, slice};

use nsh_core::{
	ApproxTextEngine, Core, MountBatch, MountItem,
	element::Root,
	prelude::{self, Bounds, Component, EventKind, EventPayload, IntoElement, NoEvent, Scope},
};

use crate::{
	Client,
	client::tests,
	timeline::{
		self, Turn,
		model::{Body, Item, Key, Kind, Row, Saved},
		pages::{
			self, AgentLiveMessageDto, AgentTimelineContent, AgentTimelineEntry,
			AgentTimelineResult, EntityId, Mode,
		},
		reading::Reading,
		rich_text,
	},
};
use decodex_core::{DecodexClientConfig, DecodexRoot};
use decodex_protocol::{
	AgentActivityAction, AgentActivityDto, AgentCollaborationDto, AgentDispatchStateDto,
	AgentHistoryEntryDto, AgentHistoryReceiptDto, AgentLiveMessageKind, AgentSnapshotDto,
	AgentTimelineError, AgentTimelineTurnOutcome, AgentTurnUsageDto, AgentWorkItemDto,
	AgentWorkKindDto, AgentWorkStatusDto, ClientProfile, work::WorkTurnLink,
};

struct Transcript;
impl Component for Transcript {
	type Event = NoEvent;
	type Props = ();

	fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
		let client = Client::new();

		client.selected.set(Some("test".into()));
		client.snapshot.set(Some(Rc::new(AgentSnapshotDto {
			assistant: Default::default(),
			agents: Default::default(),
			guardian: Default::default(),
			work_status: Default::default(),
			pending_questions: Default::default(),
			archived_work_ids: Default::default(),
			side_chat_sources: Default::default(),
			agent_slots: Default::default(),
			conversation_titles: Default::default(),
			assignment_previews: Default::default(),
			active_chat_requests: Default::default(),
			unread_threads: Default::default(),
			context_references: Default::default(),
			connection_initializing: false,
			runtime_source: None,
			model_catalog_revision: None,
			projects: Vec::new(),
			work_items: vec![AgentWorkItemDto {
				id: "test".into(),
				parent_goal_id: None,
				kind: AgentWorkKindDto::Task,
				title: "Timetable".into(),
				codex_thread_id: Some("thread".into()),
				active_turn_id: Some("later".into()),
				status: AgentWorkStatusDto::Open,
				dispatch_state: AgentDispatchStateDto::Running,
				next_check_at_micros: None,
				created_at_micros: 1,
				updated_at_micros: 1,
			}],
			pending_events: Vec::new(),
		})));

		let mut step = message("visit", "step", "webSearch", "Checked timetable");
		let AgentTimelineContent::Item { activity: entry, .. } = &mut step else { unreachable!() };

		*entry = Some(AgentActivityDto { duration_ms: Some(32), ..activity("step") });

		client.timeline.set(Rc::new(vec![pages::local_page(
			"thread".into(),
			vec![
				message("visit", "ask", "userMessage", "When?"),
				step,
				message("visit", "reply", "agentMessage", "At 9:15."),
				done("visit"),
			],
		)]));

		timeline::panel(client, prelude::computed(|| 0.))
	}
}

struct ConversationFixture;
impl Component for ConversationFixture {
	type Event = NoEvent;
	type Props = ();

	fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
		let home = tempfile::tempdir().unwrap();
		let root = DecodexRoot::from_home(home.path().canonicalize().unwrap()).unwrap();

		DecodexClientConfig::load_or_initialize_local(&root.paths()).unwrap();

		let client = Client::new();

		client.profile.set(Some(ClientProfile::load(root.as_path(), None).unwrap()));
		client.connected.set(true);
		client.selected.set(Some("visit".into()));
		client.snapshot.set(Some(tests::snapshot(&["visit"]).into()));
		client.timeline_mode.set(Mode::Timeline(EntityId::new("guide").unwrap()));
		client.timeline.set(
			vec![pages::local_page(
				"thread-visit".into(),
				vec![
					message("trip", "question", "userMessage", "When does the ferry leave?"),
					message("trip", "reply", "agentMessage", "At noon."),
					done("trip"),
				],
			)]
			.into(),
		);

		prelude::cleanup(move || drop(home));

		timeline::panel(client, prelude::computed(|| 0.))
	}
}

pub(in crate::timeline) fn message(
	turn: &str,
	item: &str,
	kind: &str,
	value: &str,
) -> AgentTimelineContent {
	AgentTimelineContent::Item {
		answers: vec![],
		turn_id: turn.into(),
		item_id: item.into(),
		kind: kind.into(),
		text: value.into(),
		phase: None,
		truncated: false,
		attachments: Vec::new(),
		activity: None,
		collaboration: None,
	}
}

fn done(turn: &str) -> AgentTimelineContent {
	AgentTimelineContent::TurnBoundary {
		turn_id: turn.into(),
		completed: true,
		status: Some("completed".into()),
		duration_ms: Some(750),
		usage: Some(AgentTurnUsageDto { input_tokens: 32, output_tokens: 8, details: None }),
		started_at_micros: None,
		completed_at_micros: None,
		timing: None,
		error: None,
		usage_summary: None,
		work_links: Vec::new(),
		unfinished: Vec::new(),
	}
}

#[test]
fn latest_fork_source_requires_a_completed_turn_and_its_own_native_input() {
	let question = message("visit", "prompt", "userMessage", "question");
	let parent = message("inherited", "old", "userMessage", "parent");
	let prefix = pages::local_page("thread".into(), vec![question]);
	let mut tail = pages::local_page(
		"thread".into(),
		vec![
			done("visit"),
			parent,
			done("inherited"),
			message("next", "running", "userMessage", "still running"),
		],
	);

	tail.source_threads.insert(1, "parent".into());
	tail.source_threads.insert(2, "parent".into());

	assert!(super::latest_input(slice::from_ref(&tail), "thread").is_none());

	let pages = [prefix, tail];

	assert_eq!(super::latest_input(&pages, "thread"), Some(("visit", "prompt")));
	assert!(super::latest_input(&pages, "another").is_none());
}

fn draft(value: &str) -> AgentLiveMessageDto {
	AgentLiveMessageDto {
		kind: AgentLiveMessageKind::AgentMessage,
		item_id: "reply".into(),
		turn_id: "visit".into(),
		text: value.into(),
		truncated: false,
	}
}

fn shown(row: &Row) -> &Item {
	let Body::Message(item) = &row.body else { panic!("expected a visible message") };

	item
}

#[test]
fn a_question_follows_the_live_reply_it_interrupted_and_precedes_its_own() {
	let current = draft("Checking the book exchange");
	let next = AgentLiveMessageDto { turn_id: "next".into(), ..draft("At 9:05") };
	let saved = Saved::default();
	let live = [current, next];
	let projected = |messages: &[AgentLiveMessageDto], after| {
		saved
			.project("thread", messages, Some(("What time?", after)))
			.iter()
			.map(|r| shown(r).text.clone())
			.collect::<Vec<_>>()
	};

	assert_eq!(projected(&live[..1], Some("visit")), ["Checking the book exchange", "What time?"]);
	assert_eq!(
		projected(&live, Some("visit")),
		["Checking the book exchange", "What time?", "At 9:05"]
	);
	assert_eq!(projected(&live[1..], None), ["What time?", "At 9:05"]);
	assert_eq!(projected(&live[1..], Some("visit")), ["What time?", "At 9:05"]);
}

#[test]
fn one_reply_keeps_its_key_until_the_exact_saved_turn_owns_the_footer() {
	let mut live = vec![draft("Take the train at 9")];
	let pending = Saved::default().project("thread", &live, None);

	assert_eq!(pending.len(), 1);
	assert_eq!(shown(&pending[0]).text, "Take the train at 9");

	let mut page =
		pages::local_page("thread".into(), vec![message("visit", "reply", "agentMessage", "Take")]);

	pages::retire(&mut live, &page);

	assert_eq!(live.len(), 1);

	let acknowledged = Saved::read(&[page.clone()], None, None).project("thread", &live, None);

	assert_eq!(pending, acknowledged);
	assert!(shown(&acknowledged[0]).metrics.is_none());

	// Several boundaries can share a native position. An older Assistant context can also
	// contain the same turn and item names.
	page.entries[0].position = 9;

	page.entries.push(AgentTimelineEntry { position: 9, content: done("visit") });
	page.source_threads.insert(9, "previous".into());

	pages::retire(&mut live, &page);

	assert_eq!(live.len(), 1);

	let separate = Saved::read(&[page.clone()], None, None).project("thread", &live, None);

	assert_eq!(separate.len(), 2);
	assert_ne!(separate[0].key, separate[1].key);

	page.source_threads.clear();

	page.entries[0].content = message("visit", "reply", "agentMessage", "Take the train at 9:15.");

	let completed = Saved::read(&[page.clone()], None, None).project("thread", &live, None);

	pages::retire(&mut live, &page);

	assert!(live.is_empty());
	assert_eq!(completed.len(), 1);
	assert_eq!(pending[0].key, completed[0].key);

	let reply = shown(&completed[0]);

	assert!(!reply.streaming);
	assert_eq!(reply.text, "Take the train at 9:15.");
	assert_eq!(reply.metrics.as_ref().and_then(|m| m.duration_ms), Some(750));
}

#[test]
fn assistant_renewal_matches_terminal_activity_and_scheduled_markers_by_source() {
	let mut page = pages::local_page(
		"current".into(),
		vec![
			message("visit", "reply", "agentMessage", "Earlier forecast."),
			message("fresh", "ask", "userMessage", "Next forecast?"),
		],
	);

	page.source_threads.insert(0, "earlier".into());
	page.terminal_turns.insert(
		"visit".into(),
		AgentTimelineTurnOutcome { status: "completed".into(), error: None },
	);
	page.observed_activities.push(activity("extra"));
	page.scheduled_followup_turns.insert("visit".into());

	let mut live = vec![draft("Current response")];

	pages::retire(&mut live, &page);

	assert_eq!(live.len(), 1);

	let rows = Saved::read(slice::from_ref(&page), None, None).rows;

	assert!(rows.iter().any(|row| matches!(&row.key,Key::Scheduled(t) if t.thread=="earlier")));
	assert!(rows.iter().any(|row| matches!(&row.key,Key::Process(t) if t.thread=="earlier")));
	assert!(rows.iter().any(|row| matches!(&row.key,Key::Native(t,_) if t.thread=="earlier")
		&& shown(row).metrics.is_some()));

	page.entries[1].content = message("visit", "ask", "userMessage", "Different context");

	assert!(page.turn_source("visit").is_none());

	pages::retire(&mut live, &page);

	assert_eq!(live.len(), 1);

	let rows = Saved::read(&[page], None, None).rows;

	assert!(!rows.iter().any(|row| matches!(row.key, Key::Scheduled(_) | Key::Process(_))));
}

#[test]
fn a_work_reply_and_its_actions_survive_a_later_automatic_completion() {
	let delivery = |turn: &str| {
		let mut boundary = done(turn);
		let AgentTimelineContent::TurnBoundary { work_links, .. } = &mut boundary else {
			unreachable!()
		};

		work_links.push(WorkTurnLink::Delivery {
			work_id: turn.into(),
			title: turn.into(),
			draft: None,
			feedback_saved: false,
		});

		boundary
	};
	let page = pages::local_page(
		"thread".into(),
		vec![
			message("plan", "ask", "userMessage", "Prepare a label."),
			message("plan", "answer", "agentMessage", "Review the plan."),
			done("plan"),
			message("check", "answer", "agentMessage", "The original label."),
			delivery("check"),
			message("final", "answer", "agentMessage", "Saved."),
			delivery("final"),
			message("extra", "answer", "agentMessage", "New evidence."),
			done("extra"),
		],
	);
	let rows = Saved::read(&[page], None, None).rows;

	assert_eq!(rows.len(), 5);
	assert_eq!(shown(&rows[1]).text, "Review the plan.");
	assert_eq!(shown(&rows[2]).text, "The original label.");
	assert_eq!(shown(&rows[3]).text, "Saved.");
	assert_eq!(shown(&rows[4]).text, "New evidence.");

	for row in &rows[2..4] {
		assert_eq!(shown(row).metrics.as_ref().unwrap().work_links.len(), 1);
	}
}

#[test]
fn worker_wakes_fold_once_and_a_late_tool_stays_with_its_original_prompt() {
	let mut progress = message("visit", "reply", "agentMessage", "Checking");
	let AgentTimelineContent::Item { phase, .. } = &mut progress else { unreachable!() };

	*phase = Some("commentary".into());

	let mut page = pages::local_page(
		"thread".into(),
		vec![
			message("visit", "ask", "userMessage", "When is the next train?"),
			message("visit", "tool", "functionCallOutput", "Timetable"),
			progress,
			done("visit"),
			message("wake", "answer", "agentMessage", "At 9:15."),
			done("wake"),
			message("again", "ask", "userMessage", "When is the next train?"),
			message("again", "reply", "agentMessage", "At 10:00."),
			done("again"),
			message("visit", "late", "functionCallOutput", "Delayed result"),
		],
	);

	page.observed_activities = vec![activity("tool"), activity("extra"), activity("extra")];

	let rows = Saved::read(&[page], None, None).rows;

	assert_eq!(rows.len(), 5);

	let Body::Steps(steps) = &rows[1].body else { panic!("expected one process") };

	assert_eq!(steps.len(), 4);
	assert_eq!(steps[1].text, "Checking");
	assert_eq!(steps[2].text, "Delayed result");
	assert!(steps[1].metrics.is_none());
	assert!(rows[2].compact);
	assert_eq!(shown(&rows[2]).text, "At 9:15.");
	assert!(shown(&rows[2]).metrics.is_some());
	assert_eq!(shown(&rows[3]).text, shown(&rows[0]).text);
	assert_ne!(rows[3].key, rows[0].key);
	assert_eq!(shown(&rows[4]).text, "At 10:00.");
}

#[test]
fn independent_results_keep_both_replies_and_copy_actions_across_wakes_and_pages() {
	let mut exhibit =
		message("label", "answer", "agentMessage", "Comets [ESA](https://www.esa.int/)");
	let AgentTimelineContent::Item { phase, .. } = &mut exhibit else { unreachable!() };

	*phase = Some("final_answer".into());

	let first = pages::local_page(
		"museum".into(),
		vec![
			message("visit", "ask", "userMessage", "Prepare a label and a field trip."),
			message("visit", "dispatch", "functionCallOutput", "Assignments"),
			done("visit"),
			exhibit,
			done("label"),
		],
	);
	let second = pages::local_page(
		"museum".into(),
		vec![
			message("trees", "check", "functionCallOutput", "Check the activity"),
			message("trees", "answer", "agentMessage", "Redwoods [NPS](https://www.nps.gov/)"),
			done("trees"),
			message("visit", "late", "functionCallOutput", "Assignment receipt"),
		],
	);
	let before = Saved::read(slice::from_ref(&first), None, None);
	let pages = [first, second];
	let after = Saved::read(&pages, None, None);
	let answers = |saved: &Saved| {
		saved
			.rows
			.iter()
			.filter_map(|row| {
				let Body::Message(item) = &row.body else { return None };
				let (turn, _) = rich_text::completed_answer(item)?;

				Some((turn.turn, item.text.clone()))
			})
			.collect::<Vec<_>>()
	};

	assert_eq!(answers(&before), answers(&after)[..1]);
	assert_eq!(
		answers(&after),
		[
			("label".into(), "Comets [ESA](https://www.esa.int/)".into()),
			("trees".into(), "Redwoods [NPS](https://www.nps.gov/)".into()),
		]
	);
	assert_eq!(before.rows[2].key, after.rows[2].key);
	assert!(matches!(&after.rows[1].body, Body::Steps(steps) if steps.len() == 2));
	assert!(matches!(&after.rows[3].body, Body::Steps(steps) if steps.len() == 1));
}

fn activity(item: &str) -> AgentActivityDto {
	AgentActivityDto {
		action: Some(AgentActivityAction::WebSearch),
		turn_id: "visit".into(),
		item_id: item.into(),
		label: "Checked notices".into(),
		detail: String::new(),
		status: "completed".into(),
		kind: "webSearch".into(),
		duration_ms: None,
		native_timestamp_ms: None,
		retained_output_lines: None,
		plugin_id: None,
		mcp_progress: None,
		read_only_hint: None,
	}
}

#[test]
fn live_tool_bursts_collapse_without_hiding_a_running_action() {
	let mut items = Vec::new();

	for id in ["a", "b", "c", "d", "e"] {
		let mut tool = message("visit", id, "webSearch", "");
		let AgentTimelineContent::Item { activity: slot, .. } = &mut tool else { unreachable!() };
		let mut details = activity(id);

		if id == "e" {
			details.status = "running".to_owned();
		}

		*slot = Some(details);

		items.push(tool);
	}

	let page = pages::local_page("thread".into(), items);
	let saved = Saved::read(&[page], None, None);

	assert_eq!(saved.rows.len(), 2);
	assert!(matches!(&saved.rows[0].body,Body::Tools{items,..} if items.len()==4));
	assert_eq!(shown(&saved.rows[1]).activity.as_ref().unwrap().status, "running");
}

#[test]
fn missing_answer_never_hides_a_stopped_turn_or_its_visible_steps() {
	let mut failure = done("visit");
	let AgentTimelineContent::TurnBoundary { status, work_links, .. } = &mut failure else {
		unreachable!()
	};

	*status = Some("interrupted".into());

	let review = WorkTurnLink::Review {
		work_id: "guide".into(),
		requirements_id: "draft".into(),
		result_id: "north".into(),
		file_version: true,
	};

	work_links.push(review.clone());
	work_links.push(WorkTurnLink::Delivery {
		work_id: "guide".into(),
		title: "Guide".into(),
		draft: None,
		feedback_saved: false,
	});

	let page = pages::local_page(
		"thread".into(),
		vec![message("visit", "plan", "plan", "Compare routes"), failure.clone()],
	);
	let saved = Saved::read(&[page], None, None);

	assert!(matches!(&saved.rows[0].body, Body::Steps(steps) if steps.len() == 1));
	assert_eq!(shown(&saved.rows[1]).kind, Kind::Notice);
	assert_eq!(shown(&saved.rows[1]).text, "Response stopped");
	assert_eq!(shown(&saved.rows[1]).metrics.as_ref().unwrap().work_links, [review]);

	let page = pages::local_page(
		"thread".into(),
		vec![message("visit", "answer", "agentMessage", "Here is the guide."), failure],
	);
	let saved = Saved::read(&[page], None, None);

	assert_eq!(shown(&saved.rows[0]).metrics.as_ref().unwrap().work_links.len(), 2);
	assert!(shown(&saved.rows[1]).metrics.is_none());
}

#[test]
fn overlapping_refresh_keeps_older_messages_but_a_gap_resets_the_window() {
	let page = |items: &[&str], cursor: &str| {
		let mut page = pages::local_page(
			"thread".into(),
			items.iter().map(|id| message(id, id, "userMessage", id)).collect(),
		);

		page.next_cursor = Some(cursor.into());

		page
	};
	let mut pages = vec![page(&["b", "c"], "older")];

	assert!(!pages::merge(&mut pages, Some("wrong"), page(&["a"], "before"), false));
	assert!(!pages::merge(&mut pages, Some("older"), page(&["a"], "older"), false));
	assert!(pages::merge(&mut pages, Some("older"), page(&["a"], "before"), false));
	assert!(pages::merge(&mut pages, None, page(&["c", "d"], "shifted"), false));

	let saved = Saved::read(&pages, None, None);

	assert_eq!(saved.cursor.as_deref(), Some("before"));
	assert_eq!(
		saved.rows.iter().map(|r| shown(r).text.as_str()).collect::<Vec<_>>(),
		["a", "b", "c", "d"]
	);
	assert!(pages::merge(&mut pages, None, page(&["z"], "gap"), false));
	assert_eq!(pages.len(), 1);
	assert_eq!(pages[0].next_cursor.as_deref(), Some("gap"));
}

#[test]
fn assistant_renewal_preserves_only_a_contiguous_loaded_prefix_across_pages() {
	let page = |positions: &[u64]| {
		let mut page = pages::local_page(
			"fresh".into(),
			positions
				.iter()
				.map(|n| message(&n.to_string(), "answer", "agentMessage", &n.to_string()))
				.collect(),
		);

		for (entry, position) in page.entries.iter_mut().zip(positions) {
			entry.position = *position;

			if *position < 5 {
				page.source_threads.insert(*position, "previous".into());
			}
		}

		page.next_cursor = Some(format!("before-{}", positions[0]));

		page
	};
	let old = vec![page(&[1, 2]), page(&[3, 4])];
	let mut pages = old.clone();

	assert!(pages::merge(&mut pages, None, page(&[2, 3, 4, 5]), true));
	assert_eq!(pages[0].next_cursor.as_deref(), Some("before-1"));
	assert_eq!(
		pages.iter().flat_map(|p| p.entries.iter().map(|e| e.position)).collect::<Vec<_>>(),
		[1, 2, 3, 4, 5]
	);

	let mut other = page(&[2, 3, 4, 5]);

	other.source_threads.insert(3, "unrelated".into());

	for head in [page(&[2, 4, 5]), other] {
		let mut pages = old.clone();

		assert!(pages::merge(&mut pages, None, head, true));
		assert_eq!(pages[0].next_cursor.as_deref(), Some("before-2"));
		assert_eq!(pages.len(), 1);
	}
}

#[test]
fn saved_cursor_and_summary_limits_are_scoped_to_the_correct_conversation() {
	let account_id = EntityId::new("account").expect("account");
	let work_id = EntityId::new("work").expect("work");
	let items = vec![message("visit", "reply", "agentMessage", "At 9:15."), done("visit")];
	let saved = AgentTimelineResult::Saved {
		work_id: work_id.clone(),
		account_id: account_id.clone(),
		thread_id: "thread".into(),
		items: items.clone(),
		observed_activities: Vec::new(),
		scheduled_followup_turns: Default::default(),
		next_cursor: Some("saved-older".into()),
	};

	assert!(pages::read("other", "thread", saved.clone()).is_none());
	assert!(pages::read("work", "other", saved.clone()).is_none());

	let (mode, page) = pages::read("work", "thread", saved).expect("saved page");

	assert_eq!(mode, Mode::Saved(account_id.clone()));
	assert_eq!(page.next_cursor.as_deref(), Some("saved-older"));
	assert!(shown(&Saved::read(&[page], None, None).rows[0]).metrics.is_some());

	let summary = AgentTimelineResult::Summary {
		work_id,
		account_id: account_id.clone(),
		thread_id: "thread".into(),
		items,
	};
	let (mode, page) = pages::read("work", "thread", summary).expect("summary");

	assert_eq!(mode, Mode::Summary(account_id));
	assert!(page.next_cursor.is_none());

	let display = Saved::read(&[page], None, None);

	assert_eq!(display.rows.len(), 1);
	assert!(matches!(display.rows[0].key, Key::Native(..)));
	assert!(shown(&display.rows[0]).metrics.is_none());
}

#[test]
fn returning_to_a_thread_recovers_only_its_own_disclosures() {
	tests::run(|client| {
		let open = |work: &str, thread: &str, account: &str| {
			client.timeline_mode.set(Mode::Timeline(EntityId::new(account).unwrap()));
			client.timeline.set(Rc::new(vec![pages::local_page(thread.into(), vec![])]));

			Reading::open(client, Some(work)).expanded()
		};
		let turn = Turn { thread: "station".into(), turn: "visit".into() };
		let keys = [
			Key::Process(turn.clone()),
			Key::Tools(turn.clone(), "read".into()),
			Key::Native(turn, "read".into()),
		];

		open("field", "station", "first").update(|set| set.extend(keys.clone()));

		assert!(open("route", "station", "first").get().is_empty());

		let restored = open("field", "station", "first");

		assert!(keys.iter().all(|key| restored.get().contains(key)));

		restored.update(|set| set.clear());

		assert!(open("field", "station", "first").get().is_empty());

		restored.update(|set| set.extend(keys.clone()));

		assert!(open("field", "station", "second").get().is_empty());

		open("field", "station", "second").update(|set| set.extend(keys));

		assert!(open("field", "replacement", "second").get().is_empty());
	});
}

#[test]
fn the_native_list_expands_steps_without_remounting_the_reply_actions() {
	let mut core = Core::new(ApproxTextEngine, prelude::size(prelude::px(480.), prelude::px(480.)));

	core.set_tree_order_tracking(true);
	core.mount_root(&Root::new::<Transcript>(|| ()));

	let first = core.commit().expect("conversation");
	let control = |label: &str| {
		first.items.iter().find_map(|item| match item {
			MountItem::ViewProps { id, props }
				if props.accessibility.label.as_deref() == Some(label) =>
				Some(*id),
			_ => None,
		})
	};
	let trigger = control("Show 1 step").expect("process");
	let copy = control("Copy response").expect("answer actions");
	let status = control("Working").expect("working status");
	let order = first
		.items
		.iter()
		.find_map(|item| match item {
			MountItem::TreeOrder(nodes) => Some(nodes),
			_ => None,
		})
		.expect("accessibility order");
	let index = |node| order.iter().position(|id| *id == node).expect("mounted node");

	assert!(index(trigger) < index(copy) && index(copy) < index(status));

	let mut y = 0.;
	let mut node = trigger;

	for _ in 0..32 {
		if let Some(top) = first.items.iter().find_map(|item| match item {
			MountItem::Frame { id, frame } if *id == node => Some(frame.origin.y.0),
			_ => None,
		}) {
			y += top;
		}

		let Some(parent) = first.items.iter().find_map(|item| match item {
			MountItem::Insert { child, parent, .. } if *child == node => Some(*parent),
			_ => None,
		}) else {
			break;
		};

		node = parent;
	}

	assert!(y < 120., "a short conversation should start at the top, got {y}");

	let shows_tool = |batch: &MountBatch| {
		batch
			.items
			.iter()
			.any(|item| matches!(item,MountItem::Text{text,..} if text.text=="Checked notices"))
	};

	assert!(!shows_tool(&first));
	assert!(core.component_event(trigger, EventKind::Press, &EventPayload::None));

	let expanded = core.commit().expect("expanded steps");

	assert!(shows_tool(&expanded));
	assert!(expanded.items.iter().any(|item|matches!(item,
		MountItem::ViewProps{props,..} if props.accessibility.label.as_deref()==Some("Checked notices (32ms)"))));
	assert!(
		!expanded.items.iter().any(|item| matches!(item,MountItem::Delete { id } if *id==copy))
	);
}

#[test]
fn committed_speech_does_not_repeat_the_active_call() {
	let page = pages::local_page(
		"thread".into(),
		vec![
			AgentTimelineContent::Speech {
				item_id: "intro".into(),
				session_id: "call".into(),
				role: "user".into(),
				text: "When?".into(),
				truncated: false,
			},
			message("visit", "ask", "userMessage", "Also check train times"),
			AgentTimelineContent::Speech {
				item_id: "answer".into(),
				session_id: "call".into(),
				role: "assistant".into(),
				text: "At 9:15.".into(),
				truncated: false,
			},
			AgentTimelineContent::VoiceBoundary {
				item_id: "end".into(),
				session_id: "call".into(),
				kind: "realtimeSessionClosed".into(),
				outcome: None,
			},
		],
	);
	let active = Saved::read(slice::from_ref(&page), None, Some("call"));

	assert_eq!(active.rows.len(), 1);
	assert_eq!(shown(&active.rows[0]).text, "Also check train times");

	let saved = Saved::read(&[page], None, None);

	assert_eq!(saved.rows.len(), 2);

	let call = shown(&saved.rows[1]).voice.as_ref().expect("one completed call");

	assert_eq!(call.session, "call");
	assert_eq!(call.text, "user: When?\nassistant: At 9:15.");
}

fn local(ids: &[i64], next_before: Option<i64>) -> decodex_protocol::AgentHistoryResult {
	decodex_protocol::AgentHistoryResult::Available {
		missing_folder: None,
		questions: vec![],
		expired_question_ids: vec![],
		questions_truncated: false,
		questions_recovering: false,
		misalignment: None,
		usage: None,
		has_more: next_before.is_some(),
		next_before,
		live: vec![],
		entries: ids
			.iter()
			.map(|&id| AgentHistoryEntryDto {
				answers: vec![],
				id,
				native_source: None,
				turn_id: Some("visit".into()),
				weather: vec![],
				receipt: None,
				activity: None,
				usage: None,
				duration_ms: Some(500),
				kind: "assistant".into(),
				text: "At 9:15.".into(),
				created_at_micros: 0,
			})
			.collect(),
	}
}

#[test]
fn terminal_pages_and_full_boundaries_distinguish_stops_from_errors() {
	for (status, cause, expected, text) in [
		("interrupted", None, Kind::Notice, "Response stopped"),
		("interrupted", Some("Network failure"), Kind::Error, "Network failure"),
		("failed", None, Kind::Error, "The response failed."),
	] {
		let error = cause.map(|s| AgentTimelineError { message: s.into(), truncated: false });

		for boundary in [false, true] {
			let mut items = vec![message("visit", "ask", "userMessage", "When is the tour?")];

			if boundary {
				let mut entry = done("visit");
				let AgentTimelineContent::TurnBoundary { status: s, error: e, .. } = &mut entry
				else {
					unreachable!()
				};

				*s = Some(status.into());
				*e = error.clone();

				items.push(entry);
			}

			let mut page = pages::local_page("thread".into(), items);

			page.terminal_turns.insert(
				"visit".into(),
				AgentTimelineTurnOutcome { status: status.into(), error: error.clone() },
			);

			let rows = Saved::read(&[page], None, None).rows;

			assert_eq!(rows.len(), 2);
			assert_eq!(shown(&rows[1]).kind, expected);
			assert_eq!(shown(&rows[1]).text, text);
		}
	}
}

#[test]
fn interrupted_native_turn_keeps_only_its_missing_saved_text_before_the_notice() {
	let mut failure = done("visit");
	let AgentTimelineContent::TurnBoundary { status, unfinished, .. } = &mut failure else {
		unreachable!()
	};

	*status = Some("interrupted".into());

	for (turn, id) in [("visit", "draft"), ("other", "draft"), ("visit", "status")] {
		unfinished.push(AgentLiveMessageDto {
			turn_id: turn.into(),
			item_id: id.into(),
			kind: AgentLiveMessageKind::AgentMessage,
			text: format!("Draft {id}"),
			truncated: false,
		});
	}

	let first = message("visit", "status", "agentMessage", "Checking the pier.");
	let page = pages::local_page("thread".into(), vec![first.clone(), failure.clone()]);
	let saved = Saved::read(&[page], None, None);

	assert_eq!(saved.rows.len(), 3);
	assert_eq!(shown(&saved.rows[1]).text, "Draft draft");
	assert_eq!(shown(&saved.rows[1]).label, "Unfinished response");
	assert!(saved.rows[2].compact);
	assert!(shown(&saved.rows[1]).metrics.is_none());
	assert_eq!(shown(&saved.rows[2]).kind, Kind::Notice);

	for outcome in [failure, done("visit")] {
		let page = pages::local_page(
			"thread".into(),
			vec![
				first.clone(),
				message("visit", "draft", "agentMessage", "Native answer"),
				outcome,
			],
		);
		let saved = Saved::read(&[page], None, None);

		assert!(
			saved.rows.iter().all(
				|row| !matches!(&row.body,Body::Message(item) if item.text.starts_with("Draft"))
			)
		);
	}
}

#[test]
fn local_history_uses_exclusive_event_ids_and_preserves_the_current_head() {
	let head = Rc::new(local(&[10, 11], Some(10)));

	assert!(super::extend(&local(&[9, 10], None), head.clone(), Some(10)).is_none());
	assert!(super::extend(&local(&[8, 9], None), head.clone(), Some(8)).is_none());

	let loaded = super::extend(&local(&[8, 9], None), head, Some(10)).expect("earlier records");
	let fresh = Rc::new(local(&[11, 12], Some(11)));
	let merged = super::extend(&loaded, fresh, None).expect("overlapping refresh");

	assert_eq!(merged.as_ref(), &local(&[8, 9, 10, 11, 12], None));
	assert!(super::extend(&loaded, Rc::new(local(&[15, 16], Some(15))), None).is_none());
}

#[test]
fn an_unsent_follow_up_and_its_reason_remain_visible_beside_native_history() {
	let mut history = local(&[1, 2], None);
	let decodex_protocol::AgentHistoryResult::Available { entries, .. } = &mut history else {
		unreachable!()
	};
	let queued = &mut entries[1];

	queued.kind = "unsent_input".into();
	queued.turn_id = None;
	queued.text = "Check the museum hours.".into();
	queued.receipt = Some(AgentHistoryReceiptDto {
		voice: None,
		voice_session_id: None,
		event_kind: "user_message".into(),
		unsent_reason: Some("Not sent. Codex paused this conversation.".into()),
		delivered_turn_id: None,
		disposed: true,
	});

	let page = pages::local_page(
		"chat".into(),
		vec![message("visit", "reply", "agentMessage", "At 9:15."), done("visit")],
	);
	let saved = Saved::read(&[page], Some(&history), None);

	assert_eq!(saved.rows.len(), 3);
	assert_eq!(shown(&saved.rows[0]).text, "At 9:15.");
	assert_eq!(shown(&saved.rows[1]).text, "Check the museum hours.");
	assert_eq!(saved.rows[2].key, Key::Unsent(2));
	assert_eq!(shown(&saved.rows[2]).text, "Not sent. Codex paused this conversation.");
}

#[test]
fn a_saved_local_reply_replaces_only_its_exact_turn() {
	let history = local(&[1], None);
	let saved = Saved::read(&[], Some(&history), None);
	let later = AgentLiveMessageDto { turn_id: "later".into(), ..draft("At 9:15.") };
	let rows = saved.project("thread", &[draft("At 9"), later], None);

	assert_eq!(rows.len(), 2);
	assert_eq!(shown(&rows[0]).text, shown(&rows[1]).text);
	assert!(shown(&rows[0]).metrics.is_some());
	assert!(shown(&rows[1]).streaming);
}

#[test]
fn a_suggestion_belongs_only_to_the_latest_complete_answer_in_this_thread() {
	let mut page = pages::local_page(
		"chat".into(),
		vec![message("a", "reply", "agentMessage", "Here is a route."), done("a")],
	);
	let eligible = |page: &_| super::completed_answer(slice::from_ref(page), "chat");

	assert_eq!(eligible(&page).as_deref(), Some("a"));

	if let AgentTimelineContent::TurnBoundary { work_links, .. } = &mut page.entries[1].content {
		work_links.push(WorkTurnLink::Plan {
			saved: false,
			plan_id: "visit".into(),
			title: "Visit a museum".into(),
		});
	}

	assert!(eligible(&page).is_none());

	page.entries[1].content = done("a");

	page.source_threads.insert(0, "parent".into());

	assert!(eligible(&page).is_none());

	page.source_threads.clear();

	if let AgentTimelineContent::Item { phase, .. } = &mut page.entries[0].content {
		*phase = Some("commentary".into());
	}

	assert!(eligible(&page).is_none());

	page.entries[0].content = message("a", "reply", "agentMessage", "A");

	if let AgentTimelineContent::TurnBoundary { status, .. } = &mut page.entries[1].content {
		*status = Some("failed".into());
	}

	assert!(eligible(&page).is_none());

	page.entries[1].content = done("a");

	page.entries.push(AgentTimelineEntry {
		position: 2,
		content: message("b", "q", "userMessage", "Add more"),
	});

	assert!(eligible(&page).is_none());
	assert!(super::completed_answer(&[page], "unrelated").is_none());
}

#[test]
fn progress_and_collaboration_share_only_the_current_participants() {
	let call = |turn: &str, sender: &str, recipient: &str| {
		let mut content = message(turn, recipient, "collabAgentToolCall", "");

		if let AgentTimelineContent::Item { collaboration, .. } = &mut content {
			*collaboration = Some(AgentCollaborationDto {
				sender_thread_id: sender.into(),
				receiver_thread_ids: vec![recipient.into()],
				model: None,
				reasoning_effort: None,
				tool: "spawnAgent".into(),
				status: "completed".into(),
				prompt: "Read".into(),
				results: vec![],
			});
		}

		content
	};
	let mut page = pages::local_page(
		"main".into(),
		vec![
			call("a", "main", "old"),
			call("b", "main", "first"),
			call("b", "main", "second"),
			call("b", "child", "nested"),
			call("c", "main", "inherited"),
		],
	);

	page.source_threads.insert(4, "parent".into());

	let shown = super::latest_discussion(&[page])
		.flat_map(|(_, _, call)| call.receiver_thread_ids.clone())
		.collect::<Vec<_>>();

	assert_eq!(shown, ["second", "first"]);
}

#[test]
fn active_writer_status_precedes_a_saved_tool_position_and_stays_in_its_turn() {
	let mut page = pages::local_page(
		"t".into(),
		vec![message("visit", "start", "userMessage", "Prepare a guide")],
	);
	let mut task = activity("writers");

	task.kind = "mcpToolCall".into();
	task.detail = "decodex/work_manage".into();
	task.label = "Preparing East, West".into();
	task.status = "running".into();

	page.observed_activities.push(task.clone());

	assert_eq!(
		crate::timeline::activity::assignment(&page, "t", "visit"),
		Some(task.label.clone())
	);

	task.mcp_progress = Some("East writing, West ready".into());
	page.observed_activities[0] = task.clone();

	assert_eq!(crate::timeline::activity::assignment(&page, "t", "visit"), task.mcp_progress);
	assert!(crate::timeline::activity::assignment(&page, "t", "other").is_none());
	assert!(crate::timeline::activity::assignment(&page, "other", "visit").is_none());

	page.observed_activities.clear();

	let mut item = message("visit", "writers", "mcpToolCall", "");
	let AgentTimelineContent::Item { activity: slot, .. } = &mut item else { unreachable!() };

	*slot = Some(task.clone());

	let mut page = pages::local_page("t".into(), vec![item]);

	assert_eq!(crate::timeline::activity::assignment(&page, "t", "visit"), task.mcp_progress);

	page.safety_buffering_turn_id = Some("visit".into());

	assert!(crate::timeline::activity::assignment(&page, "t", "visit").is_none());
}

#[tokio::test]
async fn reply_tools_share_one_compact_row_and_edit_keeps_its_own_target() {
	let mut core = Core::new(ApproxTextEngine, prelude::size(prelude::px(480.), prelude::px(480.)));

	core.mount_root(&Root::new::<ConversationFixture>(|| ()));

	let batch = core.commit().expect("conversation");
	let button = |label: &str| {
		let id = batch
			.items
			.iter()
			.find_map(|item| match item {
				MountItem::ViewProps { id, props }
					if props.accessibility.label.as_deref() == Some(label) =>
					Some(*id),
				_ => None,
			})
			.unwrap_or_else(|| panic!("missing {label}"));
		let rect = core.measure(id).unwrap();

		Bounds::new(rect.page, rect.frame.size)
	};
	let copy = button("Copy response");
	let ask = button("Ask in side chat");
	let save = button("Save reply");

	for rect in [copy, ask, save] {
		assert_eq!(rect.size, prelude::size(prelude::px(20.), prelude::px(24.)));
		assert_eq!(rect.top(), copy.top());
	}

	assert_eq!(copy.right(), ask.left());
	assert_eq!(ask.right(), save.left());
	assert_eq!(button("Edit message").size, prelude::size(prelude::px(24.), prelude::px(24.)));
}
