//! Conversation-local tabs reuse retained native attachments and ordinary page navigation.
use gpui::{
	AnyElement, ClickEvent, Focusable, KeyDownEvent, Role, SharedString, Window,
	prelude::{
		FluentBuilder, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
		Styled,
	},
};

use crate::{
	shell::{
		OpenSideChat,
		agent_surface::{
			AgentSnapshotDto, AgentSurface, Context,
			attached_branches::{Panel, PromptForkPhase},
		},
		shortcuts, workspace_symbols,
		workspace_symbols::Symbol,
	},
	ui_motion::{ConversationTabLabel, HoverHint as _, TabReveal},
	ui_theme::{
		self, CAPTION_SIZE, CONTROL_LABEL_SIZE, CONTROL_SELECTED_FILL, CONVERSATION_TAB_GAP,
		HOVER_FILL, TEXT, TEXT_MUTED, typography,
	},
};
use decodex_protocol::{
	AgentWorkItemDto, AttachedBranchesResult, PromptForkBoundary, PromptForkStatus,
};
#[cfg(any(test, feature = "visual-capture"))]
use decodex_protocol::{AgentWorkKindDto, EntityId, WireText};

const MAX_TAB_WIDTH: f32 = 156.;

struct Tab {
	id: String,
	label: String,
	closable: bool,
	temporary: bool,
}
impl Tab {
	fn dismiss_label(&self) -> &'static str {
		if self.temporary { "Discard temporary Side chat" } else { "Hide tab" }
	}
}

impl Panel {
	fn branches<'a>(&'a self, snapshot: &'a AgentSnapshotDto) -> Vec<&'a PromptForkStatus> {
		let Some((owner, runtime)) = &self.owner else { return Vec::new() };

		if snapshot.runtime_source.as_ref() != Some(runtime) {
			return Vec::new();
		}

		let Some(source) = snapshot.work_items.iter().find(|work| &work.id == owner) else {
			return Vec::new();
		};
		let Some(AttachedBranchesResult::Available { branches, .. }) = &self.result else {
			return Vec::new();
		};

		branches
			.iter()
			.filter(|branch| {
				branch.work_id.as_str() == owner
					&& source.codex_thread_id.as_deref() == Some(branch.thread_id.as_str())
					&& branch.boundary.is_side_chat()
					&& branch.phase == PromptForkPhase::Forked
					&& !snapshot.archived_work_ids.contains(branch.target_work_id.as_str())
					&& branch.target_thread_id.as_ref().is_some_and(|thread| {
						snapshot.work_items.iter().any(|work| {
							work.id == branch.target_work_id.as_str()
								&& work.codex_thread_id.as_deref() == Some(thread.as_str())
						})
					})
			})
			.collect()
	}

	fn looked_up(&self, work: &AgentWorkItemDto) -> bool {
		self.lookup_for
			.as_ref()
			.is_some_and(|(id, thread)| id == &work.id && thread == &work.codex_thread_id)
	}

	fn lookup_root<'a>(
		&'a self,
		work: &'a AgentWorkItemDto,
		snapshot: &'a AgentSnapshotDto,
	) -> &'a str {
		if let Some(parent) = snapshot.side_chat_sources.get(&work.id) {
			return parent;
		}
		if let Some(root) = self.family_root(&work.id, snapshot) {
			return root;
		}

		let Some(parent) = work.parent_goal_id.as_deref() else { return &work.id };
		let checked_parent = self.looked_up(work)
			&& self.result.is_some()
			&& self.owner.as_ref().is_some_and(|(root, _)| root == parent);

		if checked_parent { &work.id } else { parent }
	}

	pub(in crate::shell::agent_surface) fn family_root<'a>(
		&'a self,
		work: &str,
		snapshot: &AgentSnapshotDto,
	) -> Option<&'a str> {
		let (root, runtime) = self.owner.as_ref()?;

		(snapshot.runtime_source.as_ref() == Some(runtime)
			&& (root == work
				|| self
					.branches(snapshot)
					.iter()
					.any(|branch| branch.target_work_id.as_str() == work)))
		.then_some(root.as_str())
	}
}

