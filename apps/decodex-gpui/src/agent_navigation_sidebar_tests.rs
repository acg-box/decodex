use std::{thread, time::Duration};

use gpui::{
	AppContext as _, Bounds, Context, Entity, IntoElement, ParentElement as _, Pixels, Render,
	ScrollDelta, ScrollEvent, Styled as _, TestAppContext, VisualTestContext, Window,
};

use crate::{
	shell::agent_surface::navigation_sidebar::{
		AgentStatusStyle, AgentSurface, PanelReveal, RailIdentity, RailLabel, RowFeedback, Section,
	},
	ui_theme::{
		CHROME_CONTROL_SIZE, CONTROL_SIZE, MOTION_PANEL, NAVIGATION_ACTION_SIZE, SIDEBAR_INSET,
	},
};
use decodex_protocol::{
	AgentActionDto, AgentDispatchStateDto, AgentWorkStatusDto, ConversationWorkingDirectory,
	NativeThreadCandidate,
};

fn settle(visual: &mut VisualTestContext) {
	visual.update(crate::ui_frame::draw_current_frame);
	visual.executor().advance_clock(Duration::from_millis(250));
	visual.update(crate::ui_frame::draw_frame);
}

#[gpui::test]
fn assignment_line_opens_the_same_chat_and_collapses_with_the_rail(cx: &mut TestAppContext) {
	let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

	visual.simulate_resize(gpui::size(gpui::px(1_440.), gpui::px(1_000.)));
	surface.update(visual, |s, cx| {
		s.visual_navigation_hierarchy(false, cx);
		s.snapshot.as_mut().unwrap().assignment_previews.insert(
			"fixture-navigation-project-0-agent-1".into(),
			"Compare the invoices for the last quarter and check the tax rate".into(),
		);
	});

	settle(visual);

	let row = visual
		.debug_bounds("navigation-project-navigation-project-0-navigation-project-0-agent-1")
		.unwrap();
	let detail = visual
		.debug_bounds(
			"navigation-assignment-project-navigation-project-0-navigation-project-0-agent-1",
		)
		.unwrap();
	let title = visual
		.debug_bounds(
			"initial-navigation-project-navigation-project-0-navigation-project-0-agent-1",
		)
		.unwrap();

	assert!(detail.top() >= title.bottom() && detail.bottom() <= row.bottom());
	assert!(detail.left() >= row.left() && detail.right() <= row.right());

	visual.simulate_click(detail.center(), Default::default());

	settle(visual);

	visual.simulate_mouse_move(
		gpui::point(gpui::px(900.), gpui::px(650.)),
		None,
		Default::default(),
	);
	surface.update(visual, |s, cx| {
		assert_eq!(s.selected.as_deref(), Some("navigation-project-0-agent-1"));

		s.set_navigation_sidebar_open(false);
		cx.notify();
	});
	visual.update(crate::ui_frame::draw_current_frame);

	// The sidebar uses a real monotonic clock, independent of the GPUI test executor.
	thread::sleep(Duration::from_millis(220));

	visual.update(crate::ui_frame::draw_frame);

	assert!(
		visual
			.debug_bounds(
				"navigation-assignment-project-navigation-project-0-navigation-project-0-agent-1"
			)
			.is_none()
	);
}

#[gpui::test]
fn text_only_entries_use_the_row_inset_across_sections_and_states(cx: &mut TestAppContext) {
	let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

	visual.simulate_resize(gpui::size(gpui::px(1_440.), gpui::px(1_000.)));

	let pinned = populate_timeline_inset_fixture(&surface, visual);
	let rail_center = pinned.left() + gpui::px(CONTROL_SIZE / 2.);
	let project = visual.debug_bounds("initial-project-navigation-project-0").unwrap();

	assert!((project.center().x - rail_center).abs() <= gpui::px(0.5));

	for (label, mark, visible) in [
		("label-navigation-chats-research-chat", "navigation-chats-research-chat-mark", false),
		(
			"label-navigation-project-navigation-project-0-navigation-project-0-agent-0",
			"navigation-project-navigation-project-0-navigation-project-0-agent-0-mark",
			false,
		),
		(
			"label-navigation-project-navigation-project-0-navigation-project-0-agent-1",
			"navigation-project-navigation-project-0-navigation-project-0-agent-1-mark",
			true,
		),
	] {
		let title = visual.debug_bounds(label).unwrap();

		assert!(title.left() >= pinned.left() && title.left() < rail_center);

		let mark = visual.debug_bounds(mark);

		if visible {
			let icon = mark.unwrap();

			assert!(icon.left() >= title.right());

			let edge = gpui::px(NAVIGATION_ACTION_SIZE);

			assert_eq!(icon.size, gpui::size(edge, edge));
		} else {
			assert!(mark.is_none());
		}
	}

	let row = visual
		.debug_bounds("navigation-project-navigation-project-0-navigation-project-0-agent-0")
		.unwrap();

	assert_eq!(row.size.height, gpui::px(28.));
	assert!(visual.debug_bounds("navigation-project-guide-navigation-project-0").is_none());
	assert!(visual.debug_bounds("navigation-project-back").is_none());
	assert!(visual.debug_bounds("navigation-project-switch").is_none());

	let project = visual.debug_bounds("project-header-navigation-project-1").unwrap();

	visual.simulate_click(project.center(), Default::default());

	settle(visual);

	assert!(
		visual
			.debug_bounds("navigation-project-navigation-project-0-navigation-project-0-agent-0")
			.is_some()
	);
	assert!(
		visual
			.debug_bounds("navigation-project-navigation-project-1-navigation-project-1-agent-0")
			.is_some()
	);

	let first = visual.debug_bounds("project-header-navigation-project-0").unwrap();

	visual.simulate_click(first.center(), Default::default());

	settle(visual);

	assert!(
		visual
			.debug_bounds("navigation-project-navigation-project-0-navigation-project-0-agent-0")
			.is_none()
	);
	assert!(
		visual
			.debug_bounds("navigation-project-navigation-project-1-navigation-project-1-agent-0")
			.is_some()
	);

	surface.read_with(visual, |s, cx| {
		assert!(!s.workspace.navigation.projects.contains("navigation-project-0"));
		assert!(s.workspace.navigation.projects.contains("navigation-project-1"));
		assert_eq!(s.selected.as_deref(), Some("navigation-project-0-agent-0"));
		assert_eq!(s.composer.read(cx).content(), "Keep this project draft");
		assert!(!s.sending);
	});
}

