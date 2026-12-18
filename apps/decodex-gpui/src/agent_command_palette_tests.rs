//! Search navigation retains the current draft and command ownership.
use std::time::Duration;

use gpui::TestAppContext;

use crate::{
	composer_input,
	shell::agent_surface::navigation_sidebar::{
		Section,
		commands::{self, Action, AgentSurface, Command},
	},
};

fn bind_commands(cx: &mut TestAppContext) {
	cx.update(|cx| {
		composer_input::bind_keys(cx);
		AgentSurface::bind_command_keys(cx);
	});
}

#[gpui::test]
fn command_palette_stays_centered_as_the_window_and_results_resize(cx: &mut TestAppContext) {
	bind_commands(cx);

	let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

	surface.update(visual, |agent, cx| agent.visual_navigation_hierarchy(false, cx));
	visual.update(|window, cx| {
		surface.update(cx, |agent, cx| agent.open_global_commands(window, cx))
	});

	for (width, height, query) in
		[(1_220., 840., ""), (480., 360., ""), (480., 360., "unmatched-view")]
	{
		visual.simulate_resize(gpui::size(gpui::px(width), gpui::px(height)));
		surface.update(visual, |agent, cx| {
			agent.workspace.navigation.search.as_ref().unwrap().update(cx, |input, cx| {
				input.set_content(query, cx);
			});
		});
		visual.update(crate::ui_frame::draw_current_frame);
		visual.executor().advance_clock(Duration::from_millis(400));
		visual.update(crate::ui_frame::draw_frame);

		let center = visual.debug_bounds("global-command-dialog").unwrap().center();

		assert!((center.x - gpui::px(width / 2.)).abs() <= gpui::px(1.));
		assert!((center.y - gpui::px(height / 2.)).abs() <= gpui::px(1.));
	}
}

#[gpui::test]
fn command_search_reaches_work_and_keeps_the_original_input(cx: &mut TestAppContext) {
	bind_commands(cx);

	let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

	visual.simulate_resize(gpui::size(gpui::px(1_440.), gpui::px(1_000.)));
	surface.update(visual, |s, cx| {
		s.visual_workspace_fixture(cx);
		s.visual_personal_navigation(cx);
		s.composer.update(cx, |i, cx| i.set_content("Do not send this draft", cx));
		cx.notify();
	});
	visual.update(|window, cx| surface.update(cx, |s, cx| s.open_global_commands(window, cx)));
	surface.update(visual, |s, cx| {
		s.workspace
			.navigation
			.search
			.as_ref()
			.unwrap()
			.update(cx, |i, cx| i.set_content("Choose a research stack", cx));

		assert_eq!(s.global_commands(cx).len(), 1);
	});
	visual.update(crate::ui_frame::draw_current_frame);

	let result = visual.debug_bounds("global-command-result-0").unwrap();

	visual.simulate_click(result.center(), Default::default());
	surface.read_with(visual, |s, cx| {
		assert_eq!(s.workspace.work_detail.as_deref(), Some("research"));
		assert_eq!(s.composer.read(cx).content(), "Do not send this draft");
		assert!(!s.workspace.navigation.command_open);
		assert!(!s.sending);
	});
}
#[gpui::test]
fn command_keyboard_selects_a_chat_without_submitting_chat(cx: &mut TestAppContext) {
	bind_commands(cx);

	let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

	visual.simulate_resize(gpui::size(gpui::px(1_440.), gpui::px(1_000.)));
	surface.update(visual, |s, cx| {
		s.visual_workspace_fixture(cx);
		s.visual_personal_navigation(cx);
		s.composer.update(cx, |i, cx| i.set_content("Keep original input", cx));
	});
	visual.update(|window, cx| surface.update(cx, |s, cx| s.open_global_commands(window, cx)));
	surface.update(visual, |s, cx| {
		s.workspace
			.navigation
			.search
			.as_ref()
			.unwrap()
			.update(cx, |i, cx| i.set_content("Working preferences", cx))
	});
	visual.update(crate::ui_frame::draw_current_frame);
	visual.simulate_keystrokes("enter");
	surface.update(visual, |s, cx| {
		assert_eq!(s.selected.as_deref(), Some("preferences-chat"));
		assert!(!s.sending);
		assert!(!s.workspace.navigation.command_open);

		s.open_navigation_conversation("agent", cx);

		assert_eq!(s.composer.read(cx).content(), "Keep original input");
	});
}