impl AgentSurface {
	pub(in crate::shell::agent_surface) fn sync_side_chat_family(
		&mut self,
		cx: &mut Context<Self>,
	) {
		if self.native_agents.selected.is_some()
			|| !self.selected_has_conversation_composer()
			|| self.selected_is_archived()
		{
			return;
		}

		let Some(snapshot) = &self.snapshot else { return };
		let Some(work) = self
			.selected
			.as_ref()
			.and_then(|id| snapshot.work_items.iter().find(|work| &work.id == id))
		else {
			return;
		};
		// A local parent is only a lookup candidate. A fresh native receipt proves attachment.
		let state = &self.workspace.attached;
		let root = state.lookup_root(work, snapshot).to_owned();
		let known = state.family_root(&work.id, snapshot).is_some();

		if state.owner.as_ref().is_some_and(|(owner, runtime)| {
			owner == &root && snapshot.runtime_source.as_ref() == Some(runtime)
		}) && (state.task.is_some()
			|| state.result.is_some() && (known || state.looked_up(work)))
		{
			return;
		}

		self.load_attached_branches(&root, cx);
	}

	fn family_tabs(&self) -> Vec<Tab> {
		let Some(selected) = self.conversation_page() else { return Vec::new() };
		let Some(snapshot) = &self.snapshot else { return Vec::new() };
		let root = snapshot
			.side_chat_sources
			.get(&selected)
			.map(String::as_str)
			.or_else(|| self.workspace.attached.family_root(&selected, snapshot))
			.unwrap_or(&selected);
		let label = if self.is_assistant_conversation(root) { "Assistant" } else { "Main" }.into();
		let mut tabs = vec![Tab { id: root.into(), label, closable: false, temporary: false }];

		if self.workspace.attached.family_root(&selected, snapshot).is_none() {
			return tabs;
		}

		tabs.extend(self.workspace.attached.branches(snapshot).into_iter().rev().filter_map(
			|branch| {
				let id = branch.target_work_id.as_str();
				let work = snapshot.work_items.iter().find(|work| work.id == id)?;

				Some(Tab {
					id: id.into(),
					label: Self::conversation_label_in(Some(snapshot), work),
					closable: true,
					temporary: branch.boundary == PromptForkBoundary::TemporarySideChat,
				})
			},
		));

		tabs
	}

	pub(in crate::shell::agent_surface) fn temporary_tab(
		&self,
		id: &str,
	) -> Option<(String, String)> {
		let branch =
			self.workspace.attached.branches(self.snapshot.as_ref()?).into_iter().find(|b| {
				b.target_work_id.as_str() == id
					&& b.boundary == PromptForkBoundary::TemporarySideChat
			})?;

		Some((branch.work_id.as_str().into(), branch.target_thread_id.as_ref()?.as_str().into()))
	}

	fn conversation_tabs(&self) -> Vec<Tab> {
		let selected = self.conversation_page();

		self.family_tabs()
			.into_iter()
			.filter(|t| {
				!t.closable
					|| t.temporary
					|| selected.as_ref() == Some(&t.id)
					|| self.workspace.pages.contains(&t.id)
			})
			.collect()
	}

	pub(in crate::shell::agent_surface) fn can_start_side_chat(&self) -> bool {
		self.command_connection_ready()
			&& self.native_agents.selected.is_none()
			&& self.selected_has_conversation_composer()
			&& !self.selected_is_archived()
			&& self
				.selected
				.as_ref()
				.and_then(|id| self.conversation_record(id))
				.is_some_and(|w| w.codex_thread_id.is_some())
			&& !self.voice_on_current_conversation()
			&& self.prompt_edit.task.is_none()
			&& !self.prompt_edit.list_branch_pending
	}