fn populate_timeline_inset_fixture(
	surface: &Entity<AgentSurface>,
	visual: &mut VisualTestContext,
) -> Bounds<Pixels> {
	surface.update(visual, |s, cx| {
		s.visual_navigation_hierarchy(false, cx);

		let snapshot = s.snapshot.as_mut().unwrap();
		let completed = snapshot
			.work_items
			.iter_mut()
			.find(|work| work.id == "navigation-project-0-agent-0")
			.unwrap();

		completed.status = AgentWorkStatusDto::Resolved;

		let completed = completed.clone();
		let result = s.handoffs.item_for(snapshot, &completed).unwrap();

		s.handoffs.acknowledge(&result.work, &result.key, snapshot);

		snapshot
			.work_items
			.iter_mut()
			.find(|work| work.id == "navigation-project-0-agent-1")
			.unwrap()
			.dispatch_state = AgentDispatchStateDto::Running;

		s.composer.update(cx, |input, cx| input.set_content("Keep this project draft", cx));
	});

	settle(visual);

	let entries = [
		"navigation-command-entry",
		"navigation-section-assistant",
		"navigation-automations",
		"navigation-section-pin",
		"navigation-section-projects",
		"navigation-section-chats",
		"codex-conversations",
		"archive-browser",
	]
	.map(|id| visual.debug_bounds(id).unwrap());

	for [above, below] in entries.array_windows() {
		assert!(above.bottom() <= below.top(), "{above:?} must be above {below:?}");
	}

	let [_, assistant, automations, pinned, _, _, codex, archived] = entries;

	assert_eq!(assistant.bottom(), automations.top());
	assert_eq!(
		pinned.top() - automations.bottom(),
		gpui::px(crate::ui_theme::NAVIGATION_UTILITY_GAP)
	);
	assert_eq!(codex.bottom(), archived.top());

	pinned
}

#[gpui::test]
fn sidebar_result_dot_clears_after_opening_and_loading_the_conversation(cx: &mut TestAppContext) {
	let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

	visual.simulate_resize(gpui::size(gpui::px(1_440.), gpui::px(1_000.)));

	surface.update(visual, |s, cx| {
		s.visual_navigation_hierarchy(false, cx);

		s.snapshot
			.as_mut()
			.unwrap()
			.work_items
			.iter_mut()
			.find(|work| work.id == "research-chat")
			.unwrap()
			.status = AgentWorkStatusDto::Resolved;
	});

	settle(visual);

	let mark = "navigation-chats-research-chat-mark";
	let title = "label-navigation-chats-research-chat";
	let origin = visual.debug_bounds(title).unwrap().left();

	assert!(visual.debug_bounds(mark).is_some());

	let row = visual.debug_bounds("navigation-chats-research-chat").unwrap();

	visual.simulate_click(row.center(), Default::default());

	settle(visual);

	assert!(visual.debug_bounds(mark).is_some());

	surface.update(visual, |s, cx| {
		assert_eq!(s.selected.as_deref(), Some("research-chat"));
		assert!(s.acknowledge_open_handoff("research-chat"));

		cx.notify();
	});

	settle(visual);

	assert!(visual.debug_bounds(mark).is_none());
	assert_eq!(visual.debug_bounds(title).unwrap().left(), origin);
}

fn show_actions(visual: &mut VisualTestContext, row: &'static str) {
	visual.update(crate::ui_frame::draw_current_frame);

	let row = visual.debug_bounds(row).unwrap();

	visual.simulate_mouse_move(row.center(), None, Default::default());
	visual.update(crate::ui_frame::draw_current_frame);

	thread::sleep(MOTION_PANEL + Duration::from_millis(30));

	visual.update(crate::ui_frame::draw_frame);
}

fn open_actions(visual: &mut VisualTestContext, selector: &'static str) {
	visual.update(crate::ui_frame::draw_current_frame);

	let actions = visual.debug_bounds(selector).unwrap();

	visual.simulate_click(actions.center(), Default::default());
	visual.update(crate::ui_frame::draw_current_frame);
}

