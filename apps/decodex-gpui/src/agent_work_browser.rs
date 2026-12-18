//! Work discovery is separate from the list of open conversations.
use crate::ui_theme::typography;
use std::{cell::Cell, cmp::Reverse, collections::BTreeSet, rc::Rc};

use gpui::{
	AnyElement, AppContext as _, Bounds, Div, Focusable, KeyDownEvent, MouseDownEvent,
	PathPromptOptions, Pixels, Stateful, Window, prelude::FluentBuilder as _,
};
use tokio::runtime::Builder;

use crate::{
	shell::{
		agent_surface::{
			AgentActionDto, AgentSurface, ComposerInput, Context, Entity, InteractiveElement,
			IntoElement, ParentElement, Role, SharedString, StatefulInteractiveElement, Styled,
			graph,
		},
		workspace_symbols::{self, Symbol},
	},
	ui_motion::{self, HoverHint as _, SmoothControl as _},
	ui_theme::{self, BODY_SIZE, CONTROL_SIZE, ERROR, HOVER_FILL, TEXT_MUTED},
};
use decodex_protocol::{
	AgentClient, AgentCommandResponse, ConversationReasoningEffort, EntityId, IdempotencyKey,
	ProjectDto, WireText,
};

struct WorkRow {
	id: String,
	title: String,
	assignment: Option<String>,
	workspace: String,
	status: String,
	color: u32,
	native: Option<(String, String)>,
}

impl AgentSurface {
	pub(super) fn new_work_search(cx: &mut Context<Self>) -> Entity<ComposerInput> {
		let input = cx.new(|cx| {
			ComposerInput::with_placeholder(
				46,
				"Search…",
				"Search chats, Work and project Agents",
				cx,
			)
		});

		cx.observe(&input, |_, _, cx| cx.notify()).detach();

		input
	}

	pub(super) fn is_new_conversation(&self) -> bool {
		self.workspace.new_conversation.is_some()
			&& self.workspace.new_conversation == self.selected
	}

	pub(super) fn new_work_conversation(&mut self, cx: &mut Context<Self>) {
		if self.sending || self.uncertain {
			return;
		}
		if self.workspace.new_conversation.is_none() {
			self.workspace.new_conversation_workspace = self.workspace.workspace_filter.clone();
		}

		self.show_conversation_view();
		self.workspace.archives.viewed = None;
		self.workspace.work_detail = None;

		let defaults =
			self.workspace.new_conversation.is_none().then(crate::session_settings::Defaults::load);

		let previous_page = self.conversation_page();
		self.close_native_agent(cx);
		self.cancel_dictation(cx);

		let id = self
			.workspace
			.new_conversation
			.get_or_insert_with(|| format!("conversation-{}", super::unique_command()))
			.clone();

		if let Some(defaults) = defaults {
			let execution = defaults.last_execution();
			self.model.update(cx, |input, cx| {
				input.set_content(execution.model.as_ref().map_or("", |model| model.as_str()), cx)
			});
			self.effort =
				execution.reasoning_effort.clone().unwrap_or(ConversationReasoningEffort::High);
			self.service_tier = execution
				.service_tier
				.clone()
				.or_else(|| crate::session_settings::default_speed().ok());
			self.creation_intent = Default::default();
			self.creation_defaults_applied = false;
			self.draft_profiles.execution.change(id.clone(), |choice| {
				choice.model = execution.model;
				choice.reasoning_effort = execution.reasoning_effort;
				choice.service_tier = execution.service_tier;
			});
			self.workspace.new_conversation_permissions = Some(defaults.permissions);
		}

		self.restore_manager_composer(&id, cx);

		self.selected = Some(id);
		self.restore_collaboration_sidebar(previous_page);

		self.composer.update(cx, |input, cx| {
			input.set_placeholder("Describe your goal, or explore an idea…", cx)
		});

		self.history = None;
		self.request = None;
		self.request_task = None;

		self.timeline.native.reset();
		self.timeline.marks.clear();
		self.feedback.clear();

		self.workspace.details_visible = false;

		self.save_draft_document(cx);
		cx.notify();
	}

	pub(super) fn draft_chat_folder(
		&self,
	) -> Option<&decodex_protocol::ConversationWorkingDirectory> {
		self.draft_profiles.chat_folders.get(self.selected.as_ref()?)
	}

