use nsh_core::{
	ApproxTextEngine, Core, MountItem,
	element::{self, Root},
	prelude::{self, Component, IntoElement, NoEvent, Scope},
};

use crate::{
	Client, Section,
	attention::{Prompt, Request},
	client::tests,
	work::{
		self, list,
		overview::{
			self, Context, Inspection, WorkCard, WorkMap, WorkNext, WorkScope, flow::layout,
			inspector, plans, tasks,
		},
	},
};
use decodex_protocol::{
	AgentDeliveryKind, AgentDispatchStateDto, AgentPendingEventDto, AgentQuestionTargetDto,
	AgentWorkKindDto, AgentWorkStatusDto, ProjectDto,
	work::{Agent, InputState, WorkDependency, WorkNotice, WorkNoticeKind, WorkState},
};

struct HostFixture;
impl Component for HostFixture {
	type Event = NoEvent;
	type Props = ();

	fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
		let client = Client::new();
		let mut data = tests::snapshot(&["Guide"]);

		data.work_status.revision = 3;

		client.snapshot.set(Some(data.into()));
		client.surface.set(Section::Work);

		super::install(client, prelude::computed(|| false));
		prelude::global::<super::WorkView>().set(super::WorkView::Map);

		work::dock(client)
	}
}

pub(super) fn card(id: &str, next: WorkNext) -> WorkCard {
	WorkCard {
		accepted_at_micros: None,
		delivery_preview: None,
		draft_preview: None,
		search_excerpt: None,
		plan: None,
		id: id.into(),
		title: id.into(),
		project_id: None,
		owner_agent_id: "me".into(),
		requirements_id: "v1".into(),
		state: WorkState::Open,
		next,
		question: None,
		reason: None,
		resume_condition: None,
		result_id: None,
		review_due_on: None,
	}
}

#[test]
fn map_history_survives_reading_a_task_until_the_page_or_project_changes() {
	tests::run(|client| {
		client.surface.set(Section::Work);

		let (scope, context) = element::create_root(|| {
			super::install(client, prelude::computed(|| false));
			prelude::global::<super::WorkView>().set(super::WorkView::Map);

			prelude::use_context::<Context>().unwrap()
		});
		let [done, cancelled] = context.map_history;

		done.set(true);
		client.work_detail.set(Some("route".into()));
		client.work_detail.set(None);

		assert!(done.get());

		context.cursors.set(vec!["next".to_owned()]);

		assert!(!done.get());

		cancelled.set(true);
		context.project.set(Some("field".to_owned()));

		assert!(!cancelled.get());

		scope.dispose();
	});
}

#[test]
fn a_missing_owner_does_not_replace_readable_context_with_a_service_key() {
	let mut data = tests::snapshot(&["guide"]);
	let mut work = card("Compare rail passes", WorkNext::Blocked);

	work.owner_agent_id = "owner-9876".into();

	assert_eq!(list::context(&data, &work), None);

	work.owner_agent_id = "guide".into();

	data.conversation_titles.insert("thread-guide".into(), "Travel".into());

	assert_eq!(list::context(&data, &work).as_deref(), Some("Travel"));

	data.assistant.agent_id = Some("guide".into());

	assert_eq!(list::context(&data, &work), None);
}

#[test]
fn work_activity_uses_current_dispatch_and_scope_instead_of_the_last_assignment() {
	let mut data = tests::snapshot(&["guide", "room", "fees", "flight", "past"]);

	data.projects.push(ProjectDto {
		id: "trip".into(),
		name: "Trip".into(),
		directory: "/trip".into(),
		native_project_id: None,
		lead_agent_id: Some("guide".into()),
		agent_ids: vec!["room".into(), "fees".into(), "past".into()],
	});
	data.assignment_previews.insert("thread-guide".into(), "Old request".into());

	data.work_items[0].dispatch_state = AgentDispatchStateDto::Running;
	data.work_items[1].dispatch_state = AgentDispatchStateDto::Dispatching;
	data.work_items[3].dispatch_state = AgentDispatchStateDto::Running;
	data.work_items[4].dispatch_state = AgentDispatchStateDto::Running;

	data.archived_work_ids.insert("past".into());

	let scope = WorkScope::Project("trip".into());
	let rows = tasks::active_chats(&data, &scope, &[]);

	assert_eq!(rows.len(), 2);
	assert!(rows.iter().any(|r| r.title == "guide" && r.status == "Running"));
	assert!(rows.iter().any(|r| r.title == "room" && r.status == "Starting"));
	assert_eq!(tasks::active_chats(&data, &WorkScope::All, &[]).len(), 3);

	let question = Prompt {
		chat: "guide".into(),
		scope: scope.clone(),
		project: Some("Trip".into()),
		title: "Guide".into(),
		kind: Request::Question,
		key: "Choose a date".into(),
		live: true,
	};
	let rows = tasks::active_chats(&data, &scope, &[question]);

	assert_eq!(rows.len(), 1);
	assert_eq!(rows[0].id, "room");

	data.connection_initializing = true;

	assert!(tasks::active_chats(&data, &scope, &[]).is_empty());
}