#[gpui::test]
fn folding_categories_preserves_open_projects_and_the_current_editor(cx: &mut TestAppContext) {
	let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

	visual.simulate_resize(gpui::size(gpui::px(1_440.), gpui::px(1_000.)));
	surface.update(visual, |s, cx| {
		s.visual_navigation_hierarchy(false, cx);
		s.workspace.navigation.projects.insert("navigation-project-1".into());
		s.composer.update(cx, |input, cx| input.set_content("Keep the current editor", cx));
	});

	settle(visual);

	let heading = visual.debug_bounds("navigation-section-projects").unwrap();

	visual.simulate_click(heading.center(), Default::default());

	settle(visual);

	assert!(visual.debug_bounds("project-header-navigation-project-0").is_none());
	assert!(visual.debug_bounds("navigation-chats-research-chat").is_some());

	let heading = visual.debug_bounds("navigation-section-projects").unwrap();

	visual.simulate_click(heading.center(), Default::default());

	settle(visual);

	assert!(
		visual
			.debug_bounds("navigation-project-navigation-project-0-navigation-project-0-agent-0")
			.is_some()
	);
	assert!(
		visual
			.debug_bounds("navigation-project-navigation-project-1-navigation-project-1-agent-0")
			.is_some()
	);

	surface.read_with(visual, |s, cx| {
		assert!(s.workspace.navigation.projects.contains("navigation-project-0"));
		assert!(s.workspace.navigation.projects.contains("navigation-project-1"));
		assert_eq!(s.selected.as_deref(), Some("navigation-project-0-agent-0"));
		assert_eq!(s.composer.read(cx).content(), "Keep the current editor");
		assert!(!s.sending);
	});
}

#[gpui::test]
fn switching_conversations_preserves_other_open_projects_and_each_draft(cx: &mut TestAppContext) {
	let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

	visual.simulate_resize(gpui::size(gpui::px(1_440.), gpui::px(1_000.)));
	surface.update(visual, |s, cx| {
		s.visual_navigation_hierarchy(false, cx);
		s.workspace.navigation.projects.insert("navigation-project-1".into());
		s.open_navigation_conversation("navigation-project-0-agent-0", cx);
		s.composer.update(cx, |input, cx| input.set_content("Project zero draft", cx));
	});

	settle(visual);

	let other = visual
		.debug_bounds("navigation-project-navigation-project-1-navigation-project-1-agent-0")
		.unwrap();

	visual.simulate_click(other.center(), Default::default());

	settle(visual);

	surface.update(visual, |s, cx| {
		assert_eq!(s.selected.as_deref(), Some("navigation-project-1-agent-0"));
		assert!(s.composer.read(cx).content().is_empty());

		s.composer.update(cx, |input, cx| input.set_content("Project one draft", cx));
	});

	let original = visual
		.debug_bounds("navigation-project-navigation-project-0-navigation-project-0-agent-0")
		.unwrap();

	visual.simulate_click(original.center(), Default::default());

	settle(visual);

	surface.read_with(visual, |s, cx| {
		assert_eq!(s.selected.as_deref(), Some("navigation-project-0-agent-0"));
		assert_eq!(s.composer.read(cx).content(), "Project zero draft");
		assert!(s.workspace.navigation.projects.contains("navigation-project-0"));
		assert!(s.workspace.navigation.projects.contains("navigation-project-1"));
		assert!(!s.sending);
	});
}

#[gpui::test]
fn metadata_tooltip_stays_beside_the_row_and_cannot_cover_its_actions(cx: &mut TestAppContext) {
	let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

	visual.simulate_resize(gpui::size(gpui::px(1_440.), gpui::px(1_000.)));
	surface.update(visual, |s, cx| {
		s.visual_workspace_fixture(cx);
		s.visual_personal_navigation(cx);
		cx.notify();
	});
	visual.update(crate::ui_frame::draw_current_frame);

	let row = visual.debug_bounds("navigation-chats-research-chat").unwrap();
	let actions = visual.debug_bounds("navigation-actions-chats-research-chat").unwrap();

	visual.simulate_mouse_move(
		gpui::point(row.left() + gpui::px(24.), row.center().y),
		None,
		Default::default(),
	);
	visual.run_until_parked();
	visual.executor().advance_clock(Duration::from_secs(1));
	visual.run_until_parked();
	visual.update(crate::ui_frame::draw_current_frame);

	let tooltip = visual.debug_bounds("hover-hint-surface").unwrap();

	assert_eq!(tooltip.left(), row.left());
	assert_eq!(tooltip.top(), row.bottom() + gpui::px(crate::ui_theme::POPOVER_GAP));
	assert!(tooltip.intersect(&actions).is_empty());
}