	pub(crate) fn open_side_chat_from_keyboard(&mut self, window: &Window, cx: &mut Context<Self>) {
		let input = self.composer.read(cx);
		let passage = Focusable::focus_handle(input, cx)
			.is_focused(window)
			.then(|| input.selected_passage())
			.flatten();

		self.start_side_chat(passage, cx);
	}

	pub(in crate::shell::agent_surface) fn start_side_chat(
		&mut self,
		reference: Option<String>,
		cx: &mut Context<Self>,
	) {
		if !self.can_start_side_chat() {
			return;
		}

		let Some(selected) = self.selected.clone() else { return };
		let root = self
			.snapshot
			.as_ref()
			.and_then(|s| {
				s.side_chat_sources
					.get(&selected)
					.map(String::as_str)
					.or_else(|| self.workspace.attached.family_root(&selected, s))
			})
			.unwrap_or(&selected)
			.to_owned();

		self.request_live_side_chat(&selected, &root, reference, cx);
	}

	pub(in crate::shell::agent_surface) fn install_side_family(
		&mut self,
		root: String,
		branches: AttachedBranchesResult,
	) {
		if let Some(runtime) = self.snapshot.as_ref().and_then(|s| s.runtime_source.clone()) {
			self.reset_attached_branches();

			self.workspace.attached.owner = Some((root, runtime));
			self.workspace.attached.result = Some(branches);
		}
	}

	pub(in crate::shell::agent_surface) fn conversation_tab_bar(
		&self,
		window: &Window,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let selected = self.conversation_page();
		let tabs = self.conversation_tabs();
		let panels = self.workspace_panel_layout(window);
		let available =
			window.viewport_size().width - gpui::px(panels.left_slot + panels.right_slot);
		let compact = available < typography::text_size(320.);
		let show_side_chats =
			self.can_start_side_chat() || self.family_tabs().iter().any(|tab| tab.closable);
		let mut strip = gpui::div()
			.id("conversation-tabs")
			.debug_selector(|| "conversation-tabs".into())
			.role(Role::TabList)
			.aria_label("Conversation and side chats")
			.min_w_0()
			.flex_initial()
			.h_full()
			.overflow_x_scroll()
			.track_scroll(&self.workspace.attached.scroll)
			.flex()
			.items_center()
			.gap(gpui::px(CONVERSATION_TAB_GAP));

		if self.workspace.attached.visible_tab.borrow().as_ref() != selected.as_ref() {
			if let Some(index) = tabs.iter().position(|tab| Some(&tab.id) == selected.as_ref()) {
				self.workspace.attached.scroll.scroll_to_item(index);
			}

			*self.workspace.attached.visible_tab.borrow_mut() = selected.clone();
		}

		for tab in tabs {
			let active = selected.as_deref() == Some(&tab.id);
			let id = tab.id.clone();
			let mut element = self.conversation_header_tab(&tab, active, cx);

			if tab.closable {
				let owner = cx.entity().downgrade();

				element = TabReveal {
					id: SharedString::from(format!("conversation-reveal-{id}")).into(),
					visible: !self.workspace.closing_pages.contains(&id),
					max_width: MAX_TAB_WIDTH,
					child: element,
					closed: Box::new(move |cx| {
						let _ = owner.update(cx, |s, cx| {
							if s.workspace.closing_pages.remove(&id) {
								s.workspace.pages.retain(|page| page != &id);
								cx.notify();
							}
						});
					}),
				}
				.into_any_element();
			}

			strip = strip.child(element);
		}

		gpui::div()
			.min_w_0()
			.flex_1()
			.h_full()
			.flex()
			.items_center()
			.gap(gpui::px(5.))
			.child(strip)
			.child(
				ui_theme::inline_action_group()
					.child(self.new_side_chat_button(compact, cx))
					.when(show_side_chats, |group| group.child(self.tab_menu(compact, cx))),
			)
			.child(gpui::div().flex_grow(1.))
			.into_any_element()
	}