#[test]
fn assistant_project_lead_and_managed_conversation_have_distinct_scopes() {
	let mut data = tests::snapshot(&["me", "lead", "note", "other", "research"]);

	data.assistant.agent_id = Some("me".into());

	data.agents.push(Agent {
		id: "other".into(),
		name: "Planner".into(),
		assistant: false,
		native_thread_id: None,
		managed_conversation_ids: vec!["research".into()],
		scheduled_wakes: vec![],
	});
	data.projects.push(ProjectDto {
		id: "field".into(),
		name: "Field Notes".into(),
		directory: "/field".into(),
		native_project_id: None,
		lead_agent_id: Some("lead".into()),
		agent_ids: vec!["note".into()],
	});

	let project = WorkScope::Project("field".into());

	assert_eq!(overview::scope(&data, Some("me"), Some("field".into())), WorkScope::All);
	assert_eq!(overview::scope(&data, None, Some("field".into())), project);
	assert_eq!(overview::scope(&data, Some("lead"), None), project);
	assert_eq!(overview::scope(&data, Some("note"), None), project);
	assert_eq!(overview::scope(&data, Some("research"), None), WorkScope::Owner("other".into()));
	assert_eq!(
		overview::scope(&data, Some("other"), Some("field".into())),
		WorkScope::Owner("other".into())
	);

	// Imported managed chats can have no parent goal of their own.
	data.projects[0].agent_ids.push("other".into());

	assert_eq!(overview::scope(&data, Some("research"), None), project);

	data.work_items[4].dispatch_state = AgentDispatchStateDto::Running;

	let rows = tasks::tasks(&data, "lead", &project, &[]);

	assert!(rows.iter().any(|row| row.id == "research"));
	assert!(tasks::tasks(&data, "me", &WorkScope::Owner("me".into()), &[]).is_empty());

	data.projects[0].agent_ids.pop();

	data.agents[0].id = "me".into();
	data.agents[0].assistant = true;

	assert_eq!(overview::scope(&data, Some("research"), None), WorkScope::Owner("me".into()));
	assert_eq!(overview::scope(&data, Some("me"), None), WorkScope::All);
}

#[test]
fn a_project_includes_other_members_tasks_once_without_unrelated_activity() {
	let mut data = tests::snapshot(&["lead", "author", "report", "proofread", "other"]);

	data.projects.push(ProjectDto {
		id: "survey".into(),
		name: "Survey".into(),
		directory: "/survey".into(),
		native_project_id: None,
		lead_agent_id: Some("lead".into()),
		agent_ids: vec!["author".into(), "report".into()],
	});

	data.work_items[2].parent_goal_id = Some("author".into());
	data.work_items[3].parent_goal_id = Some("report".into());

	for item in &mut data.work_items {
		item.dispatch_state = AgentDispatchStateDto::Running;
	}

	assert_eq!(
		overview::scope(&data, Some("proofread"), None),
		WorkScope::Project("survey".into())
	);

	let scope = WorkScope::Project("survey".into());
	let ids = |current| {
		tasks::tasks(&data, current, &scope, &[]).into_iter().map(|r| r.id).collect::<Vec<_>>()
	};

	assert_eq!(ids("lead"), ["author", "lead", "proofread", "report"]);
	assert_eq!(ids("author"), ids("lead"));
	assert_eq!(ids("proofread"), ids("lead"));
}