#[gpui::test]
fn assistant_entry_opens_the_same_conversation_and_preserves_each_draft(cx: &mut TestAppContext) {
	let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

	visual.simulate_resize(gpui::size(gpui::px(1_440.), gpui::px(1_000.)));
	surface.update(visual, |s, cx| {
		s.visual_workspace_fixture(cx);
		s.visual_personal_navigation(cx);
		s.open_navigation_conversation("agent", cx);
		s.composer.update(cx, |i, cx| i.set_content("Assistant draft", cx));
		s.open_navigation_conversation("research-chat", cx);
		s.composer.update(cx, |i, cx| i.set_content("Research draft", cx));
	});

	settle(visual);

	let home = visual.debug_bounds("navigation-section-assistant").unwrap();

	visual.simulate_mouse_move(home.center(), None, Default::default());

	settle(visual);

	assert!(visual.debug_bounds("navigation-heading-actions-assistant").is_none());
	assert!(visual.debug_bounds("navigation-chevron-assistant").is_none());
	assert!(visual.debug_bounds("navigation-chats-agent").is_none());

	visual.simulate_click(home.center(), Default::default());
	surface.update(visual, |s, cx| {
		assert_eq!(s.selected.as_deref(), Some("agent"));
		assert_eq!(s.composer.read(cx).content(), "Assistant draft");

		s.open_assistant(cx);

		assert_eq!(s.selected.as_deref(), Some("agent"));

		s.open_navigation_conversation("research-chat", cx);

		assert_eq!(s.composer.read(cx).content(), "Research draft");
		assert!(!s.sending);
	});
}

#[gpui::test]
fn native_pins_route_registered_and_external_threads_without_changing_scope(
	cx: &mut TestAppContext,
) {
	let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

	visual.simulate_resize(gpui::size(gpui::px(1_440.), gpui::px(1_000.)));

	surface.update(visual, |s, cx| {
		s.visual_workspace_fixture(cx);
		s.visual_personal_navigation(cx);

		s.workspace.work_detail = None;

		s.composer.update(cx, |i, cx| i.set_content("Keep the selected draft", cx));

		s.workspace.navigation.pins.rows = Some(
			["fixture-research-chat", "external"]
				.map(|id| NativeThreadCandidate {
					project: None,
					thread_id: id.into(),
					title: id.into(),
					preview: None,
					updated_at_micros: 0,
				})
				.to_vec(),
		);

		cx.notify();
	});

	settle(visual);

	let heading = visual.debug_bounds("navigation-section-pin").unwrap();

	visual.simulate_click(heading.center(), Default::default());

	settle(visual);

	assert!(visual.debug_bounds("navigation-chats-research-chat").is_some());

	let external = visual.debug_bounds("navigation-pin-external").unwrap();
	let origin = visual.debug_bounds("label-navigation-chats-research-chat").unwrap().left();

	assert_eq!(visual.debug_bounds("label-navigation-pin-external").unwrap().left(), origin);

	visual.simulate_mouse_move(external.center(), None, Default::default());

	settle(visual);

	assert_eq!(visual.debug_bounds("label-navigation-pin-external").unwrap().left(), origin);

	for id in [
		"navigation-pin-pin-external",
		"navigation-archive-pin-external",
		"navigation-delete-pin-external",
	] {
		let button = visual.debug_bounds(id).expect("pinned row action");

		assert_eq!(button.size.width, button.size.height);
	}

	let count = surface.read_with(visual, |s, _| s.snapshot.as_ref().unwrap().work_items.len());

	visual.simulate_click(external.center(), Default::default());
	surface.read_with(visual, |s, cx| {
		assert!(s.workspace.registration.is_some());
		assert_eq!(s.snapshot.as_ref().unwrap().work_items.len(), count);
		assert_eq!(s.selected.as_deref(), Some("agent"));
		assert_eq!(s.composer.read(cx).content(), "Keep the selected draft");
	});

	let registered = visual.debug_bounds("navigation-pin-research-chat").unwrap();

	visual.simulate_click(registered.center(), Default::default());
	surface.read_with(visual, |s, _| assert_eq!(s.selected.as_deref(), Some("research-chat")));
}

#[gpui::test]
fn opening_an_empty_chat_editor_does_not_publish_or_create_a_conversation(cx: &mut TestAppContext) {
	let surface = cx.new(AgentSurface::new);

	surface.update(cx, |s, cx| {
		s.visual_workspace_fixture(cx);
		s.visual_personal_navigation(cx);

		let count = s.snapshot.as_ref().unwrap().work_items.len();

		s.new_project_agent(None, cx);

		let draft = s.selected.clone().unwrap();

		assert!(s.is_new_conversation());
		assert!(!s.navigation_items(cx).iter().any(|item| item.id == draft));

		s.new_project_agent(None, cx);

		assert_eq!(s.selected.as_ref(), Some(&draft));
		assert_eq!(s.snapshot.as_ref().unwrap().work_items.len(), count);
		assert!(!s.sending);

		let action = s.build_submission("First submitted content", cx).unwrap();

		assert!(matches!(action, AgentActionDto::NewConversation{
			project_id: None, work_id, ..
		} if work_id.as_str() == draft));
	});
}