	fn tab_menu(&self, compact: bool, cx: &mut Context<Self>) -> AnyElement {
		ui_theme::inline_action_slot()
			.id("side-chats-menu")
			.debug_selector(|| "side-chats-menu".into())
			.role(Role::Button)
			.aria_label("Side chats")
			.when(!compact, |button| button.w_auto().px(gpui::px(6.)))
			.when(compact, |button| button.hover_hint("Side chats"))
			.gap(gpui::px(3.))
			.text_size(typography::text_size(CONTROL_LABEL_SIZE))
			.tab_index(0)
			.cursor_pointer()
			.hover(|b| b.bg(ui_theme::rgba(HOVER_FILL)))
			.on_click(cx.listener(|s, _, w, cx| s.show_tab_menu(w, cx)))
			.on_key_down(cx.listener(|s, e: &KeyDownEvent, w, cx| {
				if !e.is_held && matches!(e.keystroke.key.as_str(), "enter" | "space") {
					cx.stop_propagation();
					s.show_tab_menu(w, cx);
				}
			}))
			.when(!compact, |button| button.child("Side chats"))
			.child(workspace_symbols::icon_sized(
				if compact { Symbol::NavigationChats } else { Symbol::ChevronDown },
				12.,
			))
			.into_any_element()
	}

	fn show_tab_menu(&self, _window: &mut Window, _cx: &mut Context<Self>) {
		#[cfg(all(target_os = "macos", not(test)))]
		{
			enum Action {
				Open(String),
				Archive(Box<PromptForkStatus>),
				BrowseArchived,
			}

			let owner = _cx.entity().downgrade();
			let visible = self.conversation_tabs();
			let family = self.family_tabs();
			let mut rows: Vec<_> = family
				.iter()
				.map(|tab| {
					let title = if self.workspace.closing_pages.contains(&tab.id)
						|| !visible.iter().any(|open| open.id == tab.id)
					{
						format!("Reopen {}", tab.label)
					} else if tab.temporary {
						format!("Open {} (temporary)", tab.label)
					} else {
						format!("Open {}", tab.label)
					};

					crate::ui_native_menu::Item::command(
						title,
						"",
						true,
						Action::Open(tab.id.clone()),
					)
				})
				.collect();

			if let Some(snapshot) = &self.snapshot {
				let saved: Vec<_> = self
					.workspace
					.attached
					.branches(snapshot)
					.into_iter()
					.filter(|branch| branch.boundary == PromptForkBoundary::AttachedAfterTurn)
					.filter_map(|branch| {
						let tab =
							family.iter().find(|tab| tab.id == branch.target_work_id.as_str())?;
						let enabled = self.attached_branch_archive_action(branch).is_some()
							&& !self.conversation_mutation_pending();

						Some(crate::ui_native_menu::Item::command(
							format!("Archive {}", tab.label),
							"",
							enabled,
							Action::Archive(Box::new(branch.clone())),
						))
					})
					.collect();

				if !saved.is_empty() {
					rows.push(crate::ui_native_menu::Item::Separator);
					rows.extend(saved);
				}
			}

			if !rows.is_empty() {
				rows.push(crate::ui_native_menu::Item::Separator);
			}

			rows.push(crate::ui_native_menu::Item::command(
				"View Archived",
				"",
				true,
				Action::BrowseArchived,
			));

			crate::ui_native_menu::show(_window, _cx, rows, move |action, cx| {
				let _ = owner.update(cx, |s, cx| match action {
					Action::Open(id) if s.family_tabs().iter().any(|tab| tab.id == id) => {
						s.open_page(&id, cx);
					},
					Action::Open(_) => {},
					Action::Archive(branch) => s.archive_attached_branch(&branch, cx),
					Action::BrowseArchived => s.open_archive_catalog(cx),
				});
			});
		}
	}