#[gpui::test]
fn task_search_opens_the_assigned_conversation_without_sending_or_losing_a_draft(
	cx: &mut TestAppContext,
) {
	bind_commands(cx);

	let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

	visual.simulate_resize(gpui::size(gpui::px(1_440.), gpui::px(1_000.)));

	let target = "navigation-project-0-agent-1";
	let thread = format!("fixture-{target}");

	surface.update(visual, |s, cx| {
		s.visual_navigation_hierarchy(false, cx);

		let data = s.snapshot.as_mut().unwrap();

		data.agents.iter_mut().find(|a| a.id == target).unwrap().name = "Iris".into();

		data.conversation_titles.insert(thread.clone(), "Supplier review".into());
		data.assignment_previews.insert(thread, "Check inventory before Friday".into());
		s.open_navigation_conversation("navigation-project-0-agent-0", cx);
		s.composer.update(cx, |i, cx| i.set_content("Keep this draft", cx));
	});

	visual.update(|window, cx| surface.update(cx, |s, cx| s.open_global_commands(window, cx)));

	surface.update(visual, |s, cx| {
		s.workspace
			.navigation
			.search
			.as_ref()
			.unwrap()
			.update(cx, |i, cx| i.set_content("inventory", cx));

		let commands = s.global_commands(cx);

		assert_eq!(commands[0].label, "Supplier review");
		assert!(commands[0].detail.starts_with("Iris — Check inventory before Friday"));
	});

	visual.update(crate::ui_frame::draw_current_frame);
	visual.simulate_keystrokes("enter");
	surface.update(visual, |s, cx| {
		assert_eq!(s.selected.as_deref(), Some(target));
		assert!(!s.sending);

		s.open_navigation_conversation("navigation-project-0-agent-0", cx);

		assert_eq!(s.composer.read(cx).content(), "Keep this draft");
	});
}

#[gpui::test]
fn search_reveals_standalone_and_project_chats_independently(cx: &mut TestAppContext) {
	bind_commands(cx);

	let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

	visual.simulate_resize(gpui::size(gpui::px(1_440.), gpui::px(1_000.)));

	let standalone = "navigation-project-0-agent-0";
	let in_project = "navigation-project-0-agent-1";

	surface.update(visual, |s, cx| {
		s.visual_navigation_hierarchy(false, cx);

		let data = s.snapshot.as_mut().unwrap();
		let project = data.projects.iter_mut().find(|p| p.id == "navigation-project-0").unwrap();

		project.name = "No project".into();

		project.agent_ids.retain(|id| id != standalone);

		for (id, title) in [(standalone, "Standalone notes"), (in_project, "Scoped notes")] {
			data.work_items.iter_mut().find(|w| w.id == id).unwrap().title = title.into();
		}
	});

	for (id, query, destination, label) in [
		(standalone, "Standalone notes", Section::Chats, "Chats"),
		(in_project, "Scoped notes", Section::Projects, "Project: No project"),
	] {
		surface.update(visual, |s, _| {
			s.workspace
				.navigation
				.collapsed
				.extend([Section::Chats.key(), Section::Projects.key()]);
			s.workspace.navigation.projects.clear();
		});
		visual.update(|window, cx| surface.update(cx, |s, cx| s.open_global_commands(window, cx)));
		surface.update(visual, |s, cx| {
			s.workspace
				.navigation
				.search
				.as_ref()
				.unwrap()
				.update(cx, |i, cx| i.set_content(query, cx));

			assert_eq!(s.global_commands(cx)[0].detail, label);
		});
		visual.update(crate::ui_frame::draw_current_frame);
		visual.simulate_keystrokes("enter");
		surface.read_with(visual, |s, _| {
			assert_eq!(s.selected.as_deref(), Some(id));

			for section in [Section::Chats, Section::Projects] {
				assert_eq!(
					s.workspace.navigation.collapsed.contains(section.key()),
					section != destination
				);
			}

			assert_eq!(
				s.workspace.navigation.projects.contains("navigation-project-0"),
				destination == Section::Projects
			);
		});
	}
}

#[gpui::test]
fn project_command_opens_navigation_from_a_narrow_focused_chat(cx: &mut TestAppContext) {
	let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

	visual.simulate_resize(gpui::size(gpui::px(480.), gpui::px(620.)));

	surface.update_in(visual, |s, window, cx| {
		s.visual_navigation_hierarchy(false, cx);
		s.toggle_chat_fullscreen(cx);

		let chat = s.selected.clone();

		s.open_global_commands(window, cx);
		s.workspace.navigation.search.as_ref().unwrap().update(cx, |input, cx| {
			input.set_content("Decodex", cx);
		});

		let index = s
			.global_commands(cx)
			.iter()
			.position(
				|row| matches!(&row.action, Action::Project(id) if id == "navigation-project-0"),
			)
			.unwrap();

		s.run_global_command(index, window, cx);

		assert!(s.workspace_panel_layout(window).left_floating);
		assert!(s.workspace_panels(window)[0].0);
		assert_eq!(s.selected, chat);
	});
}

#[test]
fn exact_project_names_outrank_incidental_path_matches() {
	let project = |label: &str, path: &str| Command {
		label: label.into(),
		detail: path.into(),
		action: Action::Project(label.into()),
	};
	let commands = commands::ranked(
		vec![
			project("Notes", "/Decodex/notes"),
			project("Decodex tools", "/tools"),
			project("Decodex", "/workspace"),
		],
		"decodex",
	);

	assert_eq!(
		commands.iter().map(|command| command.label.as_str()).collect::<Vec<_>>(),
		["Decodex", "Decodex tools", "Notes"]
	);
}