#[gpui::test]
fn chats_add_opens_a_folder_picker_and_fits_long_paths_within_the_chat(cx: &mut TestAppContext) {
	let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

	visual.simulate_resize(gpui::size(gpui::px(1_000.), gpui::px(760.)));

	surface.update(visual, |s, cx| {
		s.visual_navigation_hierarchy(false, cx);

		// Keep the picker in place when switching from the fixture's project to a fresh chat.
		s.workspace.agent_tree_visible = false;
	});

	show_actions(visual, "navigation-section-chats");

	let add = visual.debug_bounds("navigation-create-chat").unwrap();

	visual.simulate_click(add.center(), Default::default());

	settle(visual);

	let folder = visual.debug_bounds("choose-chat-folder").unwrap();
	let project = visual.debug_bounds("workspace-picker-trigger").unwrap();

	assert!(project.bottom() <= folder.top());
	assert!(visual.debug_bounds("clear-chat-folder").is_none());

	let long = format!("/workspace/{}{}", "parent/".repeat(18), "longname".repeat(20));

	visual.simulate_click(folder.center(), Default::default());
	visual.simulate_path_prompt_response(|options| {
		assert!(options.directories && !options.files && !options.multiple);

		Some(vec![std::path::PathBuf::from(&long)])
	});
	visual.run_until_parked();

	settle(visual);

	let chat = visual.debug_bounds("conversation-start").unwrap();
	let folder = visual.debug_bounds("choose-chat-folder").unwrap();
	let reset = visual.debug_bounds("clear-chat-folder").unwrap();

	assert!(folder.left() >= chat.left() && reset.right() <= chat.right());
	assert!(folder.right() <= reset.left() && folder.size.width <= gpui::px(180.));

	surface.update(visual, |s, cx| {
		assert!(matches!(s.build_submission("Hello", cx).unwrap(), AgentActionDto::NewConversation{ project_id: None, cwd: Some(cwd), .. } if cwd.as_str() == long));
	});

	let scope = visual.debug_bounds("workspace-picker-trigger").unwrap();

	visual.simulate_click(scope.center(), Default::default());

	settle(visual);

	let project = visual.debug_bounds("workspace-choice-navigation-project-0").unwrap();

	visual.simulate_click(project.center(), Default::default());

	settle(visual);

	surface.update(visual, |s, cx| {
		assert!(matches!(s.build_submission("Hello", cx).unwrap(), AgentActionDto::NewConversation{ project_id: Some(project), cwd: Some(cwd), .. } if project.as_str() == "navigation-project-0" && cwd.as_str() == long));
	});

	let reset = visual.debug_bounds("clear-chat-folder").unwrap();

	visual.simulate_click(reset.center(), Default::default());

	settle(visual);

	assert!(visual.debug_bounds("clear-chat-folder").is_none());

	surface.read_with(visual, |s, _| assert!(s.draft_chat_folder().is_none()));
}

#[gpui::test]
fn project_creation_controls_reuse_a_distinct_draft_for_each_project(cx: &mut TestAppContext) {
	let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

	surface.update(visual, |s, cx| {
		s.visual_workspace_fixture(cx);

		let count = s.snapshot.as_ref().unwrap().work_items.len();

		s.new_project_agent(Some("alpha"), cx);

		let alpha = s.selected.clone();
		let folder = ConversationWorkingDirectory::new("/chosen/alpha").unwrap();

		s.draft_profiles.chat_folders.insert(alpha.clone().unwrap(), folder.clone());
		s.composer.update(cx, |i, cx| i.set_content("Alpha draft", cx));
		s.new_project_agent(Some("beta"), cx);

		let beta = s.selected.clone();

		assert_ne!(alpha, beta);
		assert!(s.draft_chat_folder().is_none());
		assert!(s.composer.read(cx).content().is_empty());

		s.composer.update(cx, |i, cx| i.set_content("Beta draft", cx));
		s.new_project_agent(Some("alpha"), cx);
		s.new_project_agent(Some("alpha"), cx);

		assert_eq!(s.selected, alpha);
		assert!(matches!(s.build_submission("Continue", cx).unwrap(), AgentActionDto::NewConversation{ project_id: Some(project), cwd: Some(cwd), .. } if project.as_str() == "alpha" && cwd == folder));
		assert_eq!(s.composer.read(cx).content(), "Alpha draft");
		assert_eq!(s.workspace.new_conversation_workspace.as_deref(), Some("alpha"));

		s.new_project_agent(Some("beta"), cx);

		assert_eq!(s.selected, beta);
		assert!(s.draft_chat_folder().is_none());
		assert_eq!(s.composer.read(cx).content(), "Beta draft");
		assert_eq!(s.snapshot.as_ref().unwrap().work_items.len(), count);
		assert!(!s.sending);
	});
}

#[gpui::test]
fn delete_requires_confirmation_and_outside_click_keeps_the_original_draft(
	cx: &mut TestAppContext,
) {
	let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

	visual.simulate_resize(gpui::size(gpui::px(1_440.), gpui::px(1_000.)));

	surface.update(visual, |s, cx| {
		s.visual_workspace_fixture(cx);
		s.visual_personal_navigation(cx);

		s.workspace.work_detail = None;

		s.composer.update(cx, |i, cx| i.set_content("Keep my draft", cx));
		cx.notify();
	});

	visual.update(crate::ui_frame::draw_current_frame);

	show_actions(visual, "navigation-chats-research-chat");

	let row = visual.debug_bounds("navigation-chats-research-chat").unwrap();
	let before = visual.debug_bounds("navigation-delete-chats-research-chat").unwrap();

	visual.simulate_click(before.center(), Default::default());
	visual.update(crate::ui_frame::draw_current_frame);

	assert_eq!(visual.debug_bounds("navigation-chats-research-chat").unwrap(), row);
	assert_eq!(visual.debug_bounds("navigation-delete-chats-research-chat"), Some(before));

	surface.read_with(visual, |s, cx| {
		assert!(s.workspace.navigation.confirm_delete);
		assert_eq!(s.workspace.navigation.menu.as_deref(), Some("chats-research-chat"));
		assert!(s.workspace.navigation.mutation.is_none());
		assert_eq!(s.composer.read(cx).content(), "Keep my draft");
	});

	let outside = visual.debug_bounds("navigation-section-pin").unwrap();

	visual.simulate_click(outside.center(), Default::default());
	surface.read_with(visual, |s, cx| {
		assert!(!s.workspace.navigation.confirm_delete);
		assert_eq!(s.composer.read(cx).content(), "Keep my draft");
	});
}