#[test]
fn pending_actions_follow_the_project_even_when_a_different_conversation_is_selected() {
	tests::run(|client| {
		let mut data = tests::snapshot(&["guide", "check", "flight"]);

		data.projects.push(ProjectDto {
			id: "field".into(),
			name: "Field notes".into(),
			directory: "/field".into(),
			native_project_id: None,
			lead_agent_id: Some("guide".into()),
			agent_ids: vec![],
		});

		data.work_items[1].parent_goal_id = Some("guide".into());

		data.pending_questions.insert(
			"check".into(),
			AgentQuestionTargetDto { id: "station".into(), arrived_live: false },
		);
		data.pending_events.push(AgentPendingEventDto {
			id: 5,
			work_item_id: "flight".into(),
			source_event_id: "approve".into(),
			event_kind: "permission_pending".into(),
			created_at_micros: 1,
			is_blocking: None,
			delivery_claimed: false,
		});

		for kind in [WorkNoticeKind::Delivery, WorkNoticeKind::Decision] {
			data.work_status.notices.push(WorkNotice {
				kind,
				target: format!("{kind:?}"),
				sequence: 1,
				question_owner: None,
				input_version: String::new(),
			});
		}

		client.snapshot.set(Some(data.into()));
		client.connected.set(true);
		client.selected.set(Some("flight".into()));
		client.surface.set(Section::Work);

		let local = tasks::pending(client, &WorkScope::Project("field".into()));

		assert_eq!(local.total, 3);
		assert_eq!(local.prompts.len(), 1);
		assert_eq!(local.prompts[0].chat, "check");

		let all = tasks::pending(client, &WorkScope::All);

		assert_eq!(all.prompts.len(), 2);
		assert_eq!(all.prompts[0].chat, "flight");

		client.connected.set(false);

		assert_eq!(tasks::pending(client, &WorkScope::All).total, 0);
	});
}

#[test]
fn the_team_view_limits_activity_to_the_selected_owner() {
	let mut data = tests::snapshot(&["Guide", "Examples", "Verify", "Travel"]);

	data.work_items[3].dispatch_state = AgentDispatchStateDto::Running;

	for item in &mut data.work_items[1..3] {
		item.kind = AgentWorkKindDto::Task;
		item.parent_goal_id = Some("Guide".into());
	}

	data.work_items[1].dispatch_state = AgentDispatchStateDto::Running;

	let owner = WorkScope::Owner("Guide".into());

	assert_eq!(overview::scope(&data, Some("Verify"), None), owner);

	let rows = tasks::tasks(&data, "Guide", &owner, &[]);

	assert_eq!(rows.len(), 2);
	assert_eq!((rows[0].id.as_str(), rows[0].status), ("Examples", "Running"));
	assert_eq!(rows[1].status, "Not running");

	data.work_items[1].status = AgentWorkStatusDto::Resolved;
	data.work_items[1].dispatch_state = AgentDispatchStateDto::Idle;

	let visible = tasks::tasks(&data, "Guide", &owner, &[]);

	assert_eq!(visible.len(), 1);
	assert_eq!(visible[0].status, "Not running");
	assert!(tasks::tasks(&data, "", &WorkScope::All, &[]).iter().any(|t| t.id == "Travel"));
}

#[test]
fn reference_only_links_never_appear_as_prerequisites_or_make_a_cycle() {
	let mut map = WorkMap::default();

	map.page.works = vec![
		card("Guests", WorkNext::Ready),
		card("Room", WorkNext::Waiting),
		card("Invite", WorkNext::Ready),
	];

	let link = |from: &str, to: &str, state| WorkDependency {
		input_work_id: from.into(),
		work_id: to.into(),
		state,
		changed: false,
	};

	map.links = vec![
		link("Guests", "Room", InputState::Waiting),
		link("Guests", "Invite", InputState::Reference),
		link("Room", "Guests", InputState::Reference),
	];

	let plan = layout::plan(&map);

	assert_eq!(plan.edges, [(0, 1)]);
	assert_eq!(plan.singles, [2]);
	assert_eq!(inspector::subtitle(&map.page.works[0], &map), "Needed by “Room”");
	assert_eq!(inspector::subtitle(&map.page.works[1], &map), "Waiting for “Guests”");

	map.links[0].state = InputState::Review;
	map.links[0].changed = true;
	map.page.works[1].next = WorkNext::Inputs;

	assert_eq!(inspector::subtitle(&map.page.works[1], &map), "Recheck “Guests”");
}

#[test]
fn two_preconditions_stay_readable_and_a_decision_takes_precedence() {
	let mut map = WorkMap::default();

	map.page.works = vec![
		card("Room", WorkNext::Ready),
		card("Meals", WorkNext::Ready),
		card("Budget", WorkNext::Waiting),
	];
	map.links = ["Room", "Meals"]
		.into_iter()
		.map(|from| WorkDependency {
			input_work_id: from.into(),
			work_id: "Budget".into(),
			state: InputState::Waiting,
			changed: false,
		})
		.collect();

	assert_eq!(inspector::subtitle(&map.page.works[2], &map), "Waiting for “Room” and “Meals”");

	map.page.works[2].question = Some("Which limit applies?".into());

	assert_eq!(inspector::subtitle(&map.page.works[2], &map), "Which limit applies?");
}