	/// A working folder belongs to this one draft or exact saved native chat.
	pub(super) fn choose_chat_folder(&mut self, cx: &mut Context<Self>) {
		let Some(work) = self.selected.clone() else { return };
		let missing = self.missing_chat_folder().cloned();
		if !self.is_new_conversation() && missing.is_none() {
			return;
		}
		let profile = self.profile.clone();
		self.workspace.workspace_picker = None;
		let result = cx.prompt_for_paths(PathPromptOptions {
			files: false,
			directories: true,
			multiple: false,
			prompt: Some("Choose working folder".into()),
		});
		cx.spawn(async move |view, cx| {
			let Ok(Ok(Some(paths))) = result.await else { return };
			let Some(path) = paths.first() else { return };
			let _ = view.update(cx, |s, cx| {
				if s.selected.as_ref() != Some(&work) || s.profile != profile {
					return;
				}
				let Some(cwd) = path.to_str().and_then(|path| {
					decodex_protocol::ConversationWorkingDirectory::new(path).ok()
				}) else {
					s.feedback =
						crate::ui_feedback::Feedback::error("Choose an available working folder.");
					cx.notify();
					return;
				};
				if let Some(missing) = missing {
					if s.missing_chat_folder() == Some(&missing)
						&& let Ok(work_id) = EntityId::new(work)
					{
						s.execute(
							AgentActionDto::RestoreChatFolder { work_id, missing, cwd },
							None,
							cx,
						);
					}
				} else if s.is_new_conversation() {
					s.draft_profiles.chat_folders.insert(work, cwd);
					s.save_draft_document(cx);
					cx.notify();
				}
			});
		})
		.detach();
	}

	pub(super) fn add_workspace_folder(&mut self, cx: &mut Context<Self>) {
		self.prompt_workspace_folder(true, cx);
	}

	pub(super) fn add_navigation_project(&mut self, cx: &mut Context<Self>) {
		self.navigation_project_feedback(None, cx);
		self.prompt_workspace_folder(false, cx);
	}

	fn prompt_workspace_folder(&mut self, select_for_draft: bool, cx: &mut Context<Self>) {
		let Some(profile) = self.profile.clone() else { return };

		self.workspace.folder_error = None;

		let selected = cx.prompt_for_paths(PathPromptOptions {
			files: false,
			directories: true,
			multiple: false,
			prompt: Some("Add Project".into()),
		});

		cx.spawn(async move |surface, cx| {
			let Ok(Ok(Some(paths))) = selected.await else { return };
			let Some(path) = paths.into_iter().next() else { return };
			let request_profile = profile.clone();
			let result = cx
				.background_executor()
				.spawn(async move {
					let directory = WireText::new(path.to_string_lossy().into_owned())
						.map_err(|_| "Folder path is too long".to_owned())?;
					let action = AgentActionDto::AddProject {
						project_id: EntityId::new(format!("project-{}", super::unique_command()))
							.expect("generated workspace identity is valid"),
						directory,
					};
					let runtime = Builder::new_current_thread()
						.enable_all()
						.build()
						.map_err(|_| "Could not connect. Restart Decodex.".to_owned())?;

					runtime
						.block_on(
							AgentClient::new(request_profile).execute(
								action,
								IdempotencyKey::new(super::unique_command())
									.expect("generated command identity is valid"),
							),
						)
						.map_err(|error| super::super::startup_failure(error).to_owned())
				})
				.await;
			let _ = surface.update(cx, |s, cx| {
				if s.profile.as_ref() != Some(&profile) {
					return;
				}

				match result {
					Ok(AgentCommandResponse::Accepted { work_id }) => {
						let id = work_id.as_str().to_owned();

						if select_for_draft && s.is_new_conversation() {
							s.workspace.new_conversation_workspace = Some(id.clone());

							s.save_draft_document(cx);
						}

						if select_for_draft {
							s.workspace.workspace_filter = Some(id);
						} else {
							s.reveal_navigation_project(&id, cx);
						}

						s.refresh(cx);
					},
					_ => {
						if select_for_draft {
							s.workspace.folder_error =
								Some("Folder unavailable. Check its path and try again.".into());
						} else {
							s.navigation_project_feedback(
								Some("Folder unavailable. Check its path and try again.".into()),
								cx,
							);
						}

						cx.notify();
					},
				}
			});
		})
		.detach();
	}

	fn workspace_selection(&self, draft: bool) -> &Option<String> {
		if draft {
			&self.workspace.new_conversation_workspace
		} else {
			&self.workspace.workspace_filter
		}
	}