#[gpui::test]
fn archive_error_stays_with_the_conversation_that_requested_it(cx: &mut TestAppContext) {
	let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

	visual.simulate_resize(gpui::size(gpui::px(1_440.), gpui::px(1_000.)));
	surface.update(visual, |s, cx| s.visual_navigation_overview(false, cx));

	settle(visual);

	let footer = visual.debug_bounds("archive-browser").unwrap();

	surface.update(visual, |s, cx| {
		s.workspace.navigation.feedback = Some(RowFeedback::error(
			"chats-chat-0",
			"Archive conversation",
			"Another Codex client has this conversation open. Close it there and try again.",
		));

		cx.notify();
	});

	settle(visual);

	let owner = visual.debug_bounds("navigation-chats-chat-0").unwrap();
	let notice = visual.debug_bounds("navigation-feedback-chats-chat-0").unwrap();
	let next = visual.debug_bounds("navigation-chats-chat-1").unwrap();

	assert_eq!(notice.top(), owner.bottom());
	assert!(next.top() >= notice.bottom());
	assert_eq!(visual.debug_bounds("archive-browser"), Some(footer));

	visual.update(|window, cx| surface.update(cx, |s, cx| s.toggle_workspace_sidebar(window, cx)));
	visual.update(crate::ui_frame::draw_current_frame);

	thread::sleep(MOTION_PANEL + Duration::from_millis(40));

	visual.update(crate::ui_frame::draw_frame);

	assert_eq!(
		visual.debug_bounds("navigation-feedback-chats-chat-0").unwrap().size.height,
		notice.size.height
	);
	assert_eq!(visual.debug_bounds("navigation-chats-chat-1").unwrap().top(), next.top());
}

#[gpui::test]
fn long_sections_scroll_below_the_fixed_primary_navigation(cx: &mut TestAppContext) {
	let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

	visual.simulate_resize(gpui::size(gpui::px(1_440.), gpui::px(500.)));
	surface.update(visual, |s, cx| {
		s.visual_navigation_overview(false, cx);
		cx.notify();
	});

	settle(visual);

	assert!(visual.debug_bounds("navigation-section-recent").is_none());
	assert!(visual.debug_bounds("navigation-chats-chat-0").is_some());

	let latest = visual.debug_bounds("navigation-chats-chat-0").unwrap();
	let older = visual.debug_bounds("navigation-chats-chat-1").unwrap();

	assert_eq!(latest.size.height, gpui::px(28.));
	assert_eq!(older.top() - latest.top(), gpui::px(28.));

	let search = visual.debug_bounds("navigation-command-entry").unwrap();
	let archived = visual.debug_bounds("archive-browser").unwrap();
	let assistant = visual.debug_bounds("navigation-section-assistant").unwrap();
	let automations = visual.debug_bounds("navigation-automations").unwrap();
	let pinned = visual.debug_bounds("navigation-section-pin").unwrap();

	visual.simulate_event(ScrollEvent {
		position: pinned.center(),
		delta: ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-350.))),
		..Default::default()
	});
	visual.update(crate::ui_frame::draw_current_frame);

	assert!(visual.debug_bounds("navigation-chats-chat-0").unwrap().top() < latest.top());
	assert_eq!(visual.debug_bounds("navigation-section-assistant"), Some(assistant));
	assert_eq!(visual.debug_bounds("navigation-automations"), Some(automations));
	assert_eq!(visual.debug_bounds("navigation-command-entry"), Some(search));
	assert_eq!(visual.debug_bounds("archive-browser"), Some(archived));
}