	fn new_side_chat_button(&self, compact: bool, cx: &mut Context<Self>) -> AnyElement {
		let ready = self.can_start_side_chat();
		let opening =
			self.prompt_edit.live_side_target.is_some() && self.prompt_edit.task.is_some();

		if !ready && !opening {
			return gpui::div().into_any_element();
		}

		let labeled = opening || (!compact && self.conversation_tabs().len() <= 1);
		let add = ui_theme::inline_action_slot()
			.id("new-side-chat")
			.debug_selector(|| "new-side-chat".into())
			.role(Role::Button)
			.aria_label("New temporary Side chat")
			.hover_hint(shortcuts::hint("New temporary Side chat", &OpenSideChat, cx))
			.tab_index(if ready { 0 } else { -1 })
			.when(labeled, |button| button.w_auto().px(gpui::px(6.)))
			.gap(gpui::px(3.))
			.text_size(typography::text_size(11.5))
			.opacity(if ready { 1. } else { 0.35 })
			.cursor_pointer()
			.hover(|style| style.bg(ui_theme::rgba(HOVER_FILL)))
			.on_click(cx.listener(move |s, _, _, cx| {
				if ready {
					s.start_side_chat(None, cx);
				}
			}))
			.on_key_down(cx.listener(move |s, event: &KeyDownEvent, _, cx| {
				if ready
					&& !event.is_held
					&& matches!(event.keystroke.key.as_str(), "enter" | "space")
				{
					cx.stop_propagation();
					s.start_side_chat(None, cx);
				}
			}))
			.child(workspace_symbols::icon_sized(Symbol::Plus, 12.))
			.when(labeled, |b| b.child(if opening { "Opening…" } else { "New" }));

		add.into_any_element()
	}

	fn conversation_header_tab(
		&self,
		tab: &Tab,
		active: bool,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let id = tab.id.clone();
		let keyboard = id.clone();
		let title =
			if tab.temporary { format!("{} (temporary)", tab.label) } else { tab.label.clone() };
		let mut element = gpui::div()
			.id(SharedString::from(format!("conversation-tab-{}", tab.id)))
			.debug_selector({
				let id = id.clone();

				move || format!("conversation-tab-{id}")
			})
			.role(Role::Tab)
			.aria_label(title.clone())
			.aria_selected(active)
			.hover_hint(title)
			.tab_index(0)
			.max_w(gpui::px(MAX_TAB_WIDTH))
			.h(typography::control_height(27.))
			.px(gpui::px(8.))
			.flex_none()
			.flex()
			.items_center()
			.gap(gpui::px(7.))
			.rounded(gpui::px(7.))
			.cursor_pointer()
			.bg(ui_theme::rgba(if active { CONTROL_SELECTED_FILL } else { 0xffffff00 }))
			.text_color(ui_theme::rgb(if active { TEXT } else { TEXT_MUTED }))
			.hover(|style| style.bg(ui_theme::rgba(HOVER_FILL)))
			.on_click(cx.listener(move |s, _: &ClickEvent, _, cx| s.open_page(&id, cx)))
			.on_key_down(cx.listener(move |s, event: &KeyDownEvent, _, cx| {
				if !event.is_held && matches!(event.keystroke.key.as_str(), "enter" | "space") {
					cx.stop_propagation();
					s.open_page(&keyboard, cx);
				}
			}))
			.when(tab.temporary, |tab| {
				tab.child(
					gpui::div()
						.flex_none()
						.text_size(typography::text_size(CAPTION_SIZE))
						.text_color(ui_theme::rgb(TEXT_MUTED))
						.child("Temporary"),
				)
			})
			.child(ConversationTabLabel {
				id: format!("header-{}", tab.id),
				state: self.conversation_status(&tab.id),
				title: tab.label.clone(),
			});

		if tab.closable {
			let close = tab.id.clone();
			let keyboard = close.clone();

			element = element.child(
				gpui::div()
					.id(SharedString::from(format!("conversation-close-{}", tab.id)))
					.debug_selector({
						let id = tab.id.clone();

						move || format!("conversation-close-{id}")
					})
					.role(Role::Button)
					.aria_label(format!("{} ({})", tab.dismiss_label(), tab.label))
					.hover_hint(if tab.temporary {
						"Discard this temporary Side chat"
					} else {
						"Hide this tab. Reopen it from Side chats."
					})
					.tab_index(0)
					.size(gpui::px(16.))
					.flex_none()
					.flex()
					.items_center()
					.justify_center()
					.rounded(gpui::px(4.))
					.opacity(if active { 0.7 } else { 0.4 })
					.hover(|style| style.opacity(1.).bg(ui_theme::rgba(HOVER_FILL)))
					.on_click(cx.listener(move |s, _, _, cx| {
						cx.stop_propagation();
						s.close_page(&close, cx);
					}))
					.on_key_down(cx.listener(move |s, event: &KeyDownEvent, _, cx| {
						if !event.is_held
							&& matches!(event.keystroke.key.as_str(), "enter" | "space")
						{
							cx.stop_propagation();
							s.close_page(&keyboard, cx);
						}
					}))
					.child(workspace_symbols::icon_sized(Symbol::Close, 10.)),
			);
		}

		element.into_any_element()
	}
}