	pub(super) fn workspace_choices(&self, draft: bool, cx: &mut Context<Self>) -> AnyElement {
		let selected = self.workspace_selection(draft);
		let fallback = if draft { "Chats" } else { "All Projects" };
		let projects = self.snapshot.as_ref().map(|s| s.projects.as_slice()).unwrap_or(&[]);
		let project = projects.iter().find(|w| Some(&w.id) == selected.as_ref());
		let name = project.map_or_else(
			|| fallback.to_owned(),
			|p| {
				if draft { format!("Project: {}", p.name) } else { p.name.clone() }
			},
		);
		let open = self.workspace.workspace_picker == Some(draft);
		let trigger_bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
		let measured_bounds = trigger_bounds.clone();
		let trigger = self.workspace_picker_trigger(draft, name, measured_bounds, cx);
		let mut anchor = gpui::div()
			.id("workspace-picker")
			.relative()
			.w(gpui::px(176.))
			.when(draft, |d| d.w(gpui::px(280.)).flex().flex_col().items_center())
			.child(trigger);

		let owner = cx.entity().downgrade();
		let dismiss = owner.clone();
		let outside = trigger_bounds.clone();
		anchor = anchor.child(
			gpui::deferred(
				gpui::div().absolute().top(gpui::px(32.)).left_0().w(gpui::px(280.)).child(
					ui_motion::popover_lazy("workspace-popover-motion", open, move |_, cx| {
						owner
							.update(cx, |s, cx| s.workspace_picker_menu(draft, outside.clone(), cx))
							.unwrap_or_else(|_| gpui::div().into_any_element())
					})
					.trigger(trigger_bounds)
					.focus(
						self.workspace
							.workspace_search
							.as_ref()
							.map(|input| input.read(cx).focus_handle(cx)),
					)
					.on_dismiss(move |cx| {
						let _ = dismiss.update(cx, |s, cx| {
							s.workspace.workspace_picker = None;
							cx.notify();
						});
					}),
				),
			)
			.priority(3),
		);

		gpui::div()
			.flex()
			.flex_col()
			.gap_2()
			.child(anchor)
			.when(draft, |row| row.child(self.draft_folder_controls(project, cx)))
			.children(self.workspace.folder_error.as_ref().map(|error| {
				gpui::div()
					.text_size(typography::text_size(12.))
					.text_color(ui_theme::rgb(ERROR))
					.child(error.clone())
			}))
			.into_any_element()
	}

	fn draft_folder_controls(&self, project: Option<&ProjectDto>, cx: &mut Context<Self>) -> Div {
		let custom = self.draft_chat_folder().map(|cwd| cwd.as_str());
		let label = match custom {
			Some(path) => std::path::Path::new(path)
				.file_name()
				.and_then(|name| name.to_str())
				.unwrap_or(path),
			None if project.is_some() => "Project folder",
			None => "Codex chat folder",
		};
		let folder = custom.or_else(|| project.map(|p| p.directory.as_str())).unwrap_or(label);
		let picker = ui_theme::menu_row("choose-chat-folder", true)
			.debug_selector(|| "choose-chat-folder".into())
			.w_auto()
			.max_w(gpui::px(180.))
			.flex()
			.items_center()
			.gap_1()
			.text_color(ui_theme::rgb(TEXT_MUTED))
			.aria_label(format!("Choose working folder. Current folder: {folder}"))
			.hover_hint(format!("Choose working folder…\n{folder}"))
			.child(workspace_symbols::icon_sized(Symbol::NavigationFolder, 13.))
			.child(gpui::div().min_w_0().text_ellipsis().child(label.to_owned()))
			.on_click(cx.listener(|s, _, _, cx| s.choose_chat_folder(cx)))
			.on_key_down(cx.listener(|s, e: &KeyDownEvent, _, cx| {
				if !e.is_held && ["enter", "space"].contains(&e.keystroke.key.as_str()) {
					s.choose_chat_folder(cx);
					cx.stop_propagation();
				}
			}));
		gpui::div().flex().items_center().justify_center().gap_1().child(picker).when(
			custom.is_some(),
			|row| {
				row.child(
					self.workspace_button(
						"clear-chat-folder".into(),
						if project.is_some() {
							"Use project folder"
						} else {
							"Use Codex chat folder"
						}
						.into(),
						|s, cx| {
							if let Some(id) = &s.selected {
								s.draft_profiles.chat_folders.remove(id);
							}
							s.save_draft_document(cx);
							cx.notify();
						},
						cx,
					),
				)
			},
		)
	}