#[gpui::test]
fn creation_actions_share_hover_footprints_and_footer_alignment(cx: &mut TestAppContext) {
	let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

	visual.simulate_resize(gpui::size(gpui::px(1_440.), gpui::px(1_000.)));
	surface.update(visual, |s, cx| s.visual_navigation_hierarchy(false, cx));

	settle(visual);

	let category = visual.debug_bounds("navigation-section-label-projects").unwrap();
	let footer = visual.debug_bounds("archive-browser-label").unwrap();

	assert_eq!(category.left(), footer.left());

	let width = 2. * CHROME_CONTROL_SIZE;

	for (row_id, actions_id, label_id) in [
		(
			"navigation-section-chats",
			"navigation-heading-actions-chats",
			"navigation-section-label-chats",
		),
		(
			"navigation-section-projects",
			"navigation-heading-actions-projects",
			"navigation-section-label-projects",
		),
		(
			"project-header-navigation-project-0",
			"navigation-project-actions-navigation-project-0",
			"label-project-navigation-project-0",
		),
	] {
		let before = visual.debug_bounds(label_id).unwrap();

		assert_eq!(visual.debug_bounds(actions_id).unwrap().size.width, gpui::px(0.));

		let row = visual.debug_bounds(row_id).unwrap();

		visual.simulate_mouse_move(row.center(), None, Default::default());
		visual.update(crate::ui_frame::draw_current_frame);

		thread::sleep(MOTION_PANEL + Duration::from_millis(30));

		visual.update(crate::ui_frame::draw_frame);

		let actions = visual.debug_bounds(actions_id).unwrap();
		let shown = visual.debug_bounds(label_id).unwrap();

		assert_eq!(actions.size.width, gpui::px(width));
		assert_eq!(shown.left(), before.left());
		assert_eq!(before.size.width - shown.size.width, gpui::px(width));

		visual.simulate_mouse_move(
			gpui::point(gpui::px(1_000.), gpui::px(450.)),
			None,
			Default::default(),
		);
		visual.update(crate::ui_frame::draw_current_frame);

		thread::sleep(MOTION_PANEL + Duration::from_millis(30));

		visual.update(crate::ui_frame::draw_frame);

		assert_eq!(visual.debug_bounds(actions_id).unwrap().size.width, gpui::px(0.));
		assert_eq!(visual.debug_bounds(label_id), Some(before));
	}

	surface.read_with(visual, |s, _| {
		assert_eq!(s.selected.as_deref(), Some("navigation-project-0-agent-0"))
	});
}

#[gpui::test]
fn project_delete_confirmation_keeps_its_target_and_cancels_outside(cx: &mut TestAppContext) {
	let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

	visual.simulate_resize(gpui::size(gpui::px(1_440.), gpui::px(1_000.)));
	surface.update(visual, |s, cx| s.visual_navigation_hierarchy(false, cx));

	settle(visual);
	show_actions(visual, "project-header-navigation-project-0");

	let selector = "navigation-delete-project-navigation-project-0";
	let before = visual.debug_bounds(selector).unwrap();

	open_actions(visual, selector);

	assert_eq!(visual.debug_bounds(selector), Some(before));
	assert!(visual.debug_bounds("project-action-content").is_none());

	surface.read_with(visual, |s, _| {
		assert!(s.workspace.navigation.confirm_delete);
		assert!(s.workspace.navigation.confirm_started.is_some());
		assert!(s.workspace.navigation.mutation.is_none());
	});

	open_actions(visual, "navigation-section-pin");

	surface.read_with(visual, |s, _| {
		assert!(!s.workspace.navigation.confirm_delete);
		assert!(s.workspace.navigation.menu.is_none());
		assert!(
			s.snapshot.as_ref().unwrap().projects.iter().any(|p| p.id == "navigation-project-0")
		);
		assert_eq!(s.selected.as_deref(), Some("navigation-project-0-agent-0"));
	});
}

#[gpui::test]
fn deleted_project_moves_chats_and_current_draft_without_changing_the_editor(
	cx: &mut TestAppContext,
) {
	let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

	visual.simulate_resize(gpui::size(gpui::px(1_440.), gpui::px(1_000.)));

	surface.update(visual, |s, cx| {
		s.visual_navigation_hierarchy(false, cx);
		s.workspace.navigation.collapsed.insert(Section::Chats.key());
		s.new_project_agent(Some("navigation-project-0"), cx);
		s.composer.update(cx, |input, cx| input.set_content("Keep unsent input", cx));

		let before = s.snapshot.as_ref().unwrap().work_items.clone();

		s.detach_navigation_project("navigation-project-0", cx);

		assert_eq!(s.snapshot.as_ref().unwrap().work_items, before);
		assert_eq!(s.workspace.new_conversation_workspace, None);
		assert_eq!(s.composer.read(cx).content(), "Keep unsent input");
		assert!(
			s.navigation_items(cx)
				.iter()
				.filter(|i| i.id.starts_with("navigation-project-0-"))
				.all(|i| i.project.is_none())
		);
	});

	settle(visual);

	assert!(visual.debug_bounds("project-header-navigation-project-0").is_none());
	assert!(visual.debug_bounds("navigation-chats-navigation-project-0-agent-0").is_some());
}