#[test]
fn saved_goals_cannot_replace_the_agent_dock() {
	let mut core =
		Core::new(ApproxTextEngine, prelude::size(prelude::px(1_080.), prelude::px(422.)));

	core.mount_root(&Root::new::<HostFixture>(|| ()));

	let mounted = core.commit().unwrap();

	assert!(mounted.items.iter().any(|item| matches!(
        item, MountItem::ViewProps {props,..} if props.accessibility.label.as_deref()==Some("Agent relationships")
    )));
}

#[test]
fn inspecting_an_input_leads_back_to_its_consumer_without_repeating_cycles() {
	let initial = overview::deeper(&Inspection::Overview, "budget");
	let venue = overview::deeper(&initial, "venue");
	let size = overview::deeper(&venue, "headcount");

	assert!(overview::deeper(&size, "budget") == initial);
	assert!(overview::deeper(&size, "venue") == venue);
	assert!(overview::deeper(&size, "headcount") == size);

	let Inspection::Outcome { trail, .. } = size else { unreachable!() };

	assert!(overview::previous(trail) == venue);

	let Inspection::Outcome { trail, .. } = venue else { unreachable!() };

	assert!(overview::previous(trail) == initial);
	assert!(overview::previous(vec![]) == Inspection::Overview);
}

#[test]
fn a_waiting_budget_distinguishes_ready_work_from_unchecked_evidence() {
	let mut map = WorkMap::default();

	map.page.works = vec![
		card("Guests", WorkNext::Ready),
		card("Room", WorkNext::Ready),
		card("Food", WorkNext::Inputs),
		card("Budget", WorkNext::Waiting),
	];
	map.links = [
		("Guests", "Room", InputState::Checked),
		("Guests", "Food", InputState::Review),
		("Room", "Budget", InputState::Waiting),
		("Food", "Budget", InputState::Waiting),
	]
	.into_iter()
	.map(|(from, to, state)| WorkDependency {
		input_work_id: from.into(),
		work_id: to.into(),
		state,
		changed: false,
	})
	.collect();

	assert_eq!(inspector::subtitle(&map.page.works[0], &map), "Answer recorded");
	assert_eq!(inspector::waiting_on(&map.page.works[1], &map), "Ready to proceed");
	assert_eq!(inspector::waiting_on(&map.page.works[2], &map), "Check “Guests”");
}

#[test]
fn assignment_progress_never_counts_blocked_work_as_dispatched_or_running() {
	let mut map = WorkMap::default();

	map.page.works = vec![
		card("Sources", WorkNext::Assigned),
		card("Coverage", WorkNext::Assigned),
		card("Report", WorkNext::Waiting),
		card("Index", WorkNext::Finished),
	];

	assert_eq!(plans::progress(&map), "2 assigned, 1 waiting");
	assert_eq!(super::status(&map.page.works[0]), "Assigned");
	assert_eq!(inspector::waiting_on(&map.page.works[0], &map), "Assigned");

	map.page.works[0].next = WorkNext::Saved;

	assert_eq!(super::status(&map.page.works[0]), "Not started");
}

#[test]
fn unread_never_infers_a_reply_or_exposes_a_provisional_agent_title() {
	let mut data = tests::snapshot(&["trip"]);

	data.work_items[0].title = "New Agent".into();

	data.agents.push(Agent {
		id: "trip".into(),
		name: "New Agent".into(),
		assistant: false,
		native_thread_id: Some("thread-trip".into()),
		managed_conversation_ids: vec![],
		scheduled_wakes: vec![],
	});

	assert_eq!(work::actor_title(&data, &data.work_items[0]), "New chat");

	data.conversation_titles.insert("thread-trip".into(), "Trip dates".into());

	assert_eq!(work::actor_title(&data, &data.work_items[0]), "Trip dates");
	assert_eq!(work::owner_label(&data, "trip"), "Trip dates");

	data.agents[0].name = "Planner".into();

	assert_eq!(work::actor_title(&data, &data.work_items[0]), "Planner");
	assert_eq!(tasks::outcome_label(None), "Unread");
	assert_eq!(tasks::outcome_label(Some(&AgentDeliveryKind::Result)), "Replied");
	assert_eq!(tasks::outcome_label(Some(&AgentDeliveryKind::Failed)), "Failed");
	assert_eq!(tasks::outcome_label(Some(&AgentDeliveryKind::Stopped)), "Stopped");
	assert_eq!(tasks::outcome_label(Some(&AgentDeliveryKind::Waiting)), "Waiting");
}