	fn workspace_picker_menu(
		&self,
		draft: bool,
		trigger_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let Some(search) = &self.workspace.workspace_search else {
			return gpui::div().into_any_element();
		};
		let (list, no_matches) = self.workspace_picker_items(draft, search, cx);
		gpui::div()
			.id("workspace-picker-menu")
			.occlude()
			.on_mouse_down_out(cx.listener(move |s, event: &MouseDownEvent, _, cx| {
				if !trigger_bounds.get().is_some_and(|b| b.contains(&event.position)) {
					s.workspace.workspace_picker = None;

					cx.notify();
				}
			}))
			.p(gpui::px(ui_theme::POPOVER_CONTENT_PADDING))
			.flex()
			.flex_col()
			.gap_1()
			.on_key_down(cx.listener(|s, e: &KeyDownEvent, _, cx| {
				if e.keystroke.key == "escape" {
					s.workspace.workspace_picker = None;

					cx.stop_propagation();
					cx.notify();
				}
			}))
			.child(gpui::div().h(gpui::px(CONTROL_SIZE)).child(search.clone()))
			.child(list)
			.children(no_matches.then(|| {
				gpui::div()
					.px_2()
					.py_1()
					.text_size(typography::text_size(12.))
					.text_color(ui_theme::rgb(TEXT_MUTED))
					.child("No matching projects")
			}))
			.child(ui_theme::menu_separator())
			.child(self.add_workspace_button(cx))
			.into_any_element()
	}

	fn workspace_picker_trigger(
		&self,
		draft: bool,
		name: String,
		measured_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
		cx: &mut Context<Self>,
	) -> Stateful<Div> {
		gpui::div()
			.id("workspace-picker-trigger")
			.relative()
			.child(
				gpui::canvas(
					move |bounds, _, _| measured_bounds.set(Some(bounds)),
					|_, _, _, _| {},
				)
				.absolute()
				.inset_0(),
			)
			.role(Role::Button)
			.aria_label(format!("Choose workspace: {name}"))
			.debug_selector(|| "workspace-picker-trigger".into())
			.tab_index(0)
			.w(gpui::px(176.))
			.when(draft, |d| d.w_auto())
			.h(gpui::px(CONTROL_SIZE))
			.px_3()
			.flex()
			.items_center()
			.gap_2()
			.rounded(gpui::px(7.))
			.text_size(typography::text_size(BODY_SIZE))
			.cursor_pointer()
			.bg(ui_theme::rgba(if draft { 0x00000000 } else { 0xffffff08 }))
			.hover(|s| s.bg(ui_theme::rgba(HOVER_FILL)))
			.child(
				gpui::div()
					.when(!draft, |d| d.flex_1())
					.min_w_0()
					.max_w(gpui::px(160.))
					.text_ellipsis()
					.child(name),
			)
			.child(workspace_symbols::icon_sized(Symbol::ChevronDown, 12.))
			.on_click(
				cx.listener(move |s, _, window, cx| s.toggle_workspace_picker(draft, window, cx)),
			)
			.on_key_down(cx.listener(move |s, e: &KeyDownEvent, window, cx| {
				if !e.is_held && ["enter", "space"].contains(&e.keystroke.key.as_str()) {
					s.toggle_workspace_picker(draft, window, cx);
					cx.stop_propagation();
				}
			}))
	}