#[gpui::test]
fn the_same_initial_anchors_the_revealed_suffix_through_reversal(cx: &mut TestAppContext) {
	struct Probe(bool, f32);

	impl Render for Probe {
		fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
			let reveal = PanelReveal::new(self.0, self.1, 40., 240.);

			gpui::div()
				.relative()
				.w(gpui::px(self.1))
				.h(gpui::px(28.))
				.overflow_hidden()
				.child(reveal.viewport.anchor())
				.child(
					gpui::div()
						.flex()
						.w(gpui::px(reveal.content_width))
						.h_full()
						.px(gpui::px(SIDEBAR_INSET))
						.child(RailLabel {
							id: "test".into(),
							title: "Workshop".into(),
							reveal,
							scroll: false,
							identity: RailIdentity::Conversation(AgentStatusStyle::Quiet),
						}),
				)
		}
	}

	let (view, visual) = cx.add_window_view(|_, _| Probe(false, 40.));

	visual.update(crate::ui_frame::draw_current_frame);

	let compact = visual.debug_bounds("initial-test").unwrap();

	for (opening, width) in [(true, 52.), (true, 155.), (false, 85.), (true, 240.), (false, 41.)] {
		view.update(visual, |v, cx| {
			*v = Probe(opening, width);

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		let mark = visual.debug_bounds("initial-test").unwrap();
		let suffix = visual.debug_bounds("suffix-test").unwrap();

		assert_eq!(mark, compact);
		assert_eq!(suffix.left(), mark.right());
	}
}

#[gpui::test]
fn compact_sidebar_fully_covers_labels_and_centers_the_shared_icon_column(cx: &mut TestAppContext) {
	let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

	visual.simulate_resize(gpui::size(gpui::px(1_400.), gpui::px(1_000.)));
	visual.simulate_mouse_move(
		gpui::point(gpui::px(1_000.), gpui::px(800.)),
		None,
		Default::default(),
	);
	surface.update(visual, |s, cx| s.visual_navigation_hierarchy(true, cx));

	settle(visual);

	let rail = visual.debug_bounds("workspace-navigation-pane").unwrap();
	let right = rail.right() - gpui::px(SIDEBAR_INSET);

	for (label, icon) in [
		("navigation-section-label-pin", "navigation-heading-icon-pin"),
		("navigation-section-label-projects", "navigation-heading-icon-projects"),
		("navigation-section-label-chats", "navigation-heading-icon-chats"),
	] {
		assert!(visual.debug_bounds(label).unwrap().left() >= right);
		assert_eq!(visual.debug_bounds(icon).unwrap().center().x, rail.center().x);
	}

	let ids = [
		"navigation-section-assistant",
		"navigation-automations",
		"navigation-section-pin",
		"navigation-section-projects",
		"project-header-navigation-project-0",
		"navigation-project-navigation-project-0-navigation-project-0-agent-0",
		"navigation-section-chats",
		"navigation-chats-research-chat",
		"codex-conversations",
		"archive-browser",
	];
	let positions =
		|v: &mut VisualTestContext| ids.map(|id| v.debug_bounds(id).unwrap().center().y);
	let compact_positions = positions(visual);
	let [assistant, automations, pinned, .., codex, archived] = compact_positions;

	assert!(assistant < automations && automations < pinned);
	assert!(codex < archived);
	assert!(visual.debug_bounds("navigation-section-label-assistant").unwrap().left() >= right);

	for name in ["suffix-project-navigation-project-0", "suffix-navigation-chats-research-chat"] {
		assert!(visual.debug_bounds(name).is_none(), "{name} leaks into the compact rail");
	}

	let command = visual.debug_bounds("navigation-command-entry").unwrap();

	assert_eq!(command.center().x, rail.center().x);
	assert_eq!(command.size.width, gpui::px(crate::ui_theme::CONTROL_SIZE));

	for initial in
		["initial-project-navigation-project-0", "initial-navigation-chats-research-chat"]
	{
		let mark = visual.debug_bounds(initial).unwrap();

		assert!((mark.center().x - rail.center().x).abs() <= gpui::px(0.5));
		assert!(mark.right() <= right);
	}

	surface.update(visual, |s, cx| {
		s.workspace.sidebar_visible = true;

		cx.notify();
	});

	settle(visual);

	thread::sleep(MOTION_PANEL + Duration::from_millis(40));

	visual.update(crate::ui_frame::draw_frame);

	assert_eq!(positions(visual), compact_positions);

	for (id, row) in [
		("navigation-heading-icon-pin", "navigation-section-pin"),
		("navigation-heading-icon-projects", "navigation-section-projects"),
		("navigation-heading-icon-chats", "navigation-section-chats"),
	] {
		let icon = visual.debug_bounds(id).unwrap();

		assert_eq!(icon.center().x, rail.center().x);
		assert_eq!(icon.center().y, visual.debug_bounds(row).unwrap().center().y);
	}

	assert!(visual.debug_bounds("initial-project-navigation-project-0").is_some());
	assert!(visual.debug_bounds("initial-navigation-chats-research-chat").is_some());
}

#[gpui::test]
fn empty_project_does_not_leave_a_blank_row_in_the_compact_rail(cx: &mut TestAppContext) {
	let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

	visual.simulate_resize(gpui::size(gpui::px(1_400.), gpui::px(1_000.)));

	surface.update(visual, |s, cx| {
		s.visual_navigation_hierarchy(true, cx);

		let projects = &mut s.snapshot.as_mut().unwrap().projects;
		let mut empty = projects[0].clone();

		empty.id = "navigation-empty".into();
		empty.name = "Empty project".into();

		empty.agent_ids.clear();
		projects.push(empty);
		s.workspace.navigation.projects.insert("navigation-empty".into());
	});

	settle(visual);

	let selector = "navigation-project-group-navigation-empty";

	assert_eq!(visual.debug_bounds(selector).unwrap().size.height, gpui::px(28.));

	surface.update(visual, |s, cx| {
		s.workspace.sidebar_visible = true;

		cx.notify();
	});

	settle(visual);

	assert_eq!(visual.debug_bounds(selector).unwrap().size.height, gpui::px(28.));

	surface.read_with(visual, |s, _| {
		assert!(s.workspace.navigation.projects.contains("navigation-empty"));
	});
}