#[cfg(any(test, feature = "visual-capture"))]
impl AgentSurface {
	pub(in crate::shell::agent_surface) fn visual_side_chat_tabs(
		&mut self,
		root: &str,
		cx: &mut Context<Self>,
	) {
		self.visual_workspace_fixture(cx);

		self.work_board.graph = false;
		self.workspace.graph_expanded = false;

		self.show_conversation_view();

		let snapshot = self.snapshot.as_mut().expect("fixture snapshot");
		let source =
			snapshot.work_items.iter_mut().find(|work| work.id == root).expect("fixture root");

		source.kind = AgentWorkKindDto::Manager;
		source.codex_thread_id = Some(format!("source-{root}"));

		let source = source.clone();
		let runtime = EntityId::new("side-chat-fixture").expect("fixture runtime");

		snapshot.runtime_source = Some(runtime.clone());

		let mut branches = Vec::new();

		for (id, title, display) in
			[("side-one", "Architecture", "Side chat 1"), ("side-two", "Tradeoffs", "Side chat 2")]
		{
			let mut work = source.clone();

			work.id = id.into();
			work.title = title.into();
			work.parent_goal_id = Some(root.into());
			work.codex_thread_id = Some(format!("native-{id}"));
			work.active_turn_id = None;

			snapshot.conversation_titles.insert(format!("native-{id}"), display.into());
			snapshot.side_chat_sources.insert(id.into(), root.into());
			snapshot.work_items.push(work);
			branches.insert(
				0,
				PromptForkStatus {
					model_provider: None,
					work_id: EntityId::new(root).expect("fixture source"),
					thread_id: WireText::new(format!("source-{root}")).expect("fixture thread"),
					review_token: WireText::new(format!("review-{id}")).expect("fixture review"),
					target_work_id: EntityId::new(id).expect("fixture work"),
					target_thread_id: Some(
						WireText::new(format!("native-{id}")).expect("fixture target"),
					),
					boundary: PromptForkBoundary::AttachedAfterTurn,
					phase: PromptForkPhase::Forked,
					edit_receipt_id: None,
				},
			);
		}

		self.workspace.pages.extend(["side-one".into(), "side-two".into()]);
		self.open_page(root, cx);

		self.workspace.attached = Panel {
			owner: Some((root.into(), runtime)),
			result: Some(AttachedBranchesResult::Available { branches, truncated: false }),
			..Default::default()
		};
		self.workspace.graph_visible = false;
		self.workspace.agent_tree_visible = false;
	}
}

#[cfg(test)]
#[path = "agent_conversation_tab_tests.rs"]
mod tests;