	fn workspace_picker_items(
		&self,
		draft: bool,
		search: &Entity<ComposerInput>,
		cx: &mut Context<Self>,
	) -> (Stateful<Div>, bool) {
		let selected = self.workspace_selection(draft);
		let fallback = if draft { "Chats" } else { "All Projects" };
		let projects = self.snapshot.as_ref().map(|s| s.projects.as_slice()).unwrap_or(&[]);
		let query = search.read(cx).content().trim().to_lowercase();
		let mut choices = vec![(None, fallback.to_owned(), String::new())];

		choices.extend(
			projects
				.iter()
				.filter(|w| {
					w.name.to_lowercase().contains(&query)
						|| w.directory.to_lowercase().contains(&query)
				})
				.map(|w| (Some(w.id.clone()), w.name.clone(), w.directory.clone())),
		);

		let no_matches = choices.len() == 1 && !query.is_empty();
		let mut list = gpui::div()
			.id("workspace-picker-list")
			.max_h(gpui::px(260.))
			.overflow_y_scroll()
			.flex()
			.flex_col();

		for (id, name, path) in choices {
			let name = if draft && id.is_some() { format!("Project: {name}") } else { name };
			let active = &id == selected;
			let keyboard_id = id.clone();

			let key = format!("workspace-choice-{}", id.as_deref().unwrap_or("all"));
			list = list.child(
				ui_theme::menu_row(SharedString::from(key.clone()), true)
					.debug_selector(move || key.clone())
					.aria_label(format!("Workspace: {name}"))
					.flex_none()
					.flex()
					.items_center()
					.gap_2()
					.child(
						gpui::div()
							.min_w_0()
							.flex_1()
							.flex()
							.flex_col()
							.gap(gpui::px(1.))
							.child(
								gpui::div()
									.text_size(typography::text_size(12.))
									.line_height(typography::text_size(16.))
									.text_ellipsis()
									.child(name),
							)
							.children((!path.is_empty()).then(|| {
								gpui::div()
									.text_size(typography::text_size(11.))
									.line_height(typography::text_size(14.))
									.text_color(ui_theme::rgb(TEXT_MUTED))
									.text_ellipsis()
									.child(path)
							})),
					)
					.child(workspace_symbols::menu_check(active))
					.on_click(
						cx.listener(move |s, _, _, cx| s.choose_workspace(draft, id.clone(), cx)),
					)
					.on_key_down(cx.listener(move |s, e: &KeyDownEvent, _, cx| {
						if !e.is_held && ["enter", "space"].contains(&e.keystroke.key.as_str()) {
							s.choose_workspace(draft, keyboard_id.clone(), cx);
							cx.stop_propagation();
						}
					})),
			);
		}

		(list, no_matches)
	}