#[gpui::test]
fn project_picker_returns_to_commands_without_changing_the_draft(cx: &mut TestAppContext) {
	bind_commands(cx);

	let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

	visual.simulate_resize(gpui::size(gpui::px(1_280.), gpui::px(920.)));
	surface.update(visual, |s, cx| {
		s.visual_navigation_hierarchy(false, cx);
		s.composer.update(cx, |input, cx| input.set_content("Keep this draft", cx));
	});
	visual.update(|window, cx| surface.update(cx, |s, cx| s.open_global_commands(window, cx)));
	surface.update(visual, |s, cx| {
		s.workspace
			.navigation
			.search
			.as_ref()
			.unwrap()
			.update(cx, |input, cx| input.set_content("New chat in project", cx));
	});
	visual.update(crate::ui_frame::draw_current_frame);
	visual.simulate_keystrokes("enter");
	surface.update(visual, |s, cx| {
		assert!(s.workspace.navigation.choose_project);
		assert!(s.workspace.navigation.command_open);
		assert!(
			s.global_commands(cx)
				.iter()
				.any(|command| matches!(command.action, Action::NewAgent(_)))
		);
	});
	visual.update(crate::ui_frame::draw_current_frame);
	visual.simulate_keystrokes("escape");
	surface.read_with(visual, |s, cx| {
		assert!(!s.workspace.navigation.choose_project);
		assert!(s.workspace.navigation.command_open);
		assert_eq!(s.composer.read(cx).content(), "Keep this draft");
		assert!(!s.sending);
	});
}

#[gpui::test]
fn keyboard_selection_accounts_for_group_headers_and_repaint_keeps_scroll(cx: &mut TestAppContext) {
	bind_commands(cx);

	let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

	visual.simulate_resize(gpui::size(gpui::px(1_280.), gpui::px(760.)));
	surface.update(visual, |s, cx| s.visual_navigation_hierarchy(false, cx));
	visual.update(|window, cx| surface.update(cx, |s, cx| s.open_global_commands(window, cx)));
	surface.update(visual, |s, cx| s.reset_command_search(true, cx));
	visual.update(crate::ui_frame::draw_current_frame);

	let last = surface.update(visual, |s, cx| s.global_commands(cx).len() - 1);

	for _ in 0..last {
		visual.simulate_keystrokes("down");
	}

	visual.update(crate::ui_frame::draw_current_frame);
	surface.read_with(visual, |s, _| assert_eq!(s.workspace.navigation.command_index, last));

	let viewport = visual.debug_bounds("global-command-results").unwrap();
	let selector = Box::leak(format!("global-command-result-{last}").into_boxed_str());
	let result = visual.debug_bounds(selector).unwrap();

	assert!(result.top() >= viewport.top());
	assert!(result.bottom() <= viewport.bottom());

	let before = surface.read_with(visual, |s, _| s.workspace.navigation.command_scroll.offset());

	assert!(before.y < gpui::px(0.));

	surface.update(visual, |s, cx| {
		s.workspace.navigation.search.as_ref().unwrap().update(cx, |_, cx| cx.notify())
	});
	visual.update(crate::ui_frame::draw_current_frame);
	surface.read_with(visual, |s, _| {
		assert_eq!(s.workspace.navigation.command_index, last);
		assert_eq!(s.workspace.navigation.command_scroll.offset(), before);
	});
}

#[gpui::test]
fn search_reveals_pinned_chats_and_project_agents_without_losing_drafts(cx: &mut TestAppContext) {
	bind_commands(cx);

	let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

	visual.simulate_resize(gpui::size(gpui::px(1_440.), gpui::px(1_000.)));
	surface.update(visual, |s, cx| {
		s.visual_navigation_overview(false, cx);
		s.open_navigation_conversation("agent", cx);
		s.composer.update(cx, |input, cx| input.set_content("Keep the original draft", cx));
	});

	for (query, id, section) in [
		("Weekly priorities 1", "chat-0", "chats"),
		("Review next steps Observability", "navigation-project-11-agent-0", "projects"),
	] {
		visual.update(|window, cx| {
			surface.update(cx, |s, cx| {
				s.workspace.navigation.collapsed.insert(Section::Projects.key());
				s.workspace.navigation.projects.clear();
				s.open_global_commands(window, cx);
			})
		});

		surface.update(visual, |s, cx| {
			s.workspace
				.navigation
				.search
				.as_ref()
				.unwrap()
				.update(cx, |input, cx| input.set_content(query, cx));

			let index = s
				.global_commands(cx)
				.iter()
				.position(
					|command| matches!(&command.action, Action::Conversation(item) if item.id == id),
				)
				.unwrap();

			s.workspace.navigation.command_index = index;
		});

		visual.update(crate::ui_frame::draw_current_frame);
		visual.simulate_keystrokes("enter");
		surface.update(visual, |s, cx| {
			assert_eq!(s.selected.as_deref(), Some(id));
			assert!(!s.workspace.navigation.collapsed.contains(section));

			if section == "projects" {
				assert!(s.workspace.navigation.projects.contains("navigation-project-11"));
			}

			assert!(!s.workspace.navigation.command_open);
			assert!(!s.sending);

			s.open_navigation_conversation("agent", cx);

			assert_eq!(s.composer.read(cx).content(), "Keep the original draft");
		});
	}
}