	fn add_workspace_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
		ui_theme::menu_row("add-workspace-folder", true)
			.aria_label("Add project from folder")
			.flex()
			.items_center()
			.gap(gpui::px(8.))
			.child(workspace_symbols::icon_sized(Symbol::Plus, 16.))
			.child("Add project…")
			.on_click(cx.listener(|s, _, _, cx| {
				s.workspace.workspace_picker = None;

				s.add_workspace_folder(cx);
				cx.notify();
			}))
			.on_key_down(cx.listener(|s, e: &KeyDownEvent, _, cx| {
				if !e.is_held && ["enter", "space"].contains(&e.keystroke.key.as_str()) {
					s.workspace.workspace_picker = None;

					s.add_workspace_folder(cx);
					cx.stop_propagation();
					cx.notify();
				}
			}))
			.smooth()
	}

	fn toggle_workspace_picker(
		&mut self,
		draft: bool,
		window: &mut Window,
		cx: &mut Context<Self>,
	) {
		if self.workspace.workspace_picker == Some(draft) {
			self.workspace.workspace_picker = None;
		} else {
			let input = cx.new(|cx| {
				ComposerInput::with_placeholder(47, "Search projects…", "Search projects", cx)
			});

			cx.observe(&input, |_, _, cx| cx.notify()).detach();
			window.focus(&input.read(cx).focus_handle(cx), cx);

			self.workspace.workspace_search = Some(input);
			self.workspace.workspace_picker = Some(draft);
		}

		cx.notify();
	}

	fn choose_workspace(&mut self, draft: bool, id: Option<String>, cx: &mut Context<Self>) {
		if draft {
			self.workspace.new_conversation_workspace = id;

			self.save_draft_document(cx);
		} else {
			self.workspace.workspace_filter = id;
		}

		self.workspace.workspace_picker = None;

		cx.notify();
	}

	fn open_work_preview(
		&mut self,
		id: &str,
		native: Option<&(String, String)>,
		cx: &mut Context<Self>,
	) {
		self.keep_edited_preview(cx);

		let existing = self.workspace.pages.contains(&id.to_owned())
			&& !self.workspace.closing_pages.contains(id);
		let before = self.workspace.pages.clone();

		if let Some((owner, thread)) = native {
			self.open_native_agent(owner, thread, cx);
		} else {
			self.open_page(id, cx);
		}

		let Some(page) = self.conversation_page() else { return };

		if page != id {
			return;
		}
		if existing && self.workspace.preview_page.as_deref() != Some(id) {
			return;
		}

		if let Some(previous) = self.workspace.preview_page.take()
			&& previous != page
		{
			self.workspace.pages.retain(|p| p != &previous);
			self.workspace.closing_pages.remove(&previous);
		}
		// Opening a native child also selects its owner internally; that is not a second tab.
		if let Some((owner, _)) = native
			&& !before.contains(owner)
		{
			self.workspace.pages.retain(|p| p != owner);
		}

		if self.root_id().as_deref() != Some(&page) {
			self.workspace.preview_page = Some(page);
		}

		cx.notify();
	}

	pub(super) fn keep_edited_preview(&mut self, cx: &Context<Self>) {
		if self.workspace.preview_page.is_some()
			&& self.workspace.preview_page == self.conversation_page()
			&& (!self.composer.read(cx).content().is_empty()
				|| !self.attachments.is_empty()
				|| !self.task_references.is_empty())
		{
			self.workspace.preview_page = None;
		}
	}

	pub(super) fn conversation_assignment(
		&self,
		work: &decodex_protocol::AgentWorkItemDto,
		title: &str,
	) -> Option<String> {
		let snapshot = self.snapshot.as_ref()?;
		if self.is_assistant_conversation(&work.id)
			|| snapshot.side_chat_sources.contains_key(&work.id)
		{
			return None;
		}
		let text = snapshot.assignment_previews.get(work.codex_thread_id.as_ref()?)?;
		if let Some(agent) = snapshot.agents.iter().find(|a| a.id == work.id && a.name != title) {
			return Some(if text == title {
				agent.name.clone()
			} else {
				format!("{} — {text}", agent.name)
			});
		}
		(text != title).then(|| text.clone())
	}

	pub(super) fn native_task_preview(agent: &decodex_protocol::NativeAgentDto) -> Option<String> {
		decodex_protocol::assignment_preview(&agent.task)
			.filter(|text| text != &agent.title && text != "[Private content omitted]")
	}

	fn browsable_work(&self, query: &str, selected_workspace: Option<&str>) -> Vec<WorkRow> {
		let Some(snapshot) = &self.snapshot else {
			return Vec::new();
		};
		let mut rows = Vec::new();
		let mut seen = BTreeSet::new();
		let mut work = snapshot.work_items.iter().collect::<Vec<_>>();

		work.sort_by_key(|w| Reverse(w.updated_at_micros));

		let workspace_for =
			|id: &str| snapshot.projects.iter().find(|p| p.agent_ids.iter().any(|work| work == id));
		let matches = |title: &str, assignment: Option<&str>, workspace: Option<&ProjectDto>| {
			!selected_workspace.is_some_and(|id| workspace.is_none_or(|p| p.id != id))
				&& (query.is_empty()
					|| assignment.is_some_and(|text| text.to_lowercase().contains(query))
					|| format!("{title} {}", workspace.map(|p| p.name.as_str()).unwrap_or(""))
						.to_lowercase()
						.contains(query))
		};

		for item in work {
			if self.is_assistant_conversation(&item.id) {
				continue;
			}
			if let Some(thread) = &item.codex_thread_id {
				seen.insert(thread.clone());
			}

			let workspace = workspace_for(&item.id);
			let title = self.conversation_label(item);
			let assignment = self.conversation_assignment(item, &title);

			if !matches(&title, assignment.as_deref(), workspace) {
				continue;
			}

			let (status, color) = graph::state_in(snapshot, item);

			rows.push(WorkRow {
				id: item.id.clone(),
				title,
				assignment,
				workspace: workspace.map(|p| p.name.clone()).unwrap_or_default(),
				status: status.to_owned(),
				color,
				native: None,
			});
		}
		for (owner, agents) in &self.native_agents.lists {
			for agent in agents {
				if !seen.insert(agent.thread_id.clone()) {
					continue;
				}

				let workspace = workspace_for(owner);
				let assignment = Self::native_task_preview(agent);

				if !matches(&agent.title, assignment.as_deref(), workspace) {
					continue;
				}

				rows.push(WorkRow {
					id: format!("native:{owner}:{}", agent.thread_id),
					title: agent.title.clone(),
					assignment,
					workspace: workspace.map(|p| p.name.clone()).unwrap_or_default(),
					status: agent.status.clone(),
					color: TEXT_MUTED,
					native: Some((owner.clone(), agent.thread_id.clone())),
				});
			}
		}

		rows
	}

	pub(super) fn conversation_action_button(
		&self,
		id: String,
		label: impl Into<SharedString>,
		description: impl Into<SharedString>,
		cx: &mut Context<Self>,
		action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
	) -> AnyElement {
		let description = description.into();
		super::catalog_action(
			ui_theme::settings_button(id, label)
				.max_w_full()
				.min_w_0()
				.aria_label(description.clone())
				.hover_hint(description),
			cx,
			action,
		)
	}

	fn work_browser_controls(&self, filters: AnyElement) -> Div {
		gpui::div()
			.flex()
			.items_center()
			.gap_2()
			.flex_none()
			.child(
				gpui::div()
					.w(gpui::px(260.))
					.max_w_full()
					.h(gpui::px(CONTROL_SIZE))
					.child(self.work_search.clone()),
			)
			.child(filters)
	}

	fn work_browser_row(&self, row: WorkRow, cx: &mut Context<Self>) -> Stateful<Div> {
		let WorkRow { id, title, assignment, workspace, status, color, native } = row;
		let keyboard = id.clone();
		let native_keyboard = native.clone();
		let branch = id.clone();
		let selector = id.clone();
		let can_branch = native.is_none()
			&& self.snapshot.as_ref().is_some_and(|snapshot| {
				snapshot
					.work_items
					.iter()
					.any(|work| work.id == id && work.codex_thread_id.is_some())
			});

		gpui::div()
			.id(SharedString::from(format!("browse-{id}")))
			.debug_selector(move || format!("browse-{selector}"))
			.role(Role::Button)
			.aria_label(format!("Open {title}"))
			.when_some(assignment.clone(), |row, text| row.aria_description(text))
			.tab_index(0)
			.w_full()
			.min_w_0()
			.h(typography::control_height(if assignment.is_some() { 50. } else { 36. }))
			.flex_none()
			.px_3()
			.flex()
			.items_center()
			.gap_3()
			.rounded(gpui::px(7.))
			.cursor_pointer()
			.hover(|s| s.bg(ui_theme::rgba(HOVER_FILL)))
			.child(
				gpui::div()
					.flex_1()
					.min_w_0()
					.overflow_hidden()
					.flex()
					.flex_col()
					.child(gpui::div().truncate().child(title))
					.children(assignment.map(|text| {
						let key = format!("browse-assignment-{id}");
						gpui::div()
							.debug_selector(move || key.clone())
							.truncate()
							.text_size(typography::text_size(11.))
							.text_color(ui_theme::rgb(TEXT_MUTED))
							.child(text)
					})),
			)
			.child(
				gpui::div()
					.w(gpui::px(120.))
					.overflow_hidden()
					.text_ellipsis()
					.text_size(typography::text_size(11.))
					.text_color(ui_theme::rgb(TEXT_MUTED))
					.child(workspace),
			)
			.child(
				gpui::div()
					.w(gpui::px(110.))
					.text_size(typography::text_size(11.))
					.text_color(ui_theme::rgb(color))
					.child(status),
			)
			.children(self.adopt_conversation_entry(format!("browse-relationship-{id}"), &id, cx))
			.children(can_branch.then(|| {
				self.conversation_action_button(
					format!("branch-{branch}"),
					"Fork",
					"Fork conversation",
					cx,
					move |s, _, cx| s.review_list_branch(&branch, cx),
				)
			}))
			.on_click(cx.listener(move |s, _, _, cx| {
				s.open_work_preview(&id, native.as_ref(), cx);
			}))
			.on_key_down(cx.listener(move |s, e: &KeyDownEvent, _, cx| {
				if !e.is_held && ["enter", "space"].contains(&e.keystroke.key.as_str()) {
					s.open_work_preview(&keyboard, native_keyboard.as_ref(), cx);
					cx.stop_propagation();
				}
			}))
	}

	pub(super) fn render_work_browser(&mut self, cx: &mut Context<Self>) -> AnyElement {
		if self.workspace.guardian_open {
			return self.render_global_guardian(cx);
		}
		if self.workspace.portfolio_mode {
			return self.render_work_portfolio(cx);
		}

		let query = self.work_search.read(cx).content().trim().to_lowercase();
		let selected_workspace = self.workspace.workspace_filter.as_deref();
		let filters = self.workspace_choices(false, cx);
		let rows = self.browsable_work(&query, selected_workspace);
		let statuses = self.list_status_filters(
			super::list_status::View::Conversations,
			rows.iter().map(|row| row.status.as_str()),
			cx,
		);
		let mut list = gpui::div()
			.id("all-work-list")
			.flex_1()
			.min_h_0()
			.overflow_y_scroll()
			.flex()
			.flex_col();
		let mut count = 0;

		for row in rows.into_iter().filter(|row| {
			self.workspace.list_status.matches(super::list_status::View::Conversations, &row.status)
		}) {
			count += 1;
			list = list.child(self.work_browser_row(row, cx));
		}

		if count == 0 {
			list = list.child(
				gpui::div().p_4().text_color(ui_theme::rgb(TEXT_MUTED)).child("No matching work."),
			);
		}

		gpui::div()
			.id("all-work-browser")
			.debug_selector(|| "all-work-browser".into())
			.flex_1()
			.min_h_0()
			.min_w_0()
			.flex()
			.flex_col()
			.p_4()
			.gap_3()
			.child(self.work_browser_controls(filters))
			.child(statuses)
			.child(list)
			.into_any_element()
	}
}

#[cfg(test)]
mod tests {
	use gpui::AppContext as _;

	use crate::shell::agent_surface::work_browser::AgentSurface;
	#[gpui::test]
	fn browsing_reuses_preview_but_preserves_edited_conversations(cx: &mut gpui::TestAppContext) {
		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, cx| {
			s.visual_workspace_fixture(cx);
			s.workspace.pages.clear();
			s.open_work_preview("verify", None, cx);

			assert_eq!(s.workspace.preview_page.as_deref(), Some("verify"));

			s.open_work_preview("release", None, cx);

			assert!(!s.workspace.pages.iter().any(|id| id == "verify"));
			assert_eq!(s.workspace.preview_page.as_deref(), Some("release"));

			s.composer.update(cx, |input, cx| input.set_content("Keep my draft", cx));
			s.open_work_preview("verify", None, cx);

			assert!(s.workspace.pages.iter().any(|id| id == "release"));

			s.open_page("release", cx);

			assert_eq!(s.composer.read(cx).content(), "Keep my draft");
		});
	}

	#[gpui::test]
	fn new_conversation_is_local_and_keeps_separate_unsent_drafts(cx: &mut gpui::TestAppContext) {
		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, cx| {
            s.visual_workspace_fixture(cx);
            s.open_page("agent", cx);
            s.composer.update(cx, |input, cx| input.set_content("Existing draft", cx));

            let count = s.snapshot.as_ref().unwrap().work_items.len();

            // Startup can restore the active owner before its root snapshot arrives.
            s.workspace.pages.push("agent".into());

            assert_eq!(s.conversation_pages().iter().filter(|(id,_,_)| id == "agent").count(), 1);

            s.new_work_conversation(cx);

            assert!(s.is_new_conversation());
            assert!(!s.sending);
            assert!(s.submission.waiting.is_none());
            assert_eq!(s.snapshot.as_ref().unwrap().work_items.len(), count);
            assert!(!s.conversation_pages().iter().any(|(id,_,_)| Some(id) == s.selected.as_ref()));

            s.composer.update(cx, |input, cx| input.set_content("New draft", cx));

            let action = s.build_submission("New draft", cx).unwrap();

            assert!(matches!(action, super::super::AgentActionDto::NewConversation { text, .. } if text.as_str() == "New draft"));

            s.open_page("agent", cx);

            assert_eq!(s.composer.read(cx).content(), "Existing draft");

            s.new_work_conversation(cx);

            assert_eq!(s.composer.read(cx).content(), "New draft");
            assert_eq!(s.snapshot.as_ref().unwrap().work_items.len(), count);
        });
	}
	#[gpui::test]
	fn browser_finds_closed_work_and_opening_it_preserves_other_drafts(
		cx: &mut gpui::TestAppContext,
	) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);
			s.open_page("agent", cx);
			s.composer.update(cx, |input, cx| input.set_content("Keep this draft", cx));
			s.workspace.pages.clear();

			s.workspace.browsing = true;

			let child = decodex_protocol::NativeAgentDto {
				model: None,
				reasoning_effort: None,
				task: "Review\n vendor receipts".into(),
				thread_id: "child-thread".into(),
				parent_thread_id: "parent".into(),
				title: "Native review".into(),
				status: "completed".into(),
			};

			s.native_agents.lists.insert("agent".into(), vec![child.clone()]);
			s.native_agents.lists.insert("release".into(), vec![child]);

			assert_eq!(s.browsable_work("native review", None).len(), 1);
			let matches = s.browsable_work("vendor", None);
			assert_eq!(matches.len(), 1);
			assert_eq!(matches[0].assignment.as_deref(), Some("Review vendor receipts"));

			let rows = s.browsable_work("", None);

			assert!(rows.iter().any(|r| r.id == "verify"));
			assert!(s.browsable_work("unlikely-no-matching-title", None).is_empty());

			let title = rows.iter().find(|r| r.id == "verify").unwrap().title.to_lowercase();

			assert!(s.browsable_work(&title, None).iter().any(|r| r.id == "verify"));

			s.open_page("verify", cx);

			assert!(!s.workspace.browsing);
			assert!(s.workspace.pages.iter().any(|id| id == "verify"));

			s.open_page("agent", cx);

			assert_eq!(s.composer.read(cx).content(), "Keep this draft");
		});
	}
}
