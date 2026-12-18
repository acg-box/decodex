//! Conversation-first desktop presentation. All displayed work comes from the service.
use std::{mem, rc::Rc};

use gpui::{
	AnyElement, App, DispatchPhase, Div, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
	PathBuilder, Pixels, Point, ScrollEvent, Stateful,
};
use graph::{Layout, Node};
use ui_theme::{
	AGENT_SIDEBAR_MATERIAL, BLUE, BODY_LINE_HEIGHT, BODY_SIZE, CONTROL_MARGIN, HOVER_FILL,
	SELECTED_HOVER_FILL, TEXT, TEXT_MUTED, TREE_ROW_HEIGHT, WARNING,
};

#[cfg(test)] use crate::shell::agent_surface::ConversationWorkingDirectory;
#[cfg(any(test, feature = "visual-capture"))]
use crate::shell::agent_surface::{
	AgentRequestResult, AgentSnapshotResult, ConversationReasoningEffort,
};
use crate::{
	frame_trace,
	shell::{
		Shell, WINDOW_CONTROLS_CLEARANCE,
		agent_surface::{
			AgentDispatchStateDto, AgentHistoryResult, AgentSnapshotDto, AgentSurface,
			AgentWorkItemDto, Context, DELIVERY_UNCONFIRMED, FluentBuilder, InteractiveElement,
			IntoElement, LoadState, ParentElement, Role, SharedString, StatefulInteractiveElement,
			Styled, SubmitComposer, Window, catalog_browser, dock, graph,
			native_agents::NativeConnection,
			ui_theme,
			ui_theme::{
				CAPTION_SIZE, CONVERSATION_HEADER_HEIGHT, CONVERSATION_INSET, CONVERSATION_WIDTH,
				PANEL_DIVIDER, SELECTED_FILL, WORKSPACE_RADIUS,
			},
			workspace_size,
		},
		workspace_symbols,
	},
	ui_feedback::{self, Feedback, Tone},
	ui_layout, ui_loading,
	ui_motion::{self, HoverHint as _, OverflowLabel, SmoothControl, Viewport},
	ui_theme::{WORKSPACE_GUTTER, typography},
	ui_working::Welcome,
};
use decodex_protocol::{
	AgentAccountQuotaRecovery, AgentWorkKindDto, MissingChatFolder, work::Agent,
};
#[cfg(any(test, feature = "visual-capture"))]
use decodex_protocol::{
	AgentDependencyDto,
	AgentDispatchStateDto::{Idle, Running},
	AgentWorkStatusDto::{Open, Resolved, UserDecision},
};

pub(super) const ARCHIVED_MESSAGE: &str = "Archived";
pub(super) const THREAD_LOCKED_MESSAGE: &str = "In use by another app";

const PARENT_MANAGED_MESSAGE: &str = "Continue in parent chat";
const NATIVE_CONNECTION_FAILED_MESSAGE: &str = "Could not connect to this conversation.";
const NATIVE_CONNECTING_MESSAGE: &str = "Connecting to this conversation…";
const PROVIDER_MISMATCH_MESSAGE: &str = "This conversation uses a different provider.";

#[derive(Clone)]
pub(super) struct PageView {
	scope: Option<String>,
	selected: Option<String>,
	pan: (f32, f32),
	zoom: f32,
}

impl AgentSurface {
	pub(crate) fn panel_glyph(index: usize) -> AnyElement {
		action_icon(["workspace-sidebar", "workspace-graph", "workspace-agents"][index])
			.expect("known panel glyph")
	}

	pub(crate) fn workspace_panels(&self, window: &Window) -> [(bool, bool); 3] {
		if self.workspace_connecting() {
			return [(false, false); 3];
		}

		let layout = self.workspace_panel_layout(window);
		let available = self.reserve_workspace_panels();

		[
			(layout.navigation_expanded() && !self.workspace.sidebar_peek, true),
			(self.workspace.graph_visible && available, available),
			(layout.collaboration_exposed(window.viewport_size().width.into()), available),
		]
	}

	pub(crate) fn toggle_workspace_sidebar(&mut self, window: &Window, cx: &mut Context<Self>) {
		let (expanded, enabled) = self.workspace_panels(window)[0];

		if !enabled {
			return;
		}

		ui_motion::begin_interaction();

		self.set_navigation_sidebar_open(!expanded);
		cx.notify();
	}

	pub(super) fn set_navigation_sidebar_open(&mut self, open: bool) {
		if open {
			self.workspace.chat_expanded = false;
		}

		self.workspace.sidebar_visible = open;

		self.workspace.sidebar_forced_open.set(open);

		self.workspace.sidebar_peek = false;

		self.workspace.sidebar_hover_intent.cancel();
	}

	pub(crate) fn toggle_focused_content(&mut self, cx: &mut Context<Self>) {
		if self.workspace_connecting() || self.automations_visible() {
			return;
		}
		if self.workspace.graph_expanded {
			self.toggle_graph_fullscreen(cx);
		} else if self.workspace.chat_expanded {
			self.toggle_chat_fullscreen(cx);
		} else if self.workspace.focused_panel == Some(super::workspace_size::Panel::Bottom)
			&& self.workspace.graph_visible
		{
			self.toggle_graph_fullscreen(cx);
		} else {
			self.toggle_chat_fullscreen(cx);
		}
	}

	pub(super) fn toggle_graph_fullscreen(&mut self, cx: &mut Context<Self>) {
		self.reveal_relations_after_resize();

		self.workspace.graph_expanded = !self.workspace.graph_expanded;
		self.workspace.chat_expanded = false;

		cx.notify();
	}

	pub(super) fn toggle_chat_fullscreen(&mut self, cx: &mut Context<Self>) {
		if self.workspace.graph_expanded {
			self.reveal_relations_after_resize();
		}

		self.workspace.focused_panel = None;
		self.workspace.chat_expanded = !self.workspace.chat_expanded;
		self.workspace.graph_expanded = false;

		cx.notify();
	}

	pub(crate) fn toggle_workspace_graph(&mut self, cx: &mut Context<Self>) {
		if self.workspace_connecting() || self.automations_visible() {
			return;
		}
		if self.workspace.graph_expanded {
			self.reveal_relations_after_resize();
		}

		self.workspace.graph_visible = !self.workspace.graph_visible;
		self.workspace.graph_expanded = false;

		cx.notify();
	}

	// Unknown data must not collapse panels that the workspace intends to show.
	pub(super) fn reserve_workspace_panels(&self) -> bool {
		!self.automations_visible()
			&& self.snapshot.as_ref().is_none_or(|snapshot| !snapshot.work_items.is_empty())
	}

	pub(super) fn root_id(&self) -> Option<String> {
		Self::snapshot_root(self.snapshot.as_ref()?).map(str::to_owned)
	}

	fn snapshot_root(snapshot: &AgentSnapshotDto) -> Option<&str> {
		snapshot
			.agents
			.iter()
			.find(|agent| {
				agent.assistant && snapshot.work_items.iter().any(|work| work.id == agent.id)
			})
			.map(|agent| agent.id.as_str())
			.or_else(|| {
				snapshot
					.work_items
					.iter()
					.find(|work| work.parent_goal_id.is_none())
					.map(|work| work.id.as_str())
			})
	}

	pub(super) fn open_page(&mut self, id: &str, cx: &mut Context<Self>) {
		if let Some((owner, thread)) = self.native_agents.pages.get(id).cloned() {
			self.open_native_agent(&owner, &thread, cx);

			return;
		}

		self.open_work_conversation(id, None, cx);
	}

	pub(super) fn open_work_conversation(
		&mut self,
		id: &str,
		thread: Option<&str>,
		cx: &mut Context<Self>,
	) {
		let Some(work) = self.conversation_record(id).cloned() else {
			return;
		};
		let archived = self.work_is_archived(id);

		if !archived {
			self.workspace.archives.viewed = None;

			self.reveal_navigation_conversation(id, cx);
		}

		let thread = (!archived)
			.then(|| {
				thread.map(str::to_owned).or_else(|| {
					(work.kind == AgentWorkKindDto::Task)
						.then(|| work.codex_thread_id.clone())
						.flatten()
				})
			})
			.flatten();
		let editor_ready = thread.is_some()
			|| work.parent_goal_id.is_some() && work.kind != AgentWorkKindDto::Manager
			|| self.composer_manager.as_deref() == Some(id);

		// Explicit conversation navigation releases a previous graph inspection.
		// Keep the camera; the newly opened conversation supplies the card highlight.
		self.clear_relation_selection();
		self.keep_edited_preview(cx);
		self.show_conversation_view();
		self.workspace.closing_pages.remove(id);

		self.handoffs.read_on_open = self
			.snapshot
			.as_ref()
			.filter(|_| {
				!archived
					&& thread
						.as_ref()
						.is_none_or(|thread| work.codex_thread_id.as_ref() == Some(thread))
			})
			.and_then(|snapshot| self.handoffs.item_for(snapshot, &work))
			.filter(|handoff| handoff.result)
			.map(|handoff| (handoff.work, handoff.key));

		if self.selected.as_deref() == Some(id)
			&& self.native_agents.selected.as_ref().map(|(_, thread)| thread) == thread.as_ref()
			&& editor_ready
		{
			if self.handoffs.read_on_open.is_some() {
				self.load_history(cx);
			}

			cx.notify();

			return;
		}

		let previous_page = self.conversation_page();

		self.close_native_agent(cx);
		self.release_previous_conversation(id, cx);
		self.restore_manager_composer(id, cx);

		if let Some((old, history)) = &self.history {
			self.timeline.cache.insert(old.clone(), history.clone());
		}

		if self.root_id().as_deref() != Some(id) && !self.workspace.pages.iter().any(|p| p == id) {
			self.workspace.pages.push(id.to_owned());
		}
		if self.selected.as_deref() != Some(id) {
			self.restore_page_view(id);

			// Dock visibility is global; conversation navigation only restores graph inspection.
			self.workspace.graph_expanded = false;
		}

		self.cancel_model_settings_read();
		self.reset_live_reviewer();
		self.reset_permission_profiles();
		self.reset_task_models();
		self.reset_hook_settings();
		self.reset_native_goal();
		self.clear_activity_detail();
		self.reset_recap();
		self.reset_sample();
		self.reset_prompt_edit();

		self.selected = Some(id.to_owned());
		self.workspace.connection_details_expanded = false;
		self.history = self.timeline.cache.get(id).cloned().map(|h| (id.to_owned(), h));
		self.workspace.details_visible = false;
		self.request = None;
		self.request_task = None;

		if let Some(thread) = thread {
			self.enter_native_conversation(id, &thread, cx);
		} else {
			self.load_history(cx);

			if !archived {
				self.sync_request(cx);
			}
		}

		self.restore_collaboration_sidebar(previous_page);
		self.refresh_conversation_cost(cx);
		cx.notify();
	}

	fn restore_page_view(&mut self, id: &str) {
		if let Some(old) = &self.selected {
			self.workspace.page_views.insert(
				old.clone(),
				PageView {
					scope: self.workspace.graph_scope.clone(),
					selected: self.workspace.graph_selected.clone(),
					pan: self.workspace.graph_pan,
					zoom: self.workspace.graph_zoom,
				},
			);
		}

		let saved = self.workspace.page_views.get(id).cloned().unwrap_or_else(|| PageView {
			scope: self
				.snapshot
				.as_ref()
				.and_then(|snap| snap.work_items.iter().find(|w| w.id == id))
				.and_then(|w| {
					if w.kind == AgentWorkKindDto::Manager {
						Some(w.id.clone())
					} else {
						w.parent_goal_id.clone()
					}
				}),
			selected: Some(id.to_owned()),
			pan: (0.0, 0.0),
			zoom: 0.85,
		});

		if !self.dock_open() {
			self.workspace.graph_scope = saved.scope;
			self.workspace.graph_selected = saved.selected;
			self.workspace.graph_pan = saved.pan;
			self.workspace.graph_zoom = saved.zoom;
		}
	}

	fn release_previous_conversation(&mut self, id: &str, cx: &mut Context<Self>) {
		if self.selected.as_deref() != Some(id) {
			// Cancel against the outgoing editor before parking or replacing its draft.
			self.cancel_dictation(cx);
			self.reset_automatic_recap();
			self.reset_voice_settings();
			self.reset_resources();
			self.clear_usage_estimate();
			self.reset_integrations();
			self.resource_form.feedback.clear();
		}
	}

	pub(super) fn restore_manager_composer(&mut self, id: &str, cx: &mut Context<Self>) {
		let is_manager = self.workspace.new_conversation.as_deref() == Some(id)
			|| self.conversation_record(id).is_some_and(|work| {
				work.parent_goal_id.is_none() || work.kind == AgentWorkKindDto::Manager
			});

		if is_manager {
			let previous = self.visible_composer_owner();

			if previous.as_deref() != Some(id) {
				if let Some(previous) = previous {
					self.draft_profiles
						.tasks
						.insert(previous.clone(), mem::take(&mut self.task_references));
					self.draft_profiles
						.files
						.insert(previous.clone(), mem::take(&mut self.attachments));
					self.draft_profiles
						.texts
						.insert(previous, self.composer.read(cx).content().into());
				}

				self.attachments = self.draft_profiles.files.remove(id).unwrap_or_default();
				self.task_references = self.draft_profiles.tasks.remove(id).unwrap_or_default();
				self.composer_menu = None;

				let draft = self.draft_profiles.texts.get(id).cloned().unwrap_or_default();

				self.composer.update(cx, |input, cx| {
					input.set_content(&draft, cx);
					input.set_placeholder("Message", cx);
				});
			}

			self.composer_manager = Some(id.into());
		}
	}

	pub(super) fn close_page(&mut self, id: &str, cx: &mut Context<Self>) {
		if let Some((root, thread)) = self.temporary_tab(id) {
			self.end_temporary_side_chat(id, root, thread, cx);

			return;
		}

		if self.workspace.preview_page.as_deref() == Some(id) {
			self.workspace.preview_page = None;
		}

		let attached = self
			.snapshot
			.as_ref()
			.is_some_and(|snapshot| self.workspace.attached.family_root(id, snapshot).is_some());

		if attached {
			self.workspace.closing_pages.insert(id.to_owned());
		} else {
			self.workspace.pages.retain(|page| page != id);
			self.workspace.closing_pages.remove(id);
		}
		if self.conversation_page().as_deref() == Some(id)
			&& let Some(root) = self
				.snapshot
				.as_ref()
				.and_then(|snapshot| self.workspace.attached.family_root(id, snapshot))
				.map(str::to_owned)
				.or_else(|| self.root_id())
		{
			self.open_page(&root, cx);
		}

		self.workspace.collaboration_open_pages.remove(id);
		self.timeline.native_cache.retain(|(work, _), _| work != id);
		cx.notify();
	}

	pub(super) fn workspace_action(
		&self,
		id: String,
		label: String,
		action: impl Fn(&mut Self, &mut Context<Self>) + 'static,
		cx: &mut Context<Self>,
	) -> AnyElement {
		self.workspace_action_with_availability(id, label, true, action, cx)
	}

	pub(super) fn workspace_action_with_availability(
		&self,
		id: String,
		label: String,
		available: bool,
		action: impl Fn(&mut Self, &mut Context<Self>) + 'static,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let is_tab = id.starts_with("page-");
		let is_tree = id.starts_with("agent-open-") || id.starts_with("native-agent-open-");
		let is_event = id.starts_with("event-");
		let (is_prompt, active) = self.classify_workspace_action(&id, is_tab);
		let accessible = action_accessible_label(&id, &label);
		let icon = action_icon(&id);
		let restores_focus = id.starts_with("graph-usage-");
		let icon_only = icon.is_some();
		let show_tip = icon_only;
		let tip = accessible.clone();
		let action = Rc::new(action);
		let keyboard = action.clone();
		let debug_id = id.clone();
		let label_id = format!("overflow-{id}");

		gpui::div()
			.debug_selector(move || debug_id)
			.id(SharedString::from(id))
			.when(available, |button| {
				button
					.role(if is_tab { Role::Tab } else { Role::Button })
					.aria_selected(active)
					.tab_index(0)
			})
			.when(!available, |button| button.role(Role::Label).opacity(0.5))
			.when(active && !is_tab, |row| row.bg(ui_theme::rgba(SELECTED_FILL)))
			.aria_label(if available { accessible } else { format!("{accessible} (unavailable)") })
			.when(available && show_tip, |button| button.hover_hint(tip.clone()))
			.px_2()
			.py_1()
			.flex()
			.items_center()
			.when(icon_only, |button| ui_theme::inline_action_size(button).p_0().justify_center())
			.rounded(gpui::px(8.0))
			.when(available, |button| button.cursor_pointer())
			.when(available && !is_tree && !is_tab, |button| {
				button.hover(move |s| {
					s.bg(crate::ui_theme::rgba(if active {
						SELECTED_HOVER_FILL
					} else {
						HOVER_FILL
					}))
				})
			})
			.when(available && is_tree, |button| {
				button.hover(|s| s.text_color(crate::ui_theme::rgb(TEXT)))
			})
			.when(available, |button| {
				button
					.on_click(cx.listener(move |s, _, window, cx| {
						if is_tree || is_tab {
							cx.stop_propagation();
						}

						action(s, cx);

						if restores_focus {
							restore_shell_focus(window, cx);
						}
					}))
					.on_key_down(cx.listener(move |s, event: &KeyDownEvent, window, cx| {
						if !event.is_held
							&& ["enter", "space"].contains(&event.keystroke.key.as_str())
						{
							keyboard(s, cx);

							if restores_focus {
								restore_shell_focus(window, cx);
							}

							cx.stop_propagation();
						}
					}))
			})
			.when(is_tree, |button| {
				button
					.px_0()
					.py_0()
					.h(typography::control_height(TREE_ROW_HEIGHT))
					.w_full()
					.min_w_0()
			})
			.when(is_tab, |button| {
				button
					.h(gpui::px(26.))
					.py_0()
					.px(gpui::px(10.))
					.w_full()
					.min_w_0()
					.text_size(typography::text_size(12.))
					.line_height(typography::text_size(18.))
					.text_color(crate::ui_theme::rgb(if active { TEXT } else { TEXT_MUTED }))
					.hover(|style| style.text_color(crate::ui_theme::rgb(TEXT)))
			})
			.when(is_event || is_prompt, |button| button.w_full().min_w_0())
			.child(if let Some(icon) = icon {
				icon
			} else if is_tree {
				OverflowLabel { id: SharedString::from(label_id).into(), text: label.into() }
					.into_any_element()
			} else {
				gpui::div()
					.min_w_0()
					.when(is_prompt, |text| text.flex_1())
					.when(!is_event && !is_prompt, |text| text.whitespace_nowrap().text_ellipsis())
					.child(label)
					.into_any_element()
			})
			.smooth()
			.enabled(!is_tree)
			.into_any_element()
	}

	fn classify_workspace_action(&self, id: &String, is_tab: bool) -> (bool, bool) {
		let is_prompt = id.starts_with("prompt-")
			|| id.starts_with("saved-prompt-")
			|| id.starts_with("discard-prompt-");
		let active = if is_tab {
			self.conversation_page().as_deref() == id.strip_prefix("page-")
		} else if let Some(work) = id.strip_prefix("sidebar-") {
			self.selected.as_deref() == Some(work)
		} else if *id == "agent-home" {
			self.selected == self.root_id()
		} else {
			false
		};

		(is_prompt, active)
	}

	pub(super) fn workspace_button(
		&self,
		id: String,
		label: String,
		action: impl Fn(&mut Self, &mut Context<Self>) + 'static,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let action = Rc::new(action);
		let click = action.clone();

		ui_theme::settings_button(id, label)
			.text_color(ui_theme::rgb(BLUE))
			.on_click(cx.listener(move |s, _, _, cx| click(s, cx)))
			.on_key_down(cx.listener(move |s, event: &KeyDownEvent, _, cx| {
				if !event.is_held && ["enter", "space"].contains(&event.keystroke.key.as_str()) {
					action(s, cx);

					cx.stop_propagation();
				}
			}))
			.smooth()
			.into_any_element()
	}

	pub(super) fn workspace_sidebar(
		&self,
		window: &mut Window,
		cx: &mut Context<Self>,
	) -> AnyElement {
		self.render_navigation_sidebar(window, cx)
	}

	pub(super) fn conversation_pages(&self) -> Vec<(String, String, bool)> {
		let open = &self.workspace.pages;
		let mut pages = self
			.root_id()
			.map(|id| {
				let name = self
					.snapshot
					.as_ref()
					.and_then(|s| s.work_items.iter().find(|w| w.id == id))
					.map(|w| self.conversation_label(w))
					.unwrap_or_else(|| "Agent".into());

				vec![(id, name, false)]
			})
			.unwrap_or_default();

		if let Some(snapshot) = &self.snapshot {
			pages.extend(open.iter().filter(|id| Some(*id) != self.root_id().as_ref()).filter_map(
				|id| {
					self.native_page_label(id)
						.or_else(|| {
							snapshot
								.work_items
								.iter()
								.find(|w| &w.id == id)
								.map(|w| self.conversation_label(w))
						})
						.map(|label| (id.clone(), label, true))
				},
			));
		}

		pages
	}

	pub(super) fn conversation_status(&self, id: &str) -> String {
		if let Some((owner, thread)) = self.native_agents.pages.get(id) {
			return self
				.native_agents
				.lists
				.get(owner)
				.into_iter()
				.flatten()
				.find(|a| &a.thread_id == thread)
				.map(|a| a.status.clone())
				.unwrap_or_default();
		}

		self.snapshot
			.as_ref()
			.and_then(|snapshot| {
				snapshot
					.work_items
					.iter()
					.find(|w| w.id == id)
					.map(|w| super::graph::state_in(snapshot, w).0.to_string())
			})
			.unwrap_or_default()
	}

	pub(crate) fn workspace_connecting(&self) -> bool {
		// Before the first snapshot, there is no workspace state to present as empty
		// or disconnected. Use the same loading surface throughout service startup.
		(self.snapshot.is_none()
			&& matches!(
				self.displayed_load_state(),
				LoadState::Idle
					| LoadState::Loading
					| LoadState::Unavailable
					| LoadState::AccountQuotaRecovery(_)
			))
			|| (self.connection_initializing()
				&& self.snapshot.as_ref().is_none_or(|snapshot| snapshot.runtime_source.is_none()))
	}

	pub(super) fn connection_initializing(&self) -> bool {
		self.snapshot.as_ref().is_some_and(|s| s.connection_initializing)
	}

	pub(super) fn missing_chat_folder(&self) -> Option<&MissingChatFolder> {
		let (owner, AgentHistoryResult::Available { missing_folder: Some(missing), .. }) =
			self.history.as_ref()?
		else {
			return None;
		};
		let item = self.conversation_record(owner)?;

		(self.selected.as_ref() == Some(owner)
			&& item.codex_thread_id.as_deref() == Some(missing.thread_id.as_str())
			&& item.dispatch_state == AgentDispatchStateDto::Idle
			&& item.active_turn_id.is_none())
		.then_some(missing)
	}

	pub(super) fn composer_unavailable_reason(&self) -> Option<&'static str> {
		if let LoadState::AccountQuotaRecovery(recovery) = self.displayed_load_state() {
			return Some(quota_recovery_message(*recovery));
		}

		if self.native_agents.selected.is_some() {
			return match self.native_agents.connection {
				NativeConnection::ParentManaged => Some(PARENT_MANAGED_MESSAGE),
				NativeConnection::Failed(_) => Some(NATIVE_CONNECTION_FAILED_MESSAGE),
				NativeConnection::Checking { .. } => Some(NATIVE_CONNECTING_MESSAGE),
				NativeConnection::Ready => None,
			};
		}
		if self.selected_is_archived() {
			return Some(ARCHIVED_MESSAGE);
		}
		if self.uncertain {
			return Some(DELIVERY_UNCONFIRMED);
		}
		if matches!(self.displayed_load_state(), LoadState::Unavailable | LoadState::Stale) {
			return Some("Service unavailable.");
		}
		if self.connection_initializing() {
			return Some("Connecting to Codex…");
		}
		if self.is_new_conversation() {
			return None;
		}
		if !self.draft_owner_available() {
			return Some("Draft conversation unavailable. Select another conversation.");
		}
		if self.missing_chat_folder().is_some() {
			return Some("Working folder is unavailable.");
		}
		if self.selected_provider_mismatch().is_some() {
			return Some(PROVIDER_MISMATCH_MESSAGE);
		}

		let selected = self.selected.as_deref()?;
		let snapshot = self.snapshot.as_ref()?;
		let root = self.root_id();

		for event in &snapshot.pending_events {
			if event.work_item_id != selected && Some(&event.work_item_id) != root.as_ref() {
				continue;
			}

			let reason = match event.event_kind.as_str() {
				"thread_in_use_needs_attention" if event.work_item_id == *selected =>
					THREAD_LOCKED_MESSAGE,
				"thread_in_use_needs_attention" => continue,
				"reconnection_needs_attention" => match self.connection_failure_detail() {
					Some("Agent process requires recovery: SelectWorkingDirectory") =>
						"Working folder is unavailable. Restore it to continue.",
					_ => "Reconnecting to Codex…",
				},
				"configuration_needs_attention" => "Agent configuration unavailable.",
				"recovery_needs_attention" | "wake_failed" => "Could not resume this conversation.",
				_ => continue,
			};

			return Some(reason);
		}

		snapshot
			.work_items
			.iter()
			.find(|w| w.id == selected)
			.filter(|w| w.dispatch_state == AgentDispatchStateDto::Unknown)
			.map(|_| "Connection interrupted. Checking status…")
	}

	fn connection_failure_detail(&self) -> Option<&str> {
		let selected = self.selected.as_ref()?;
		let event = self.snapshot.as_ref()?.pending_events.iter().rev().find(|e| {
			&e.work_item_id == selected
				&& matches!(
					e.event_kind.as_str(),
					"reconnection_needs_attention" | "recovery_needs_attention" | "wake_failed"
				)
		})?;
		let (owner, AgentHistoryResult::Available { entries, .. }) = self.history.as_ref()? else {
			return None;
		};

		if owner != selected {
			return None;
		}

		entries
			.iter()
			.find(|entry| entry.id == event.id && entry.kind == "system")
			.map(|entry| entry.text.as_str())
	}

	fn native_connection_notice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
		self.native_agents.selected.as_ref()?;

		let feedback = match &self.native_agents.connection {
			NativeConnection::Failed(message) => Feedback::error(message),
			NativeConnection::Checking { .. } => Feedback::loading(NATIVE_CONNECTING_MESSAGE),
			_ => return None,
		};

		Some(
			ui_feedback::status_row(
				"conversation-unavailable",
				feedback.tone,
				"",
				&feedback.message,
				feedback.icon(),
			)
			.debug_selector(|| "conversation-unavailable".into())
			.when(matches!(self.native_agents.connection, NativeConnection::Failed(_)), |row| {
				row.child(self.workspace_button(
					"native-connect-retry".into(),
					"Retry".into(),
					|s, cx| s.retry_native_connection(cx),
					cx,
				))
			})
			.into_any_element(),
		)
	}

	fn provider_connection_notice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
		if !self.uncertain
			&& let Some((original, current)) = self.selected_provider_mismatch()
		{
			return Some(
				ui_feedback::read_only_row(
					"conversation-unavailable",
					"Different provider",
					&format!(
						"Fork to “{}”; this chat stays on “{}”. Nothing is sent.",
						current.as_str(),
						original.as_str()
					),
					workspace_symbols::icon_sized(workspace_symbols::Symbol::Fork, 14.),
				)
				.debug_selector(|| "conversation-unavailable".into())
				.child(self.workspace_button(
					"provider-create-branch".into(),
					"Fork".into(),
					|s, cx| s.review_provider_branch(cx),
					cx,
				))
				.into_any_element(),
			);
		}

		None
	}

	fn missing_folder_notice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
		let missing = self.missing_chat_folder()?;
		let choose = catalog_browser::quick_action(
			"restore-chat-folder".into(),
			workspace_symbols::Symbol::NavigationFolder,
			"Choose working folder".into(),
			cx,
			|s, _, cx| s.choose_chat_folder(cx),
		);

		Some(
			ui_feedback::locked_composer_row(
				"conversation-unavailable",
				Tone::Warning,
				"Working folder unavailable",
				"Choose a folder to reply.",
				Some(missing.cwd.as_str()),
				vec![choose],
			)
			.into_any_element(),
		)
	}

	fn waiting_connection_notice(&self, cx: &mut Context<Self>) -> AnyElement {
		ui_feedback::read_only_row(
			"conversation-unavailable",
			"Waiting for connection",
			"Nothing sent yet.",
			Tone::Neutral.icon(),
		)
		.debug_selector(|| "conversation-unavailable".into())
		.child(self.workspace_button(
			"cancel-waiting-send".into(),
			"Cancel send".into(),
			|s, cx| s.cancel_waiting_send(cx),
			cx,
		))
		.into_any_element()
	}

	pub(super) fn connection_notice(
		&self,
		reason: &'static str,
		cx: &mut Context<Self>,
	) -> AnyElement {
		if self.waiting_for_reconnect() {
			return self.waiting_connection_notice(cx);
		}

		if let LoadState::AccountQuotaRecovery(recovery) = self.displayed_load_state() {
			return connection_recovery_notice(
				quota_recovery_message(*recovery),
				crate::shell::Destination::Accounts,
			);
		}
		if let Some(notice) = self.native_connection_notice(cx) {
			return notice;
		}
		if let Some(notice) = self.provider_connection_notice(cx) {
			return notice;
		}
		if let Some(notice) = self.missing_folder_notice(cx) {
			return notice;
		}

		if reason == PARENT_MANAGED_MESSAGE {
			return ui_feedback::read_only_row(
				"conversation-unavailable",
				PARENT_MANAGED_MESSAGE,
				"This chat is read-only.",
				workspace_symbols::icon_sized(workspace_symbols::Symbol::TeamParent, 14.),
			)
			.debug_selector(|| "conversation-unavailable".into())
			.child(self.workspace_button(
				"native-open-parent".into(),
				"Open parent".into(),
				|s, cx| s.open_native_parent(cx),
				cx,
			))
			.into_any_element();
		}
		if reason == THREAD_LOCKED_MESSAGE {
			return ui_feedback::read_only_row(
				"conversation-unavailable",
				THREAD_LOCKED_MESSAGE,
				"Sending is disabled here.",
				workspace_symbols::icon_sized(workspace_symbols::Symbol::Lock, 14.),
			)
			.debug_selector(|| "conversation-unavailable".into())
			.into_any_element();
		}

		let detail = self.connection_failure_detail();

		if !self.uncertain
			&& let Some(message) = detail.and_then(account_connection_message)
		{
			return ui_feedback::status_row(
				"conversation-unavailable",
				Tone::Error,
				"",
				message,
				Tone::Error.icon(),
			)
			.debug_selector(|| "conversation-unavailable".into())
			.child(connection_settings_action(crate::shell::Destination::Accounts))
			.into_any_element();
		}

		let row = ui_feedback::status_row(
			"conversation-unavailable",
			Tone::Warning,
			"",
			reason,
			Tone::Warning.icon(),
		)
		.debug_selector(|| "conversation-unavailable".into())
		.when(detail.is_some(), |d| {
			d.child(
				gpui::div().flex().items_center().child(
					gpui::div()
						.id("connection-details")
						.role(Role::Button)
						.aria_label("Technical details")
						.aria_expanded(self.workspace.connection_details_expanded)
						.tab_index(0)
						.cursor_pointer()
						.flex()
						.items_center()
						.gap(gpui::px(5.))
						.h(gpui::px(20.))
						.text_size(typography::text_size(11.))
						.text_color(crate::ui_theme::rgb(TEXT_MUTED))
						.hover(|s| s.text_color(crate::ui_theme::rgb(TEXT)))
						.child("Details")
						.child(workspace_symbols::disclosure_chevron(
							"connection-details-chevron",
							self.workspace.connection_details_expanded,
						))
						.on_click(cx.listener(|s, _, _, cx| {
							s.toggle_connection_details(cx);
						}))
						.on_key_down(cx.listener(|s, event: &KeyDownEvent, _, cx| {
							if ["enter", "space"].contains(&event.keystroke.key.as_str()) {
								s.toggle_connection_details(cx);
								cx.stop_propagation();
							}
						}))
						.smooth(),
				),
			)
		});

		self.render_connection_detail(detail, row)
	}

	fn render_connection_detail(&self, detail: Option<&str>, row: Stateful<Div>) -> AnyElement {
		gpui::div()
			.w_full()
			.flex()
			.flex_col()
			.child(row)
			.child(ui_motion::disclosure(
				"connection-diagnostic",
				self.workspace.connection_details_expanded && detail.is_some(),
				gpui::div()
					.w_full()
					.pt(gpui::px(8.))
					.text_size(typography::text_size(11.))
					.line_height(typography::text_size(17.))
					.text_color(crate::ui_theme::rgb(TEXT_MUTED))
					.child(detail.unwrap_or_default().to_owned()),
			))
			.into_any_element()
	}

	pub(super) fn composer_footer(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
		// The parent overlays this transparent footer above the scrolling conversation.
		gpui::div().debug_selector(|| "composer-footer".into()).flex_none().w_full().child(
			gpui::div().w_full().flex().flex_col().child(self.conversation_activity(cx)).child(
				gpui::div()
					.debug_selector(|| "composer-input-region".into())
					.child(self.render_composer(window, cx)),
			),
		)
	}

	pub(super) fn selected_is_agent(&self) -> bool {
		self.is_new_conversation()
			|| self.selected.as_deref().is_some_and(|id| self.is_assistant_conversation(id))
			|| self.selected.is_none()
			|| self.selected == self.root_id()
			|| self.snapshot.as_ref().is_some_and(|snapshot| {
				snapshot.agents.iter().any(|agent| Some(&agent.id) == self.selected.as_ref())
					|| snapshot.work_items.iter().any(|work| {
						Some(&work.id) == self.selected.as_ref()
							&& work.kind == AgentWorkKindDto::Manager
					})
			})
	}

	pub(super) fn selected_has_conversation_composer(&self) -> bool {
		self.selected_is_agent()
			|| self
				.selected
				.as_deref()
				.and_then(|id| self.snapshot.as_ref()?.work_items.iter().find(|w| w.id == id))
				.is_some_and(|w| w.parent_goal_id.is_none() && w.kind == AgentWorkKindDto::Goal)
	}

	pub(super) fn render_transcript_view(
		&mut self,
		window: &mut Window,
		cx: &mut Context<Self>,
	) -> AnyElement {
		frame_trace::surface_render("transcript");

		self.prepare_transcript_history(window, cx);

		let selected = self.conversation_work();
		// Archiving changes write access, not the conversation's presentation.
		let is_agent = self.native_agents.selected.is_some()
			|| self.selected_has_conversation_composer()
			|| self.selected_is_archived();

		self.workspace_transcript(selected.as_ref(), is_agent, window, cx)
	}

	fn conversation_owns_requests(&self, work: &AgentWorkItemDto) -> bool {
		self.native_agents.selected.as_ref().is_none_or(|(owner, thread)| {
			owner == &work.id
				&& self.snapshot.as_ref().is_some_and(|snapshot| {
					snapshot.work_items.iter().any(|canonical| {
						canonical.id == work.id
							&& canonical.codex_thread_id.as_ref() == Some(thread)
					})
				})
		})
	}

	fn workspace_transcript(
		&mut self,
		selected: Option<&AgentWorkItemDto>,
		is_agent: bool,
		window: &mut Window,
		cx: &mut Context<Self>,
	) -> AnyElement {
		if self.is_new_conversation() {
			return self.conversation_start_prompt(true, cx);
		}
		if is_agent && selected.is_some_and(|work| self.conversation_start_visible(work, cx)) {
			return self.conversation_start_prompt(false, cx);
		}

		let scroll = self
			.timeline
			.scroll
			.entry(self.selected.clone().unwrap_or_default())
			.or_default()
			.clone();
		let voice_min_height = self.animate_voice_reading_space(&scroll, window, cx);
		let mut transcript = gpui::div()
			.debug_selector(|| "workspace-transcript".into())
			.id(SharedString::from(format!(
				"transcript-{}",
				self.selected.as_deref().unwrap_or("agent")
			)))
			// The viewport owns its size; history must not participate in the
			// surrounding flex containers' intrinsic-size measurements.
			.absolute()
			.inset_0()
			.min_w_0()
			.min_h_0()
			.overflow_hidden()
			.track_scroll(&scroll)
			.on_scroll(cx.listener(|s, event, window, cx| {
				s.scroll_history(event, Some(window.window_handle()), cx)
			}));

		if let Some(work) = selected {
			if let Some(snapshot) = &self.snapshot {
				let content = if is_agent {
					gpui::div()
						.debug_selector(|| "conversation-content".into())
						.min_h(gpui::px(voice_min_height))
						.pt(gpui::px(16.))
						.pb(gpui::px(self.workspace_composer_clearance()))
						.px(gpui::px(CONVERSATION_INSET))
						.line_height(typography::text_size(BODY_LINE_HEIGHT))
						.child(self.history_panel(work, cx))
						.when(self.conversation_owns_requests(work), |content| {
							content
								.when(
									snapshot.pending_events.iter().any(|e| {
										e.work_item_id == work.id
											&& e.event_kind.ends_with("_pending")
									}) && self.request.is_none(),
									|row| row.child(self.pending_panel(snapshot, work, cx)),
								)
								.child(self.misalignment_panel(work, cx))
								.child(self.guardian_panel(work, cx))
								.child(self.request_panel(snapshot, work, cx))
						})
				} else {
					gpui::div().child(self.details(snapshot, work, cx))
				};

				transcript = transcript.child(self.anchored_native_content(
					workspace_size::conversation_column(content).into_any_element(),
				));
			}
		} else if self.snapshot.is_none() {
			transcript = self.append_transcript_footer(transcript);
		} else {
			transcript = transcript.child(self.workspace_welcome(window, cx));
		}

		let fill_owner = cx.entity().downgrade();
		let fill_key = self.selected.clone();
		// Measure after layout, including folded process rows and the composer inset.
		let fill_viewport = move |_: Vec<gpui::Bounds<Pixels>>, _: &mut Window, cx: &mut App| {
			let Some(entity) = fill_owner.upgrade() else {
				return;
			};
			let state = entity.read(cx);

			if state.selected != fill_key || !state.history_viewport_fill_ready() {
				return;
			}

			let owner = fill_owner.clone();
			let key = fill_key.clone();

			cx.defer(move |cx| {
				let _ = owner.update(cx, |s, cx| {
					if s.selected == key
						&& key.as_ref().is_some_and(|key| s.history_viewport_underfilled(key))
					{
						s.prefetch_older_history(cx);
					}
				});
			});
		};

		gpui::div()
			.on_children_prepainted(fill_viewport)
			.size_full()
			.flex_1()
			.min_h_0()
			.min_w_0()
			.relative()
			.flex()
			.child(self.anchored_native_viewport(transcript.into_any_element(), scroll.clone()))
			.when(is_agent, |viewport| viewport.children(self.native_pagination_feedback(cx)))
			.into_any_element()
	}

	fn append_transcript_footer(&mut self, mut transcript: Stateful<Div>) -> Stateful<Div> {
		transcript = transcript.child(
			workspace_size::conversation_column(gpui::div().h_full().child(
				ui_loading::conversation(
					if matches!(self.state, LoadState::Unavailable | LoadState::Stale) {
						"Connecting to workspace"
					} else {
						"Loading workspace"
					},
				),
			))
			.h_full(),
		);

		transcript
	}

	fn conversation_start_visible(&self, work: &AgentWorkItemDto, cx: &mut Context<Self>) -> bool {
		work.codex_thread_id.is_none()
			&& !self.selected_is_archived()
			&& !self.response_in_progress(work)
			&& !self.sending
			&& !self.uncertain
			&& matches!(
				self.history.as_ref(),
				Some((id, AgentHistoryResult::Available {
					entries, live, questions, misalignment, has_more: false, next_before: None, ..
				})) if id == &work.id && entries.is_empty() && live.is_empty()
					&& questions.is_empty() && misalignment.is_none()
			)
			&& self.send_previews(&work.id).is_empty()
			&& self.local_message_cards(cx).is_empty()
	}

	fn conversation_start_prompt(
		&self,
		choose_workspace: bool,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let personal =
			self.selected.as_deref().is_some_and(|id| self.is_assistant_conversation(id));
		let heading = if personal { "What’s next?" } else { "What would you like to do?" };

		gpui::div()
			.debug_selector(|| "conversation-start".into())
			.h_full()
			.flex()
			.flex_col()
			.items_center()
			.justify_center()
			.pb(gpui::px(self.workspace_composer_clearance()))
			.gap_2()
			.child(
				gpui::div()
					.id("conversation-start-heading")
					.debug_selector(|| "conversation-start-heading".into())
					.role(Role::Heading)
					.aria_label(heading)
					.text_size(typography::text_size(20.))
					.child(heading),
			)
			.when(choose_workspace, |prompt| {
				prompt.child(
					gpui::div()
						.debug_selector(|| "conversation-start-project".into())
						.child(self.workspace_choices(true, cx)),
				)
			})
			.map(crate::shell::agent_surface::workspace_size::conversation_column)
			.h_full()
			.flex_1()
			.into_any_element()
	}

	pub(super) fn render_workspace(
		&mut self,
		window: &mut Window,
		cx: &mut Context<Self>,
	) -> AnyElement {
		self.poll_native_agents(cx);

		let connecting = self.workspace_connecting();

		if connecting || self.workspace.browsing {
			self.hide_latest_button(window, cx);
		}

		self.workspace.arrival.observe(!connecting);

		if !connecting && self.snapshot.is_some() {
			static FIRST_READY: std::sync::Once = std::sync::Once::new();

			FIRST_READY.call_once(|| frame_trace::startup_milestone("workspace-ready"));
		}
		if self.workspace.arrival.progress(0.04) < 1. && !connecting {
			ui_motion::request_frame(window, cx);
		}
		if connecting {
			let recovery = match self.displayed_load_state() {
				LoadState::Unavailable | LoadState::Stale =>
					Some(("Could not connect to Codex.", crate::shell::Destination::Health)),
				LoadState::AccountQuotaRecovery(recovery) =>
					Some((quota_recovery_message(*recovery), crate::shell::Destination::Accounts)),
				_ => None,
			};

			return gpui::div()
				.debug_selector(|| "workspace-connecting".into())
				.size_full()
				.py(gpui::px(WINDOW_CONTROLS_CLEARANCE))
				.bg(crate::ui_theme::rgba(AGENT_SIDEBAR_MATERIAL))
				.flex()
				.items_center()
				.justify_center()
				.child(if let Some((message, destination)) = recovery {
					gpui::div()
						.w_full()
						.min_w_0()
						.max_w(gpui::px(440.))
						.px(gpui::px(CONVERSATION_INSET))
						.child(connection_recovery_notice(message, destination))
						.into_any_element()
				} else {
					ui_loading::workspace().into_any_element()
				})
				.into_any_element();
		}

		self.begin_panel_frame(window, cx);

		let wide = f32::from(window.viewport_size().width) > 1_000.0;

		if self.automations_visible() {
			let sidebar = self.workspace_sidebar_width(window);
			let width = (f32::from(window.viewport_size().width)
				- sidebar
				- sidebar.min(WORKSPACE_GUTTER)
				- 2. * WORKSPACE_GUTTER)
				.max(0.);
			let automations = gpui::div()
				.relative()
				.size_full()
				.min_h_0()
				.child(self.workspace_focus_region(None, cx))
				.child(self.render_automations(gpui::px(width), cx));

			return self.workspace_frame(automations.into_any_element(), wide, window, cx);
		}

		self.observe_visible_output(cx);
		self.prepare_workspace_history(window, cx);
		self.sync_side_chat_family(cx);

		let is_agent = self.native_agents.selected.is_some()
			|| self.selected_has_conversation_composer()
			|| self.selected_is_archived();
		let selected = self.conversation_work();

		if self.workspace.browsing {
			let browser = self.render_work_browser(cx);

			return self.workspace_frame(browser, wide, window, cx);
		}

		let floating_composer = (is_agent || self.selected_is_archived())
			&& (selected.is_some() || self.is_new_conversation());
		let mut chat = self.conversation_panel(window, cx);

		if !floating_composer {
			self.workspace.composer_overlay_height = 0.;
		}

		chat = chat.child(
			gpui::div()
				.flex_1()
				.min_h_0()
				.flex()
				.relative()
				// Keep current transcript pixels during scroll and native-panel changes.
				// Markdown shaping and history preparation retain their own caches.
				.child(self.presentations.transcript.clone())
				.when(!self.is_new_conversation(), |row| {
					row.child(self.history_rail_slot(window, cx))
				})
				.child(self.latest_button(window, cx)),
		);

		if !is_agent && let Some(work) = selected.as_ref() {
			chat =
				chat.child(self.conversation_activity(cx)).child(self.workspace_followup(work, cx));
		}

		let chat = self.workspace_details_overlay(chat, selected.as_ref(), window, cx);

		self.workspace_frame(chat.into_any_element(), wide, window, cx)
	}

	fn conversation_panel(&self, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
		gpui::div()
			.id("conversation-panel-focus")
			.relative()
			.child(self.workspace_focus_region(None, cx))
			.flex_1()
			.min_w_0()
			.min_h_0()
			.overflow_hidden()
			.flex()
			.flex_col()
			.child(
				gpui::div()
					.debug_selector(|| "conversation-header".into())
					.opacity(self.workspace.arrival.progress(0.04))
					.border_b_1()
					.border_color(ui_theme::rgba(PANEL_DIVIDER))
					.gap_2()
					.h(typography::control_height(CONVERSATION_HEADER_HEIGHT))
					.flex_none()
					.px(gpui::px(CONVERSATION_INSET))
					.flex()
					.items_center()
					.justify_between()
					.text_size(typography::text_size(CAPTION_SIZE))
					.text_color(crate::ui_theme::rgb(TEXT_MUTED))
					.child(
						gpui::div()
							.flex_1()
							.min_w_0()
							.flex()
							.items_center()
							.gap_2()
							.child(self.conversation_tab_bar(window, cx))
							.children(self.navigation_work_context()),
					)
					.child(
						gpui::div()
							.flex()
							.items_center()
							.gap_2()
							.children(
								self.selected
									.as_deref()
									.filter(|_| self.native_agents.selected.is_none())
									.and_then(|id| {
										self.adopt_conversation_entry(
											"conversation-thread-relationship".into(),
											id,
											cx,
										)
									}),
							)
							.children(self.conversation_settings_button(cx))
							.child(
								self.panel_controls(super::panel_controls::Panel::Conversation, cx),
							),
					),
			)
			.children(self.side_chat_status(cx))
			.children(self.item_context_navigation(cx))
			.child(self.conversation_find_region(window, cx))
	}

	fn floating_composer(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let owner = cx.entity();

		gpui::div()
			.debug_selector(|| "floating-composer".into())
			.relative()
			.flex()
			.flex_col()
			.children(self.work_progress_bar(window, cx))
			.child(self.composer_footer(window, cx))
			.child(
				gpui::canvas(
					move |bounds, _, cx| {
						let height = f32::from(bounds.size.height);

						if (owner.read(cx).workspace.composer_overlay_height - height).abs() > 0.5 {
							let owner = owner.clone();

							cx.defer(move |cx| {
								owner.update(cx, |s, cx| {
									s.workspace.composer_overlay_height = height;

									cx.notify();
								})
							});
						}
					},
					|_, _, _, _| {},
				)
				.absolute()
				.inset_0(),
			)
			.map(crate::shell::agent_surface::workspace_size::conversation_column)
			.absolute()
			.left_0()
			.bottom_0()
	}

	pub(super) fn workspace_focus_region(
		&self,
		panel: Option<super::workspace_size::Panel>,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let owner = cx.entity().downgrade();

		// Graph controls and selectable history can occlude their parent hitboxes.
		// Track the pane bounds in capture, without intercepting its interactions.
		gpui::canvas(
			|_, _, _| (),
			move |bounds, _, window, _| {
				let visible = bounds.intersect(&window.content_mask().bounds);

				window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
					if phase == DispatchPhase::Capture && visible.contains(&event.position) {
						let _ = owner.update(cx, |s, cx| {
							s.workspace.focused_panel = panel;

							restore_shell_focus(window, cx);
						});
					}
				});
			},
		)
		.absolute()
		.inset_0()
		.into_any_element()
	}

	fn workspace_center(
		&self,
		chat: AnyElement,
		height: f32,
		has_composer: bool,
		window: &mut Window,
		cx: &mut Context<Self>,
	) -> Div {
		let palette = ui_theme::workspace_palette();
		let graph_expanded = self.workspace.graph_expanded && !self.automations_visible();

		if height <= 0.1 {
			self.stop_graph_actors();
		}

		// History and the editor share one reading surface and the same width.
		// The editor floats over history without a second enclosing panel.
		let plane = gpui::div()
			.debug_selector(|| "workspace-content-plane".into())
			.relative()
			.flex_1()
			.min_w_0()
			.min_h_0()
			.w_full()
			.overflow_hidden()
			.flex()
			.flex_col()
			.child(
				gpui::div()
					.flex_none()
					.relative()
					.overflow_hidden()
					.w_full()
					.h(gpui::px(height))
					.bg(palette.graph)
					.rounded_tl(gpui::px(WORKSPACE_RADIUS))
					.rounded_tr(gpui::px(WORKSPACE_RADIUS))
					.opacity(self.workspace.arrival.progress(0.02))
					.when(height > 0.1, |panel| {
						panel
							.child(self.workspace_focus_region(
								Some(super::workspace_size::Panel::Bottom),
								cx,
							))
							.child(ui_layout::pane(self.presentations.graph.clone(), window))
							.child(self.graph_layers())
					}),
			)
			.when(!graph_expanded, |plane| {
				plane.child(
					gpui::div()
						.relative()
						.flex_1()
						.min_h_0()
						.min_w_0()
						.flex()
						.flex_col()
						.child(chat),
				)
			})
			.when(graph_expanded && has_composer, |plane| {
				plane.child(
					gpui::div()
						.debug_selector(|| "workspace-composer-backdrop".into())
						.flex_1()
						.min_h_0()
						.w_full(),
				)
			});
		let content_viewport = Viewport::from_bounds(self.workspace_content_clip(
			gpui::Bounds::new(gpui::point(gpui::px(0.), gpui::px(0.)), window.viewport_size()),
			window,
		));

		ui_theme::workspace_surface()
			.debug_selector(|| "workspace-center-frame".into())
			.flex_1()
			.min_w_0()
			.h_full()
			.bg(palette.conversation)
			.flex()
			.flex_col()
			.child(content_viewport.clip(0., plane))
			.when(has_composer, |center| center.child(self.floating_composer(window, cx)))
	}

	fn workspace_frame(
		&mut self,
		chat: AnyElement,
		wide: bool,
		window: &mut Window,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let (graph_width, graph_height) = self.workspace_graph_size(window, wide);
		let has_composer = self.graph_has_composer() && !self.workspace.browsing;
		let graph_height = if self.workspace.graph_expanded && has_composer {
			(graph_height - self.workspace_composer_clearance()).max(120.)
		} else {
			graph_height
		};
		let automations = self.automations_visible();

		if !automations {
			self.update_graph_inset(graph_width - 24., (graph_height - 54.).max(0.));
		}

		let displayed_height = if automations {
			0.
		} else {
			ui_motion::direct_value(
				"execution-surface-height",
				graph_height,
				self.workspace
					.panel_drag
					.is_some_and(|(panel, _, _)| panel == super::workspace_size::Panel::Bottom),
				window,
				cx,
			)
		};
		let center = self.workspace_center(chat, displayed_height, has_composer, window, cx);
		let center = gpui::div()
			.flex_1()
			.min_w_0()
			.min_h_0()
			.flex()
			.flex_col()
			.children(self.background_voice_toolbar(cx))
			.child(center);
		let navigation_preview = self.navigation_preview_edge(window).map(|edge| {
			let viewport = window.viewport_size();

			Viewport::from_bounds(gpui::Bounds::new(
				gpui::point(edge, gpui::px(0.)),
				gpui::size((viewport.width - edge).max(gpui::px(0.)), viewport.height),
			))
		});
		// A full-height preview exposes the window material at every point under
		// its surface. The reading-plane mask alone leaves the center fill and
		// composer footer behind the sidebar's translucent background.
		let clip_for_navigation = |element: AnyElement| match &navigation_preview {
			Some(viewport) => viewport.clip(0., element),
			None => element,
		};
		let right_width = if automations { 0. } else { self.workspace_right_layout_width(window) };
		let body = gpui::div()
			.flex_1()
			.min_w_0()
			.min_h_0()
			.flex()
			.overflow_hidden()
			.gap(gpui::px(right_width.min(WORKSPACE_GUTTER)))
			.child(clip_for_navigation(center.into_any_element()))
			.child(
				gpui::div()
					.debug_selector(|| "workspace-activity-frame".into())
					.flex_none()
					.w(gpui::px(right_width))
					.h_full(),
			);
		// Navigation, content and activity share one inset row with matching outer frames.
		let main = gpui::div()
			.flex_1()
			.min_w_0()
			.h_full()
			.pt(gpui::px(WINDOW_CONTROLS_CLEARANCE))
			.px(gpui::px(WORKSPACE_GUTTER))
			.pb(gpui::px(WORKSPACE_GUTTER))
			.relative()
			.flex()
			.child(self.sidebar_slot(wide, window, cx))
			.child(body)
			.child(
				gpui::deferred(self.sidebar_pane(super::workspace_size::Panel::Left, window, cx))
					.with_priority(if navigation_preview.is_some() { 5 } else { 2 }),
			)
			.when(!automations, |main| {
				main.child(
					gpui::deferred(clip_for_navigation(self.sidebar_pane(
						super::workspace_size::Panel::Right,
						window,
						cx,
					)))
					.with_priority(1),
				)
			});

		self.workspace_resize_root(cx)
			.size_full()
			.relative()
			.bg(crate::ui_theme::rgba(AGENT_SIDEBAR_MATERIAL))
			.flex()
			.text_size(typography::text_size(BODY_SIZE))
			.font_family(typography::text_family())
			.text_color(crate::ui_theme::rgb(TEXT))
			.on_action(cx.listener(|_, _: &SubmitComposer, _, cx| cx.stop_propagation()))
			.child(main)
			.into_any_element()
	}

	fn workspace_details_overlay(
		&self,
		mut chat: Stateful<Div>,
		selected: Option<&AgentWorkItemDto>,
		window: &mut Window,
		cx: &mut Context<Self>,
	) -> Stateful<Div> {
		let presence = ui_motion::value(
			"work-details-presence",
			if self.workspace.details_visible { 1. } else { 0. },
			window,
			cx,
		);

		if presence > 0.001
			&& let (Some(snapshot), Some(work)) = (&self.snapshot, selected)
		{
			chat = chat.child(
				gpui::deferred(
					gpui::div()
						.absolute()
						.top(gpui::px(8. + (1. - presence) * 5.))
						.left(gpui::px(12.))
						.w(gpui::px(320.))
						.max_w_full()
						.opacity(presence)
						.child(self.inspection_card(snapshot, work, window, cx)),
				)
				.with_priority(2),
			);
		}

		chat
	}

	fn prepare_workspace_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if let Some(id) = self.workspace.opening_work.clone()
			&& self.snapshot.as_ref().is_some_and(|s| s.work_items.iter().any(|w| w.id == id))
		{
			self.workspace.opening_work = None;
			self.workspace.new_conversation = None;
			self.workspace.new_conversation_permissions = None;

			self.open_page(&id, cx);
		}
		if let Some(current) = self.conversation_page()
			&& !self.is_new_conversation()
			&& Some(&current) != self.root_id().as_ref()
			&& !self.workspace.pages.contains(&current)
			&& !self.workspace.closing_pages.contains(&current)
		{
			self.workspace.pages.push(current);
		}

		self.workspace.graph_display_zoom =
			ui_motion::value("agent-graph-zoom", self.workspace.graph_zoom, window, cx);

		if self.is_new_conversation() {
			self.timeline.marks.clear();
		} else {
			self.prepare_history_marks();
		}
	}

	fn prepare_transcript_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.is_new_conversation() {
			return;
		}
		if self.timeline.older_scroll_anchor.is_none() {
			self.prefetch_older_history(cx);
		} else {
			self.timeline.wheel_scroll = None;
		}

		self.prepare_history_layout(window);
		self.animate_history_scroll(window, cx);
		self.follow_voice_scroll(window, cx);

		if self.timeline.latest_follow_work == self.selected
			&& let Some(scroll) =
				self.selected.as_ref().and_then(|work| self.timeline.scroll.get(work))
		{
			// GPUI resolves this against the new content height before painting.
			// Chasing last frame's maximum makes each streamed line fall and rebound.
			// Explicit navigation keeps its own animation in animate_history_scroll.
			scroll.scroll_to_bottom();
		}
	}

	fn workspace_welcome(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
		gpui::div()
			.debug_selector(|| "workspace-welcome".into())
			.size_full()
			.flex()
			.flex_col()
			.justify_center()
			.items_center()
			.pb(gpui::px(90.0))
			.child(Welcome { key: self.conversation_page().unwrap_or_else(|| "new".into()) })
			.child(self.conversation_activity(cx))
			.children(self.local_message_cards(cx))
			.child(gpui::div().w_full().child(self.render_composer(window, cx)))
			.map(crate::shell::agent_surface::workspace_size::conversation_column)
			.h_full()
			.into_any_element()
	}

	fn workspace_followup(&self, work: &AgentWorkItemDto, cx: &mut Context<Self>) -> AnyElement {
		let title = work.title.clone();
		let footer = gpui::div().debug_selector(|| "workspace-followup".into()).p_3().child(
			self.workspace_action(
				"discuss-with-agent".into(),
				"Discuss this work →".into(),
				move |s, cx| {
					if let Some(root) = s.root_id() {
						s.open_page(&root, cx);

						if s.composer.read(cx).content().trim().is_empty() {
							s.composer.update(cx, |input, cx| {
								input.set_content(&format!("About {title}: "), cx)
							});
						}
					}
				},
				cx,
			),
		);

		footer
			.when(
				self.command_connection_ready()
					&& self.running_turn().is_some_and(|(id, _)| id.as_str() == work.id),
				|footer| {
					footer.child(
						self.workspace_action(
							"worker-stop".into(),
							if self.interrupting.is_some() {
								"Stopping response…"
							} else {
								"Stop response"
							}
							.into(),
							|s, cx| s.interrupt_current(cx),
							cx,
						),
					)
				},
			)
			.into_any_element()
	}

	pub(super) fn agent_conversation_label(&self, agent: &Agent) -> String {
		self.conversation_record(&agent.id)
			.map(|work| self.conversation_label(work))
			.unwrap_or_else(|| agent.name.clone())
	}

	pub(super) fn conversation_label(&self, work: &AgentWorkItemDto) -> String {
		let snapshot = self.workspace.archives.snapshot_for(&work.id).or(self.snapshot.as_ref());

		Self::conversation_label_in(snapshot, work)
	}

	pub(super) fn conversation_label_in(
		snapshot: Option<&AgentSnapshotDto>,
		work: &AgentWorkItemDto,
	) -> String {
		work.codex_thread_id
			.as_ref()
			.and_then(|thread| snapshot?.conversation_titles.get(thread).cloned())
			.unwrap_or_else(|| Self::work_label_in(snapshot, work))
	}

	pub(super) fn work_label(&self, work: &AgentWorkItemDto) -> String {
		Self::work_label_in(self.snapshot.as_ref(), work)
	}

	fn work_label_in(snapshot: Option<&AgentSnapshotDto>, work: &AgentWorkItemDto) -> String {
		if ["Agent", "Main"].contains(&work.title.as_str())
			&& snapshot.and_then(Self::snapshot_root) == Some(work.id.as_str())
		{
			return "Assistant".into();
		}
		if work.title == work.id && work.kind == AgentWorkKindDto::Task {
			// Older records used readable work slugs as titles. Preserve their meaning
			// instead of replacing it with a position-dependent Agent 1/2 label.
			let title = work
				.parent_goal_id
				.as_ref()
				.and_then(|parent| work.title.strip_prefix(&format!("{parent}-")))
				.unwrap_or(&work.title);

			return title
				.split(['-', '_'])
				.filter(|word| !word.is_empty())
				.enumerate()
				.map(|(index, word)| match word {
					"gpui" => "GPUI".into(),
					"ui" => "UI".into(),
					"chief" => "Agent".into(),
					_ if index == 0 => {
						let mut chars = word.chars();

						chars
							.next()
							.map(|c| c.to_uppercase().collect::<String>() + chars.as_str())
							.unwrap_or_default()
					},
					_ => word.to_owned(),
				})
				.collect::<Vec<_>>()
				.join(" ");
		}

		work.title.clone()
	}

	pub(super) fn workspace_dependency_graph(&self, cx: &mut Context<Self>) -> AnyElement {
		let mut panel = gpui::div().w_full().h_full().min_h_0().flex().flex_col();
		let Some(snapshot) = &self.snapshot else {
			return panel.into_any_element();
		};
		let layout = self.workspace_graph_layout();
		let mut area = self.graph_canvas(&layout, cx);

		if layout.nodes.is_empty() {
			area = area.child(
				gpui::div()
					.p_3()
					.text_size(typography::text_size(12.))
					.text_color(crate::ui_theme::rgb(TEXT_MUTED))
					.child("No recorded dependencies."),
			);
		}

		for node in &layout.nodes {
			let Some(work) = snapshot.work_items.iter().find(|w| w.id == node.id) else {
				continue;
			};

			area = area.child(self.graph_node(node, work, cx));
		}

		panel = panel.child(area);

		if layout.cyclic {
			panel = panel.child(
				gpui::div()
					.px_2()
					.text_size(typography::text_size(11.0))
					.text_color(crate::ui_theme::rgb(WARNING))
					.child("Review dependency cycle"),
			);
		}

		panel
			.child(
				ui_theme::inline_action_group()
					.p(gpui::px(CONTROL_MARGIN))
					.child(self.workspace_action(
						"zoom-out".into(),
						"−".into(),
						|s, cx| {
							s.workspace.graph_zoom = (s.workspace.graph_zoom / 1.2).max(0.35);

							cx.notify();
						},
						cx,
					))
					.child(self.workspace_action(
						"zoom-reset".into(),
						"Fit".into(),
						|s, cx| {
							s.workspace.graph_zoom = s.workspace.graph_fit_zoom;
							s.workspace.graph_pan = (0.0, 0.0);

							cx.notify();
						},
						cx,
					))
					.child(self.workspace_action(
						"zoom-in".into(),
						"+".into(),
						|s, cx| {
							s.workspace.graph_zoom = (s.workspace.graph_zoom * 1.2).min(1.8);

							cx.notify();
						},
						cx,
					)),
			)
			.into_any_element()
	}

	fn graph_canvas(&self, layout: &Layout, cx: &mut Context<Self>) -> Stateful<Div> {
		let zoom = self.workspace.graph_display_zoom;
		let pan = (
			self.workspace.graph_pan.0 + self.workspace.graph_inset.0,
			self.workspace.graph_pan.1 + self.workspace.graph_inset.1,
		);
		let edges: Vec<_> = layout
			.edges
			.iter()
			.map(|edge| (edge, false))
			.chain(layout.reports.iter().map(|edge| (edge, true)))
			.map(|((a, b), report)| {
				let a = &layout.nodes[*a];
				let b = &layout.nodes[*b];
				let blocked = self.snapshot.as_ref().is_some_and(|snapshot| {
					snapshot.work_items.iter().find(|w| w.id == b.id).is_some_and(|work| {
						graph::blockers(snapshot, work).iter().any(|w| w.id == a.id)
					})
				});
				let (width, height) = self.graph_node_size(&a.id);
				let (_, target_height) = self.graph_node_size(&b.id);

				((a.x + width, a.y + height / 2.), (b.x, b.y + target_height / 2.), report, blocked)
			})
			.collect();

		gpui::div()
			.h_0()
			.id("work-graph-canvas")
			.debug_selector(|| "work-graph-canvas".into())
			.tab_index(0)
			.role(Role::Group)
			.aria_label("Work graph. Drag or scroll to pan. Control-scroll to zoom.")
			.on_key_down(
				cx.listener(|s, event: &KeyDownEvent, _, cx| s.handle_graph_key(event, cx)),
			)
			.flex_1()
			.min_h_0()
			.relative()
			.overflow_hidden()
			.on_scroll(cx.listener(|s, event: &ScrollEvent, _, cx| {
				let delta = event.delta.pixel_delta(gpui::px(20.0));

				if event.modifiers.control || event.modifiers.platform {
					s.workspace.graph_zoom =
						(s.workspace.graph_zoom + f32::from(delta.y) * 0.002).clamp(0.35, 1.8);
				} else {
					s.workspace.graph_pan.0 += f32::from(delta.x);
					s.workspace.graph_pan.1 += f32::from(delta.y);
				}

				cx.stop_propagation();
				cx.notify();
			}))
			.on_mouse_down(
				MouseButton::Left,
				cx.listener(|s, event: &MouseDownEvent, _, _| {
					s.workspace.graph_drag = Some(event.position);
				}),
			)
			.on_mouse_up(
				MouseButton::Left,
				cx.listener(|s, _, _, _| {
					s.workspace.graph_drag = None;
				}),
			)
			.on_mouse_move(cx.listener(|s, event: &MouseMoveEvent, _, cx| {
				if event.pressed_button == Some(MouseButton::Left)
					&& s.workspace.panel_drag.is_none()
				{
					if let Some(previous) = s.workspace.graph_drag {
						s.workspace.graph_pan.0 += f32::from(event.position.x - previous.x);
						s.workspace.graph_pan.1 += f32::from(event.position.y - previous.y);
						s.workspace.graph_drag = Some(event.position);

						cx.notify();
					}
				} else {
					s.workspace.graph_drag = None;
				}
			}))
			.child(
				gpui::canvas(
					|_, _, _| (),
					move |bounds, _, window, _| {
						for (a, b, report, blocked) in edges {
							let start = bounds.origin
								+ gpui::point(
									gpui::px(a.0 * zoom + pan.0),
									gpui::px(a.1 * zoom + pan.1),
								);
							let end = bounds.origin
								+ gpui::point(
									gpui::px(b.0 * zoom + pan.0),
									gpui::px(b.1 * zoom + pan.1),
								);
							let path = graph_edge_path(start, end, report, blocked);

							if let Ok(path) = path.build() {
								window.paint_path(
									path,
									crate::ui_theme::rgb(if blocked {
										WARNING
									} else if report {
										BLUE
									} else {
										TEXT_MUTED
									}),
								);
							}
						}
					},
				)
				.absolute()
				.size_full(),
			)
	}

	fn handle_graph_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
		match event.keystroke.key.as_str() {
			"left" => self.workspace.graph_pan.0 += 32.0,
			"right" => self.workspace.graph_pan.0 -= 32.0,
			"up" => self.workspace.graph_pan.1 += 32.0,
			"down" => self.workspace.graph_pan.1 -= 32.0,
			"+" | "=" => self.workspace.graph_zoom = (self.workspace.graph_zoom * 1.2).min(1.8),
			"-" => self.workspace.graph_zoom = (self.workspace.graph_zoom / 1.2).max(0.35),
			"escape" => self.workspace.graph_expanded = false,
			_ => return,
		};

		cx.stop_propagation();
		cx.notify();
	}

	fn graph_node(
		&self,
		node: &Node,
		work: &AgentWorkItemDto,
		cx: &mut Context<Self>,
	) -> AnyElement {
		if self.handoffs.focus.as_deref() == Some(&node.id) {
			return self.expanded_graph_node(node, work, cx);
		}

		let zoom = self.workspace.graph_display_zoom;
		let pan = (
			self.workspace.graph_pan.0 + self.workspace.graph_inset.0,
			self.workspace.graph_pan.1 + self.workspace.graph_inset.1,
		);
		let id = work.id.clone();
		let key = id.clone();
		let state = dock::progress_state(self.snapshot.as_ref().expect("graph snapshot"), work);
		let status = self.graph_node_caption(work);
		let color = state.color;
		let tip = state.reason.to_owned();
		let element = gpui::div()
			.id(SharedString::from(format!("graph-node-{id}")))
			.role(Role::Button)
			.tab_index(0)
			.aria_label(format!("{}: {status}. Show task details.", self.work_label(work)))
			.debug_selector({
				let key = work.id.clone();

				move || format!("graph-node-{key}")
			})
			.when(tip != status && !tip.is_empty(), |node| node.hover_hint(tip.clone()))
			.absolute()
			.left(gpui::px(node.x * zoom + pan.0))
			.top(gpui::px(node.y * zoom + pan.1))
			.w(gpui::px(190.0 * zoom))
			.h(gpui::px((66.0 * zoom).max(42.)))
			.border_1()
			.border_color(
				crate::ui_theme::rgb(
					if self.handoffs.focus.as_ref().or(self.workspace.dock_record.as_ref())
						== Some(&id)
					{
						TEXT
					} else {
						color
					},
				)
				.opacity(if state.group == 3 { 0.25 } else { 0.7 }),
			)
			.px_2()
			.py(gpui::px(3.))
			.rounded(gpui::px(9.0))
			.bg(
				if self.handoffs.focus.as_ref().or(self.workspace.dock_record.as_ref()) == Some(&id)
				{
					crate::ui_theme::rgba(0x35353ce8)
				} else {
					crate::ui_theme::rgba(0x242427db)
				},
			)
			.hover(|style| style.bg(crate::ui_theme::rgba(0x3a3a40eb)))
			.cursor_pointer()
			.overflow_hidden()
			.text_size(typography::text_size((12.0 * zoom).max(10.0)))
			.line_height(typography::text_size(14.))
			.on_click(cx.listener(move |s, _, _, cx| s.activate_graph_node(&id, cx)))
			.on_key_down(cx.listener(move |s, event: &KeyDownEvent, _, cx| {
				if event.keystroke.key == "enter" || event.keystroke.key == "space" {
					s.activate_graph_node(&key, cx);
					cx.stop_propagation();
				}
			}))
			.flex()
			.flex_col()
			.justify_center()
			.gap(gpui::px(2.))
			.child(gpui::div().whitespace_nowrap().text_ellipsis().child(self.work_label(work)))
			.child(
				gpui::div()
					.text_size(typography::text_size((11.0 * zoom).max(10.0)))
					.text_color(crate::ui_theme::rgb(color))
					.whitespace_nowrap()
					.text_ellipsis()
					.child(status),
			);

		element.into_any_element()
	}
}

#[cfg(any(test, feature = "visual-capture"))]
impl AgentSurface {
	pub(crate) fn visual_workspace_page(&mut self, page: &str, cx: &mut Context<Self>) {
		match page {
			"process" => self.visual_process_page(cx),
			"cost" | "cost-estimated" | "cost-unknown" => {
				self.visual_workspace_page("markdown", cx);
				self.visual_conversation_cost(page);
			},
			"deliveries" => self.visual_delivery_fixture(cx),
			"attachments" => {
				self.visual_workspace_page("markdown", cx);

				self.composer_menu = Some("attachments");
			},
			"activity" | "activity-collapsed" =>
				self.visual_progress_fixture(page == "activity", cx),
			"composer"
			| "composer-menu"
			| "composer-effort"
			| "speed-fallback"
			| "speed-fallback-menu" => self.visual_composer_page(page, cx),
			"questions" | "approval" | "live" | "hierarchy" =>
				self.visual_functional_page(page, cx),
			"side-chat-error" => {
				let root = std::env::var_os("DECODEX_VISUAL_PROMPT_ROOT")
					.expect("isolated prompt fixture root");
				let profile =
					decodex_protocol::ClientProfile::load(std::path::Path::new(&root), None)
						.expect("fixture profile");

				self.visual_side_chat_failure(profile, cx);
			},
			"side-chat-tabs" => self.visual_side_chat_tabs("agent", cx),
			"side-chat-titles" => self.visual_side_chat_titles(cx),
			"workbench" | "workbench-agent" | "workbench-history" | "workbench-split" =>
				self.visual_workbench_page(page, cx),
			"assistant-workspace" => self.visual_personal_navigation(cx),
			"navigation-hierarchy" | "navigation-hierarchy-compact" =>
				self.visual_navigation_hierarchy(page.ends_with("compact"), cx),
			"navigation-overview" | "navigation-overview-compact" =>
				self.visual_navigation_overview(page.ends_with("compact"), cx),
			"commands" | "commands-search" | "commands-projects" | "commands-empty" =>
				self.visual_command_palette(page, cx),
			"factory" | "relations" | "relations-resource" => {
				self.work_board.graph = false;
				self.workspace.graph_expanded = true;

				if page.starts_with("relations") {
					self.visual_relation_evidence();

					if page == "relations-resource" {
						self.visual_relation_resource_focus();
					}
				}
			},
			#[cfg(feature = "visual-capture")]
			"prompt-editor" | "prompt-remove" => self.visual_prompt_editor(page == "prompt-remove", cx),
			"recap" => self.visual_recap(),
			"worker" => self.open_page("verify", cx),
			"empty" | "empty-draft" => {
				self.workspace.sidebar_visible = false;

				if page == "empty-draft" {
					self.composer.update(cx, |input, cx| {
						input.set_content("Review the release plan with me.", cx)
					});
				}

				self.snapshot = Some(Self::empty_workspace_snapshot());
				self.selected = None;
				self.history = None;

				self.workspace.pages.clear();
				self.native_agents.pages.clear();
				self.workspace.closing_pages.clear();
			},
			"dock-execution" => self.visual_execution_dock(cx),
			"dock-execution-failed" => self.visual_execution_failure(cx),
			"dock-compact" | "dock-running" | "dock-result" | "dock-completed"
			| "dock-dependencies" | "dock-blocked" => self.visual_dock_page(page, cx),
			"expanded" => self.workspace.graph_expanded = true,
			"chat-expanded" => self.workspace.chat_expanded = true,
			"in-use" => {
				self.workspace.graph_visible = false;

				self.snapshot
					.as_mut()
					.expect("fixture")
					.pending_events
					.push(Self::in_use_fixture_event());
			},
			"compact-graph" => {
				self.workspace.graph_scope = Some("agent".into());
				self.workspace.sidebar_width = 280.0;
			},
			"markdown" => self.visual_markdown_page(),
			"mermaid" => self.visual_mermaid_page(cx),
			#[cfg(feature = "visual-capture")]
			"mermaid-scroll" => self.visual_mermaid_scroll_page(cx),
			"task-references" => self.visual_task_references(),
			"conversation" => self.workspace.graph_visible = false,
			"work-progress" => {
				self.workspace.graph_visible = false;
				self.workspace.work_progress_expanded = true;
			},
			_ => {},
		}

		cx.notify();
	}

	fn visual_side_chat_titles(&mut self, cx: &mut Context<Self>) {
		self.visual_side_chat_tabs("agent", cx);

		let titles = &mut self.snapshot.as_mut().expect("fixture snapshot").conversation_titles;

		for (thread, title) in [
			("source-agent", "Improve Sidechat"),
			("native-side-one", "Design automatic conversation titles"),
			("native-side-two", "Keep titles stable across follow-ups"),
		] {
			titles.insert(thread.into(), title.into());
		}
	}

	fn visual_markdown_page(&mut self) {
		self.workspace.graph_visible = false;

		if let Some((_, AgentHistoryResult::Available { entries, usage, .. })) = &mut self.history {
			*usage = Some(decodex_protocol::AgentUsageDto {
				input_tokens: 24_860,
				output_tokens: 1_820,
				context_tokens: 26_700,
				context_window: Some(128_000),
			});

			entries.clear();

			for (i,(kind,text)) in [("user","请整理检查结果，并说明下一步安排。"),("assistant","## 检查完成\n\n两位下属已提交报告，**现有会话保持可用**。\n\n- 登录流程：保留原会话\n- 启动流程：继续验证性能\n\n| 工作 | 结果 | 下一步 |\n|---|---|---|\n| 登录检查 | 已验收 | 合并检查结果 |\n| 启动检查 | 待验证 | 补充冷启动数据 |\n\n### 验证命令\n```rust\nlet status = review.result();\nassert!(status.is_verified());\n```\n\n查看 [源码](/Users/x/code/acg-box/decodex/apps/decodex-gpui/src/agent_surface.rs:1)，再确认 `review` 的结果。")].into_iter().enumerate() {
                        entries.push(decodex_protocol::AgentHistoryEntryDto{native_source:None,receipt: None, turn_id: None, weather:Vec::new(), activity: None,usage: (kind == "assistant").then_some(decodex_protocol::AgentTurnUsageDto {details:None,input_tokens:24_860,output_tokens:1_820}),duration_ms: (kind == "assistant").then_some(18_400),id:i as i64+1,kind:kind.into(),text:text.into(),created_at_micros:1_789_480_440_000_000});
                    }
		}
	}

	fn in_use_fixture_event() -> decodex_protocol::AgentPendingEventDto {
		decodex_protocol::AgentPendingEventDto {
			id: 999,
			source_event_id: "fixture-in-use".into(),
			work_item_id: "agent".into(),
			event_kind: "thread_in_use_needs_attention".into(),
			created_at_micros: 1,
			delivery_claimed: false,
		}
	}

	fn empty_workspace_snapshot() -> AgentSnapshotDto {
		AgentSnapshotDto {
			agents: Default::default(),
			assistant: Default::default(),
			guardian: Default::default(),
			portfolio: Default::default(),
			archived_work_ids: Default::default(),
			side_chat_sources: Default::default(),
			agent_slots: Default::default(),
			conversation_titles: Default::default(),
			assignment_previews: Default::default(),
			context_references: vec![],
			connection_initializing: false,
			runtime_source: None,
			projects: vec![],
			work_items: vec![],
			dependencies: vec![],
			pending_events: vec![],
		}
	}

	fn visual_mermaid_page(&mut self, cx: &mut Context<Self>) {
		self.visual_workspace_page("markdown", cx);

		let source = std::env::var("DECODEX_VISUAL_MERMAID").unwrap_or_else(|_| {
			"flowchart LR\nA([Request]) --> B{Valid?}\nB -->|Yes| C[(Database)]\nB -->|No| D[Retry]\nD --> A".into()
		});

		if let Some((_, AgentHistoryResult::Available { entries, .. })) = &mut self.history {
			for entry in entries.iter_mut().filter(|entry| entry.kind == "assistant") {
				entry.text = format!(
					"## Mermaid preview\n\n```mermaid\n{source}\n```\n\nThe diagram keeps its original source for copying."
				);
			}
		}
	}

	fn visual_composer_page(&mut self, page: &str, cx: &mut Context<Self>) {
		self.visual_workspace_page("markdown", cx);
		self.composer.update(cx, |input,cx|input.set_content("Review the interface and simplify the controls.\nKeep the glass material and check keyboard navigation.",cx));

		self.capabilities.value = Some(decodex_protocol::AgentCapabilitiesResult::Available {
			models: ["gpt-6-astra", "gpt-5.6-sol"]
				.into_iter()
				.map(|name| decodex_protocol::AgentModelDto {
					model: decodex_protocol::ConversationModel::new(name)
						.expect("valid fixture model"),
					name: name.into(),
					efforts: vec![
						ConversationReasoningEffort::Low,
						ConversationReasoningEffort::Medium,
						ConversationReasoningEffort::High,
					],
					default_effort: Some(ConversationReasoningEffort::Medium),
					supports_fast: true,
					service_tiers: vec![],
					default_service_tier: None,
					available_cyber_programs: None,
					specialty: None,
					supports_images: true,
					availability: None,
					upgrade: None,
				})
				.collect(),
			memory_enabled: None,
		});

		if matches!(page, "speed-fallback" | "speed-fallback-menu") {
			if let Some(decodex_protocol::AgentCapabilitiesResult::Available { models, .. }) =
				&mut self.capabilities.value
			{
				for model in models {
					model.service_tiers.push(decodex_protocol::AgentServiceTierDto {
						id: decodex_protocol::ServiceTier::priority(),
						name: "Fast".into(),
						description: String::new(),
					});
				}
			}

			self.model.update(cx, |input, cx| input.set_content("gpt-6-astra", cx));
			self.mark_model_intent(cx);

			self.service_tier = Some(
				decodex_protocol::ServiceTier::new("ultrafast").expect("built-in Ultrafast tier"),
			);

			self.mark_tier_intent();
		}
		if matches!(page, "composer-menu" | "composer-effort" | "speed-fallback-menu") {
			self.composer_menu = Some("model");
			self.composer_menu_content = Some("model");
		}
	}

	/// Explicit capture fixture. Never installed by the normal application path.
	pub(crate) fn visual_workspace_fixture(&mut self, cx: &mut Context<Self>) {
		self.workspace.graph_visible = true;
		self.service_tier = Some(decodex_protocol::ServiceTier::priority());
		self.work_board.graph = true;

		self.handoffs.fixture();

		self.workspace.sidebar_visible = true;

		let make =
			|id: &str, parent: Option<&str>, title: &str, status, dispatch| AgentWorkItemDto {
				id: id.into(),
				parent_goal_id: parent.map(str::to_owned),
				kind: if id == "agent" || id == "release" {
					AgentWorkKindDto::Goal
				} else {
					AgentWorkKindDto::Task
				},
				title: title.into(),
				codex_thread_id: None,
				active_turn_id: None,
				dispatch_state: dispatch,
				status,
				next_check_at_micros: None,
				created_at_micros: 1_789_480_440_000_000,
				updated_at_micros: 1_789_481_040_000_000,
			};

		self.apply_result(Ok(AgentSnapshotResult::Available(AgentSnapshotDto {
			agents: Default::default(),
			assistant: Default::default(),
			guardian: Default::default(),
			portfolio: Default::default(),
			archived_work_ids: Default::default(),
			side_chat_sources: Default::default(),
			agent_slots: Default::default(),
			conversation_titles: Default::default(),
			assignment_previews: Default::default(),
			context_references: vec![],
			connection_initializing: false,
			runtime_source: None,
			projects: vec![],
			work_items: vec![
				make("agent", None, "Agent", Open, Idle),
				make("release", Some("agent"), "September release", UserDecision, Idle),
				make("flow", Some("release"), "Simplify sign-in", Resolved, Idle),
				make("verify", Some("release"), "Verify compatibility", Open, Running),
				make("trace", Some("release"), "Investigate startup", Resolved, Idle),
				make("improve", Some("release"), "Improve launch time", Open, Running),
				make("impact", Some("release"), "Check launch impact", Open, Idle),
				make("ready", Some("release"), "Release recommendation", Open, Idle),
			],
			dependencies: vec![
				("flow", "verify"),
				("trace", "improve"),
				("improve", "impact"),
				("verify", "ready"),
				("impact", "ready"),
			]
			.into_iter()
			.map(|(a, b)| AgentDependencyDto { work_item_id: b.into(), depends_on_id: a.into() })
			.collect(),
			pending_events: vec![],
		})));
		self.populate_visual_conversation();

		// The original workspace scenes use two open, equally sized sidebars.
		self.workspace.agent_tree_visible = true;

		self.workspace.right_slot_motion.replace(None);
		self.workspace.right_content_motion.replace(None);

		self.workspace.pages = vec!["verify".into()];
		self.workspace.graph_scope = Some("release".into());
		self.workspace.graph_selected = Some("verify".into());

		self.timeline.cache.insert("verify".into(),AgentHistoryResult::Available{missing_folder:None,questions:vec![],expired_question_ids:vec![],questions_truncated:false,questions_recovering:false,misalignment:None,usage: None,entries:vec![crate::shell::agent_surface::AgentHistoryEntryDto{native_source:None,receipt: None, turn_id: None, weather:Vec::new(), activity: None,usage: None,duration_ms: None,id:100,kind:"assistant".into(),text:"Checking that existing sessions reopen without another sign-in. Fresh-install verification is still running.".into(),created_at_micros:1_789_481_040_000_000}],has_more:false,next_before:None,live:vec![]});
		cx.notify();
	}

	#[cfg(any(test, feature = "visual-capture"))]
	fn populate_visual_conversation(&mut self) {
		let messages = [
			("user", "Get September ready to ship. Simplify sign-in and improve startup."),
			(
				"assistant",
				"I’ve arranged two workstreams and will review their results before recommending a release.",
			),
			("user", "Keep existing sessions working. No forced sign-in after the update."),
			(
				"assistant",
				"That is a release requirement. The sign-in work includes compatibility verification.",
			),
			(
				"assistant",
				"The sign-in changes are ready. Compatibility verification is still running.\n\nStartup improvements are progressing independently. If they take longer, the sign-in changes could ship separately once verified.\n\nShould sign-in ship first, or should both changes stay in one release?",
			),
		];
		let history = AgentHistoryResult::Available {
			questions: vec![],
			expired_question_ids: Vec::new(),
			missing_folder: None,
			questions_truncated: false,
			questions_recovering: false,
			misalignment: None,
			usage: None,
			entries: messages
				.into_iter()
				.enumerate()
				.map(|(i, (kind, text))| crate::shell::agent_surface::AgentHistoryEntryDto {
					native_source: None,
					turn_id: None,
					weather: Vec::new(),
					receipt: None,
					activity: None,
					usage: None,
					duration_ms: None,
					id: i as i64 + 1,
					kind: kind.into(),
					text: text.into(),
					created_at_micros: 1_789_480_440_000_000 + i as i64 * 120_000_000,
				})
				.collect(),
			has_more: false,
			next_before: None,
			live: vec![],
		};

		self.timeline.cache.insert("agent".into(), history.clone());

		self.history = Some(("agent".into(), history));
		self.selected = Some("agent".into());
	}
}

impl AgentSurface {
	pub(super) fn feedback_scope(&self) -> SharedString {
		format!(
			"{:?}:{:?}:{:?}",
			self.selected, self.native_agents.selected, self.workspace.new_conversation
		)
		.into()
	}

	fn conversation_activity(&self, cx: &mut Context<Self>) -> AnyElement {
		let reason = self.composer_unavailable_reason();
		let waiting = self.waiting_for_reconnect();
		let feedback = if reason.is_some() {
			None
		} else if waiting {
			Some(Feedback::neutral("Waiting for connection. Nothing sent yet"))
		} else {
			self.visible_conversation_feedback()
		};
		let action = if reason.is_some() {
			None
		} else if waiting {
			Some(self.workspace_action(
				"cancel-waiting-send".into(),
				"Cancel send".into(),
				|s, cx| s.cancel_waiting_send(cx),
				cx,
			))
		} else {
			(reason.is_none() && self.can_retry_input_save()).then(|| {
				self.workspace_action(
					"retry-input-save".into(),
					"Retry saving".into(),
					|s, cx| s.retry_input_save(cx),
					cx,
				)
			})
		};

		gpui::div()
			.debug_selector(|| "conversation-status-band".into())
			.w_full()
			.min_w_0()
			.flex_none()
			.occlude()
			.child(
				ui_feedback::notice(
					"conversation-activity",
					format!("{}:{reason:?}", self.feedback_scope()),
					feedback,
				)
				.action(action),
			)
			.into_any_element()
	}

	pub(super) fn visible_conversation_feedback(&self) -> Option<Feedback> {
		if self.native_agents.selected.is_some() {
			let feedback = self.native_feedback();

			return (!feedback.is_empty()
				&& !matches!(feedback.message.as_str(), "Sent" | "Sending…"))
			.then(|| feedback.clone());
		}

		self.conversation_feedback()
	}

	fn conversation_feedback(&self) -> Option<Feedback> {
		if self.selected_is_archived()
			|| self.connection_initializing()
			|| (self.composer_unavailable_reason().is_some()
				&& self.draft_storage_notice().is_none())
		{
			return None;
		}

		let selected = self.snapshot.as_ref().and_then(|snapshot| {
			snapshot.work_items.iter().find(|work| Some(&work.id) == self.selected.as_ref())
		});
		let notice = self.status_notice();
		let pending = self
			.snapshot
			.as_ref()
			.map(|snapshot| {
				snapshot
					.pending_events
					.iter()
					.filter(|event| Some(&event.work_item_id) == self.selected.as_ref())
					.collect::<Vec<_>>()
			})
			.unwrap_or_default();
		let compacting = selected.is_some_and(|work| self.has_active_compaction(work));

		if self.sending && !compacting {
			return None;
		}

		if self.uncertain {
			Some(Feedback::warning(DELIVERY_UNCONFIRMED))
		} else if let Some(notice) = self.draft_storage_notice() {
			Some(Feedback::error(notice))
		} else if self.selected.as_deref().is_some_and(|id| self.thread_in_use(id)) {
			Some(Feedback::warning("In use by another app"))
		} else if pending.iter().any(|event| event.event_kind.ends_with("_failed")) {
			Some(Feedback::error("Operation failed."))
		} else if pending.iter().any(|event| event.event_kind.ends_with("_needs_attention")) {
			Some(Feedback::warning("This conversation needs attention."))
		} else if matches!(self.displayed_load_state(), LoadState::Unavailable | LoadState::Stale) {
			Some(Feedback::warning("Connection unavailable. Reconnecting…"))
		} else if compacting {
			Some(Feedback::loading("Compacting context"))
		} else if !self.feedback.is_empty()
			&& self.feedback.message != "Message saved. Waiting for agent…"
		{
			Some(self.feedback.clone())
		} else {
			selected.and_then(|work| match work.dispatch_state {
				AgentDispatchStateDto::Unknown =>
					Some(Feedback::warning("Connection interrupted. Checking delivery…")),
				_ => None,
			})
		}
		.or_else(|| notice.as_ref().map(|(_, detail, _)| Feedback::error(detail)))
		.or_else(|| {
			(!self.archive.feedback.is_empty()).then(|| Feedback::neutral(&self.archive.feedback))
		})
	}
}

#[cfg(any(test, feature = "visual-capture"))]
impl AgentSurface {
	fn visual_functional_page(&mut self, page: &str, cx: &mut Context<Self>) {
		self.workspace.graph_visible = false;
		self.workspace.sidebar_visible = page == "hierarchy";

		if page == "hierarchy" {
			let snapshot = self.snapshot.as_mut().expect("fixture");
			let project =
				snapshot.work_items.iter_mut().find(|work| work.id == "release").expect("fixture");

			project.kind = AgentWorkKindDto::Manager;

			snapshot.projects.push(decodex_protocol::ProjectDto {
				native_project_id: None,
				lead_agent_id: None,
				id: "release-folder".into(),
				agent_ids: vec!["release".into()],
				name: "September release".into(),
				directory: "/Users/demo/projects/release".into(),
			});
			self.open_page("release", cx);

			return;
		}
		if page == "live" {
			if let Some((_, AgentHistoryResult::Available { live, .. })) = &mut self.history {
				live.push(decodex_protocol::AgentLiveMessageDto { kind: Default::default(),turn_id:"live-turn".into(),item_id:"live-item".into(),text:"The compatibility check is progressing. I’m reviewing the existing session behavior and…".into(),truncated:false});
			}

			return;
		}

		let (method, value) = if page == "questions" {
			(
				"item/tool/requestUserInput",
				serde_json::json!({"questions":[{"id":"release_order","question":"Which release should I prepare first?","options":[{"label":"Sign-in","description":"Ship the compatibility fixes first."},{"label":"Both together","description":"Wait for startup verification."}]},{"id":"notes","question":"Anything else I should account for?","options":null}]}),
			)
		} else {
			(
				"item/commandExecution/requestApproval",
				serde_json::json!({"command":"cargo test -p app --lib","cwd":"/Users/demo/projects/release","reason":"Verify the changed sign-in behavior.","availableDecisions":["accept","decline"]}),
			)
		};

		self.snapshot.as_mut().expect("fixture").pending_events.push(
			decodex_protocol::AgentPendingEventDto {
				id: 987,
				source_event_id: "fixture-request".into(),
				work_item_id: "agent".into(),
				event_kind: "user_input_pending".into(),
				created_at_micros: 1,
				delivery_claimed: false,
			},
		);

		let request = AgentRequestResult::Available {
			work_id: "agent".into(),
			event_id: 987,
			method: method.into(),
			request_json: decodex_protocol::AgentRequestText::new(value.to_string())
				.expect("bounded fixture"),
		};

		self.prepare_question_inputs(&request, cx);

		self.request = Some(request);

		self.timeline.scroll.entry("agent".into()).or_default().scroll_to_bottom();
	}
}

// Pane controls can leave the dispatch tree after a layout change. Keep keyboard
// actions on the persistent shell instead of a detached control focus node.
pub(super) fn restore_shell_focus(window: &mut Window, cx: &mut App) {
	if let Some(shell) = window.root::<Shell>().flatten() {
		let focus = shell.read(cx).root_focus.clone();

		window.focus(&focus, cx);
	}
}

pub(super) fn connection_settings_action(destination: crate::shell::Destination) -> AnyElement {
	let (id, label) = if destination == crate::shell::Destination::Accounts {
		("connection-open-accounts", "Open Accounts")
	} else {
		("connection-open-diagnostics", "Open Diagnostics")
	};

	ui_theme::settings_button(id, label)
		.text_color(crate::ui_theme::rgb(BLUE))
		.on_click(move |_, window, cx| open_connection_settings(destination, window, cx))
		.on_key_down(move |event: &KeyDownEvent, window, cx| {
			if !event.is_held && ["enter", "space"].contains(&event.keystroke.key.as_str()) {
				open_connection_settings(destination, window, cx);

				cx.stop_propagation();
			}
		})
		.into_any_element()
}

pub(super) fn quota_recovery_message(recovery: AgentAccountQuotaRecovery) -> &'static str {
	match recovery {
		AgentAccountQuotaRecovery::Unavailable => "Could not verify the account’s usage limits.",
		AgentAccountQuotaRecovery::Exhausted => "The account has reached its usage limit.",
	}
}

fn action_accessible_label(id: &str, label: &str) -> String {
	if id.starts_with("attention-") {
		format!("{label} pending decisions (open next)")
	} else {
		match id {
			"new-project" => "New project",
			"graph-up" => "Parent work scope",
			"handoff-close" => "Collapse task details",
			"zoom-in" => "Zoom in",
			"zoom-out" => "Zoom out",
			_ => label,
		}
		.to_owned()
	}
}

fn open_connection_settings(
	destination: crate::shell::Destination,
	window: &mut Window,
	cx: &mut App,
) {
	if let Some(shell) = window.root::<Shell>().flatten() {
		shell.update(cx, |shell, cx| shell.open_settings(destination, cx));
	}
	#[cfg(all(target_os = "macos", not(test)))]
	if let Some(parent) = super::native_composer::parent_window(window, cx) {
		cx.defer(move |cx| {
			let _ = parent
				.update(cx, |_, window, cx| open_connection_settings(destination, window, cx));
		});
	}
}

fn connection_recovery_notice(
	message: &'static str,
	destination: crate::shell::Destination,
) -> AnyElement {
	ui_feedback::status_row(
		"conversation-unavailable",
		Tone::Error,
		"",
		message,
		Tone::Error.icon(),
	)
	.debug_selector(|| "conversation-unavailable".into())
	.max_w(gpui::px(CONVERSATION_WIDTH))
	.child(connection_settings_action(destination))
	.into_any_element()
}

fn account_connection_message(detail: &str) -> Option<&'static str> {
	let recovery = detail.strip_prefix("Agent account requires recovery: ");

	Some(match recovery {
		Some("RefreshQuota") => "Account status unknown. Check Accounts.",
		Some("ConfigureFixedAccount") => "Review accounts in Settings.",
		Some("EnableAccount") => "Enable the selected account.",
		Some("EnrollCredentials" | "RestoreProviderAgreement") => "Sign in again in Accounts.",
		Some("ResolveCredentialOperation" | "RepairCredentialStore") =>
			"Check account setup in Accounts.",
		Some("UpgradeCodex") => "Update Codex to use this account.",
		_ if detail.contains("account has reached its usage limit") =>
			"Usage limit reached. Check Accounts for reset time.",
		_ => return None,
	})
}

fn graph_edge_path(
	start: Point<Pixels>,
	end: Point<Pixels>,
	report: bool,
	blocked: bool,
) -> PathBuilder {
	let mut path = PathBuilder::stroke(gpui::px(if blocked { 2. } else { 1. }));

	path.move_to(start);
	path.cubic_bezier_to(
		end,
		gpui::point((start.x + end.x) * 0.5, start.y),
		gpui::point((start.x + end.x) * 0.5, end.y),
	);

	if !report {
		path.move_to(end + gpui::point(gpui::px(-5.), gpui::px(-3.)));
		path.line_to(end);
		path.line_to(end + gpui::point(gpui::px(-5.), gpui::px(3.)));
	}

	path
}

fn action_icon(id: &str) -> Option<AnyElement> {
	let symbol = match id {
		"workspace-sidebar" => crate::shell::workspace_symbols::Symbol::Sidebar,
		"workspace-graph" => crate::shell::workspace_symbols::Symbol::Graph,
		"workspace-agents" => crate::shell::workspace_symbols::Symbol::Agents,
		"tree-close" | "handoff-close" => crate::shell::workspace_symbols::Symbol::Close,
		"graph-up" | "graph-home" => crate::shell::workspace_symbols::Symbol::Back,
		"board-show-graph" => crate::shell::workspace_symbols::Symbol::Graph,
		"board-show-list" => crate::shell::workspace_symbols::Symbol::AllWork,
		"dock-open-source" | "native-open-parent" =>
			crate::shell::workspace_symbols::Symbol::Forward,
		"dock-evidence-toggle" => crate::shell::workspace_symbols::Symbol::Eye,
		"dock-subtasks" => crate::shell::workspace_symbols::Symbol::Agents,
		"zoom-in" => crate::shell::workspace_symbols::Symbol::Plus,
		"zoom-out" => crate::shell::workspace_symbols::Symbol::Minus,
		id if id.starts_with("close-") => crate::shell::workspace_symbols::Symbol::Close,
		_ => return None,
	};

	Some(workspace_symbols::icon(symbol))
}

#[cfg(test)]
mod tests {
	use std::thread;

	use gpui::{AppContext as _, Focusable as _, Render, prelude::InteractiveElement as _};

	use crate::{
		shell,
		shell::agent_surface::{
			PendingCommand,
			drafts::tests,
			workspace::{
				AgentHistoryResult, AgentSurface, Context, ConversationWorkingDirectory,
				IntoElement, LoadState, Window, graph,
			},
		},
		ui_frame,
	};
	use decodex_protocol::{
		AgentActionDto, AgentWorkKindDto, DesktopMessage, DesktopMessageState, EntityId,
		HistoryText, IdempotencyKey,
	};

	struct ActionView(gpui::Entity<AgentSurface>);
	impl Render for ActionView {
		fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
			self.0.update(cx, |s, cx| {
				s.workspace_action(
					"test-action".into(),
					"Action".into(),
					|s, _| s.feedback.message.push('x'),
					cx,
				)
			})
		}
	}

	struct ShortcutChild {
		parent: gpui::AnyWindowHandle,
		focus: gpui::FocusHandle,
	}
	impl Render for ShortcutChild {
		fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
			let parent = self.parent;

			gpui::div().track_focus(&self.focus).on_action(
				move |action: &crate::shell::ToggleContentFullscreen, _, cx| {
					shell::forward_shell_action(parent, action, cx);
				},
			)
		}
	}

	#[gpui::test]
	fn conversation_start_yields_to_messages_and_keeps_project_choice_in_new_agent(
		cx: &mut gpui::TestAppContext,
	) {
		let (_root, profile, _) = tests::profiles();
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		visual.simulate_resize(gpui::size(gpui::px(1_400.), gpui::px(1_000.)));

		let input = surface.update(visual, |s, cx| {
			s.bind_profile(Some(profile), cx);
			s.visual_workspace_fixture(cx);

			let Some((_, AgentHistoryResult::Available { entries, .. })) = &mut s.history else {
				panic!("fixture history");
			};
			let input = entries[0].clone();

			entries.clear();
			cx.notify();

			input
		});

		visual.update(ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("conversation-start-heading").is_some());
		assert!(visual.debug_bounds("conversation-start-project").is_none());

		surface.update(visual, |s, cx| {
			s.capture_send_preview(&PendingCommand {
				key: Some(IdempotencyKey::new("first-input").unwrap()),
				steer: None,
				execution_intent: None,
				speed_fallback: None,
				epoch: 0,
				attachments: None,
				references: None,
				owner: Some("agent".into()),
				draft: Some(input.text.clone()),
			});
			cx.notify();
		});
		visual.update(ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("conversation-start-heading").is_none());
		assert!(visual.debug_bounds("sending-message-preview").is_some());

		surface.update(visual, |s, cx| {
			if let Some((_, AgentHistoryResult::Available { entries, .. })) = &mut s.history {
				entries.push(input.clone());
			}

			cx.notify();
		});

		visual.update(ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("conversation-start-heading").is_none());
		assert!(visual.debug_bounds("sending-message-preview").is_none());

		for state in [DesktopMessageState::Failed, DesktopMessageState::Unconfirmed] {
			surface.update(visual, |s, cx| {
				if let Some((_, AgentHistoryResult::Available { entries, .. })) = &mut s.history {
					entries.clear();
				}

				s.stage_message(
					&IdempotencyKey::new("retained-input").unwrap(),
					DesktopMessage {
						action: AgentActionDto::Send {
							root_id: EntityId::new("agent").unwrap(),
							text: HistoryText::new(&input.text).unwrap(),
						},
						owner: Some(EntityId::new("agent").unwrap()),
						thread_id: None,
						text: input.text.clone(),
						state,
						error: None,
					},
					None,
					cx,
				)
				.unwrap();
				cx.notify();
			});

			visual.update(ui_frame::draw_current_frame);

			assert!(visual.debug_bounds("conversation-start-heading").is_none());
			assert!(visual.debug_bounds("local-message-retained-input-status").is_some());
		}

		surface.update(visual, |s, cx| {
			s.workspace.new_conversation = Some("new-agent".into());
			s.selected = s.workspace.new_conversation.clone();

			cx.notify();
		});

		visual.update(ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("conversation-start-heading").is_some());
		assert!(visual.debug_bounds("conversation-start-project").is_some());
	}

	#[gpui::test]
	fn forwarded_fullscreen_actions_reach_shell_with_detached_parent_focus(
		cx: &mut gpui::TestAppContext,
	) {
		cx.update(crate::shell::bind_keys);

		let (shell, visual) = cx.add_window_view(|window, cx| {
			crate::shell::Shell::new(window, cx, crate::shell::ConnectionView::Stopped)
		});
		let agent = shell.read_with(visual, |s, _| s.agent.clone());

		agent.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);
			s.visual_workspace_page("workbench-split", cx);
			s.composer.update(cx, |input, cx| input.set_content("Preserve this input", cx));
		});
		visual.simulate_resize(gpui::size(gpui::px(1_400.), gpui::px(1_000.)));
		visual.update(crate::ui_frame::draw_frame);

		let parent = visual.update(|window, _| window.window_handle());
		let mut child_context = visual.cx.clone();
		let (_, child) = child_context.add_window_view(move |window, cx| {
			let focus = cx.focus_handle();

			window.focus(&focus, cx);

			ShortcutChild { parent, focus }
		});

		child.update(crate::ui_frame::draw_frame);

		for graph in [false, true] {
			agent.update(visual, |s, _| {
				s.workspace.focused_panel =
					graph.then_some(super::super::workspace_size::Panel::Bottom);
			});
			visual.update(|window, cx| {
				// The native editor renders in a child window. The parent can still
				// hold its focus handle after that node leaves the parent's tree.
				let detached = cx.focus_handle();

				window.focus(&detached, cx);
			});

			child.simulate_keystrokes("shift-escape");
			visual.run_until_parked();
			visual.update(crate::ui_frame::draw_frame);
			agent.read_with(visual, |s, cx| {
				assert_eq!(
					(s.workspace.graph_expanded, s.workspace.chat_expanded),
					(graph, !graph)
				);
				assert_eq!(s.composer.read(cx).content(), "Preserve this input");
			});
			visual.simulate_keystrokes("shift-escape");
			visual.run_until_parked();
			visual.update(crate::ui_frame::draw_frame);
			agent.read_with(visual, |s, _| {
				assert!(!s.workspace.graph_expanded && !s.workspace.chat_expanded);
			});
		}
	}

	#[gpui::test]
	fn fullscreen_shortcut_targets_the_clicked_pane_across_graph_layers(
		cx: &mut gpui::TestAppContext,
	) {
		cx.update(crate::shell::bind_keys);

		let (shell, visual) = cx.add_window_view(|window, cx| {
			crate::shell::Shell::new(window, cx, crate::shell::ConnectionView::Stopped)
		});
		let agent = shell.read_with(visual, |s, _| s.agent.clone());

		agent.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);
			s.visual_workspace_page("workbench-split", cx);
		});
		visual.simulate_resize(gpui::size(gpui::px(1_400.), gpui::px(1_000.)));
		visual.update(crate::ui_frame::draw_frame);

		for (selector, graph) in [
			("relations-fit", true),
			("relations-canvas", true),
			("workspace-transcript", false),
			("workbench-body", false),
		] {
			thread::sleep(std::time::Duration::from_millis(260));

			visual.run_until_parked();
			visual.update(crate::ui_frame::draw_frame);

			let bounds = visual.debug_bounds(selector).expect(selector);
			let point = if selector == "relations-canvas" {
				bounds.origin + gpui::point(gpui::px(3.), gpui::px(60.))
			} else {
				bounds.center()
			};

			visual.update(|window, cx| {
				let detached = cx.focus_handle();

				window.focus(&detached, cx);
			});

			visual.simulate_click(point, Default::default());
			visual.run_until_parked();
			visual.update(crate::ui_frame::draw_frame);
			visual.simulate_keystrokes("shift-escape");
			visual.run_until_parked();
			visual.update(crate::ui_frame::draw_frame);
			agent.read_with(visual, |s, _| {
				assert_eq!(
					(s.workspace.graph_expanded, s.workspace.chat_expanded),
					(graph, !graph),
					"{selector} selects its pane for the shortcut"
				);
			});
			visual.simulate_keystrokes("shift-escape");
			visual.run_until_parked();
			visual.update(crate::ui_frame::draw_frame);
			agent.read_with(visual, |s, _| {
				assert!(!s.workspace.graph_expanded && !s.workspace.chat_expanded);
			});
		}
	}

	#[gpui::test]
	fn fullscreen_controls_keep_shift_escape_working_after_clicks(cx: &mut gpui::TestAppContext) {
		cx.update(crate::shell::bind_keys);

		let (shell, visual) = cx.add_window_view(|window, cx| {
			crate::shell::Shell::new(window, cx, crate::shell::ConnectionView::Stopped)
		});

		shell.update(visual, |s, cx| {
			s.agent.update(cx, |agent, cx| {
				agent.visual_workspace_fixture(cx);
				agent.visual_workspace_page("workbench-split", cx);
			})
		});
		visual.simulate_resize(gpui::size(gpui::px(1_400.), gpui::px(1_000.)));
		visual.update(crate::ui_frame::draw_frame);

		thread::sleep(std::time::Duration::from_millis(260));

		visual.run_until_parked();
		visual.update(crate::ui_frame::draw_frame);

		let dock = visual.debug_bounds("graph-expand").expect("Dock panel control");
		let chat = visual.debug_bounds("chat-expand").expect("conversation panel control");

		assert_eq!(dock.size, chat.size, "pane controls share the same click target");

		let group = visual.debug_bounds("relations-pane-controls").unwrap();
		let close = visual.debug_bounds("graph-close").unwrap();

		assert_eq!(dock.right(), close.left());

		let find = visual.debug_bounds("conversation-find-open").unwrap();

		assert_eq!(chat.left() - find.right(), gpui::px(crate::ui_theme::ACTION_GROUP_GAP));
		assert_eq!(group.right(), close.right(), "no extra outer frame gutter");

		for control in ["graph-expand", "chat-expand"] {
			let button = visual.debug_bounds(control).expect("fullscreen control");
			let agent = shell.read_with(visual, |s, _| s.agent.clone());

			visual.simulate_mouse_move(button.center(), None, Default::default());
			visual.simulate_click(button.center(), Default::default());

			thread::sleep(std::time::Duration::from_millis(260));

			visual.run_until_parked();
			visual.update(crate::ui_frame::draw_frame);

			assert_eq!(
				agent.read_with(visual, |a, _| (
					a.workspace.graph_expanded,
					a.workspace.chat_expanded
				)),
				(control == "graph-expand", control == "chat-expand"),
				"{control} expands the selected pane"
			);

			if control == "graph-expand" {
				for selector in ["relations-usage", "graph-usage-time", "relations-out"] {
					let bounds = visual.debug_bounds(selector).expect(selector);

					visual.simulate_mouse_move(bounds.center(), None, Default::default());
					visual.simulate_click(bounds.center(), Default::default());
					visual.run_until_parked();
					visual.update(crate::ui_frame::draw_frame);
				}

				assert!(visual.debug_bounds("graph-usage-time").is_none(), "menu closed");
				assert!(
					visual.update(|window, cx| shell.read(cx).root_focus.is_focused(window)),
					"canvas controls retain persistent keyboard focus"
				);
			}

			visual.simulate_keystrokes("shift-escape");

			thread::sleep(std::time::Duration::from_millis(260));

			visual.run_until_parked();
			visual.update(crate::ui_frame::draw_frame);

			assert_eq!(
				agent.read_with(visual, |a, _| (
					a.workspace.graph_expanded,
					a.workspace.chat_expanded
				)),
				(false, false),
				"{control} shortcut restores layout"
			);
			assert!(visual.debug_bounds("chat-expand").is_some(), "{control} restores chat");
		}
	}

	#[gpui::test]
	fn workspace_animation_does_not_publish_navigation_or_draft_changes(
		cx: &mut gpui::TestAppContext,
	) {
		let (model, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));
		let notifications = std::rc::Rc::new(std::cell::Cell::new(0));

		visual.update(|window, cx| {
			let notifications = notifications.clone();

			cx.observe(&model, move |_, _| notifications.set(notifications.get() + 1)).detach();
			window.draw(cx).clear(cx);

			assert!(window.simulate_next_frame(cx) > 0);
		});

		cx.run_until_parked();

		assert_eq!(notifications.get(), 0);
	}

	#[test]
	fn account_connection_notice_does_not_confuse_unknown_usage_with_exhaustion() {
		let pending =
			super::account_connection_message("Agent account requires recovery: RefreshQuota")
				.unwrap();

		assert!(pending.contains("unknown"));
		assert!(!pending.contains("limit"));
		assert!(!pending.contains("RefreshQuota"));
		assert!(!pending.contains("retry"));

		let exhausted =
			super::account_connection_message("This Agent's account has reached its usage limit.")
				.unwrap();

		assert!(exhausted.contains("reset time"));
		assert!(
			super::account_connection_message(
				"Agent process requires recovery: ProcessUnavailable"
			)
			.is_none()
		);
	}

	#[gpui::test]
	fn saved_voice_history_starts_collapsed_during_connection_failure(
		cx: &mut gpui::TestAppContext,
	) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);

			for work in &mut s.snapshot.as_mut().unwrap().work_items {
				work.codex_thread_id = None;
			}

			let Some((_, AgentHistoryResult::Available { entries, .. })) = &mut s.history else {
				panic!("fixture")
			};
			let base = entries[0].clone();

			*entries = (1..=4)
				.map(|id| {
					let mut entry = base.clone();

					entry.id = id;
					entry.kind = if id % 2 == 1 { "user" } else { "assistant" }.into();
					entry.text = "Saved speech".into();
					entry.receipt = Some(decodex_protocol::AgentHistoryReceiptDto {
						voice: None,
						unsent_reason: None,
						voice_session_id: Some(if id < 3 { "first" } else { "second" }.into()),
						event_kind: format!("voice_{}", entry.kind),
						delivered_turn_id: None,
						disposed: true,
					});

					entry
				})
				.collect();

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		for (header, body) in [
			("voice-history-block-saved-agent-1", "voice-history-transcript-saved-agent-1"),
			("voice-history-block-saved-agent-3", "voice-history-transcript-saved-agent-3"),
		] {
			assert!(visual.debug_bounds(header).is_some());
			assert!(visual.debug_bounds(body).is_none());
		}
	}

	#[gpui::test]
	fn missing_folder_keeps_its_path_centered_and_its_recovery_action_reachable(
		cx: &mut gpui::TestAppContext,
	) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);

			s.workspace.sidebar_visible = false;
			s.workspace.agent_tree_visible = false;

			let agent = s
				.snapshot
				.as_mut()
				.unwrap()
				.work_items
				.iter_mut()
				.find(|w| w.id == "agent")
				.unwrap();

			agent.codex_thread_id = Some("thread".into());

			let Some((_, AgentHistoryResult::Available { missing_folder, .. })) = &mut s.history
			else {
				panic!("fixture history");
			};

			*missing_folder = Some(Box::new(decodex_protocol::MissingChatFolder {
				thread_id: decodex_protocol::EntityId::new("thread").unwrap(),
				cwd: ConversationWorkingDirectory::new(format!(
					"/{}checkout",
					"deep-directory/".repeat(24)
				))
				.unwrap(),
			}));

			cx.notify();
		});

		for width in [1_180., 440.] {
			visual.simulate_resize(gpui::size(gpui::px(width), gpui::px(850.)));
			visual.update(ui_frame::draw_frame);

			let bar = visual.debug_bounds("agent-composer").unwrap();
			let path = visual.debug_bounds("composer-folder-path").unwrap();
			let lock = visual.debug_bounds("composer-input-lock").unwrap();
			let choose = visual.debug_bounds("restore-chat-folder").unwrap();

			assert!((path.center().x - bar.center().x).abs() <= gpui::px(1.));
			assert_eq!(lock.size, choose.size);
			assert!((choose.center().y - bar.center().y).abs() <= gpui::px(1.));
			assert!(lock.right() < path.left() && path.right() < choose.left());
			assert_eq!(path.size.height, gpui::px(crate::ui_theme::CAPTION_LINE_HEIGHT));
		}
	}

	#[gpui::test]
	fn connection_details_match_the_current_failure_not_an_old_log(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);

			s.snapshot.as_mut().unwrap().pending_events =
				vec![decodex_protocol::AgentPendingEventDto {
					id: 99,
					source_event_id: "failure".into(),
					work_item_id: "agent".into(),
					event_kind: "reconnection_needs_attention".into(),
					created_at_micros: 1,
					delivery_claimed: false,
				}];

			let Some((_, AgentHistoryResult::Available { entries, .. })) = &mut s.history else {
				panic!("fixture");
			};
			let mut entry = entries[0].clone();

			entry.id = 99;
			entry.kind = "system".into();
			entry.text = "Agent process requires recovery: ProcessUnavailable".into();

			entries.push(entry);

			assert!(s.connection_failure_detail().unwrap().contains("ProcessUnavailable"));
			assert_eq!(s.composer_unavailable_reason(), Some("Reconnecting to Codex…"));

			s.snapshot.as_mut().unwrap().pending_events[0].id = 100;

			assert!(s.connection_failure_detail().is_none(), "never reuse an obsolete error");

			s.snapshot.as_mut().unwrap().pending_events[0].id = 99;

			let Some((_, AgentHistoryResult::Available { entries, .. })) = &mut s.history else {
				unreachable!()
			};

			entries.last_mut().unwrap().text =
				"Agent process requires recovery: SelectWorkingDirectory".into();

			assert_eq!(
				s.composer_unavailable_reason(),
				Some("Working folder is unavailable. Restore it to continue.")
			);

			let Some((_, AgentHistoryResult::Available { entries, .. })) = &mut s.history else {
				unreachable!()
			};

			entries.last_mut().unwrap().text =
				"Agent account requires recovery: RefreshQuota".into();
			s.workspace.connection_details_expanded = true;

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("connection-open-accounts").is_some());
	}

	#[gpui::test]
	fn startup_rechecks_saved_failures_before_showing_one_blocker(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);

			s.snapshot.as_mut().unwrap().connection_initializing = true;
			s.snapshot.as_mut().unwrap().pending_events =
				vec![decodex_protocol::AgentPendingEventDto {
					id: 99,
					source_event_id: "old-failure".into(),
					work_item_id: "agent".into(),
					event_kind: "reconnection_needs_attention".into(),
					created_at_micros: 1,
					delivery_claimed: false,
				}];

			s.composer.update(cx, |input, cx| input.set_content("Keep my draft", cx));
			s.submit(cx);

			assert!(!s.sending);
			assert!(s.submission.command.is_none());
			assert!(s.status_notice().is_none());

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		let workspace = visual.debug_bounds("workspace-connecting").unwrap();
		let loading = visual.debug_bounds("loading-feedback-Opening workspace").unwrap();

		assert!((workspace.center().x - loading.center().x).abs() < gpui::px(1.));
		assert!((workspace.center().y - loading.center().y).abs() < gpui::px(1.));

		visual.update(|window, cx| {
			surface.update(cx, |s, cx| {
				assert_eq!(s.workspace_panels(window), [(false, false); 3]);

				let panels = (
					s.workspace.sidebar_visible,
					s.workspace.graph_visible,
					s.workspace.agent_tree_visible,
				);

				s.toggle_workspace_sidebar(window, cx);
				s.toggle_workspace_graph(cx);
				s.toggle_agent_tree(window, cx);

				assert_eq!(
					panels,
					(
						s.workspace.sidebar_visible,
						s.workspace.graph_visible,
						s.workspace.agent_tree_visible
					)
				);
			})
		});

		assert!(visual.debug_bounds("composer-send").is_none());
		assert!(visual.debug_bounds("composer-editor-area").is_none());
		assert!(visual.debug_bounds("agent-composer").is_none());
		assert!(visual.debug_bounds("conversation-unavailable").is_none());
		assert!(visual.debug_bounds("conversation-activity-status").is_none());

		surface.update(visual, |s, cx| {
			s.snapshot.as_mut().unwrap().connection_initializing = false;

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("conversation-unavailable").is_some());
		assert!(visual.debug_bounds("conversation-activity-status").is_none());

		surface.update(visual, |s, cx| {
			s.snapshot.as_mut().unwrap().pending_events.clear();

			assert_eq!(s.composer.read(cx).content(), "Keep my draft");

			cx.notify();
		});
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("agent-composer").is_some());
		assert!(visual.debug_bounds("workspace-connecting").is_none());

		thread::sleep(std::time::Duration::from_millis(220));

		visual.update(crate::ui_frame::draw_frame);

		assert!(visual.debug_bounds("conversation-unavailable").is_none());
	}

	#[gpui::test]
	fn failed_startup_keeps_unconfirmed_history_hidden_and_preserves_the_draft(
		cx: &mut gpui::TestAppContext,
	) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);

			s.snapshot.as_mut().unwrap().connection_initializing = true;

			s.composer.update(cx, |input, cx| input.set_content("Keep my draft", cx));
			s.apply_result(Ok(decodex_protocol::AgentSnapshotResult::Unavailable));
			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("connection-open-diagnostics").is_some());
		assert!(visual.debug_bounds("loading-feedback-Opening workspace").is_none());
		assert!(visual.debug_bounds("work-dock").is_none());
		assert!(visual.debug_bounds("workspace-transcript").is_none());
		assert!(visual.debug_bounds("agent-composer").is_none());

		surface.update(visual, |s, cx| {
			// A background retry must retain actionable feedback until a new result arrives.
			s.status_before_refresh = Some(s.state.clone());
			s.state = LoadState::Loading;

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("connection-open-diagnostics").is_some());

		surface.update(visual, |s, cx| {
			let mut ready = s.snapshot.clone().unwrap();

			ready.connection_initializing = false;

			ready.pending_events.clear();
			s.apply_result(Ok(decodex_protocol::AgentSnapshotResult::Available(ready)));

			assert_eq!(s.composer.read(cx).content(), "Keep my draft");

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("workspace-connecting").is_none());
		assert!(visual.debug_bounds("connection-open-diagnostics").is_none());
		assert!(visual.debug_bounds("agent-composer").is_some());
	}

	#[gpui::test]
	fn a_main_writer_lock_does_not_disable_another_conversation(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);

			s.snapshot.as_mut().unwrap().pending_events =
				vec![decodex_protocol::AgentPendingEventDto {
					id: 99,
					source_event_id: "external-main-writer".into(),
					work_item_id: "agent".into(),
					event_kind: "thread_in_use_needs_attention".into(),
					created_at_micros: 1,
					delivery_claimed: false,
				}];

			assert_eq!(s.composer_unavailable_reason(), Some(super::THREAD_LOCKED_MESSAGE));

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("composer-blocked").is_some());
		assert!(visual.debug_bounds("composer-editor-area").is_none());

		surface.update(visual, |s, cx| {
			s.snapshot
				.as_mut()
				.unwrap()
				.work_items
				.iter_mut()
				.find(|w| w.id == "release")
				.unwrap()
				.kind = decodex_protocol::AgentWorkKindDto::Manager;

			s.open_page("release", cx);

			assert!(s.composer_unavailable_reason().is_none());
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("composer-blocked").is_none());
		assert!(visual.debug_bounds("composer-editor-area").is_some());

		surface.update(visual, |s, cx| {
			s.snapshot.as_mut().unwrap().pending_events[0].work_item_id = "release".into();

			assert_eq!(s.composer_unavailable_reason(), Some(super::THREAD_LOCKED_MESSAGE));

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("composer-blocked").is_some());
		assert!(visual.debug_bounds("composer-editor-area").is_none());
	}

	#[gpui::test]
	fn unavailable_thread_blocks_submission_without_losing_draft(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);
			s.snapshot.as_mut().unwrap().pending_events.clear();

			assert!(s.composer_unavailable_reason().is_none());

			s.composer.update(cx, |input, cx| input.set_content("Keep this draft", cx));
			s.snapshot.as_mut().unwrap().pending_events.push(
				decodex_protocol::AgentPendingEventDto {
					id: 99,
					source_event_id: "offline".into(),
					work_item_id: "agent".into(),
					event_kind: "reconnection_needs_attention".into(),
					created_at_micros: 1,
					delivery_claimed: false,
				},
			);

			assert_eq!(s.composer_unavailable_reason(), Some("Reconnecting to Codex…"));

			s.submit(cx);

			assert!(!s.sending);
			assert!(s.submission.command.is_none());
			assert_eq!(s.composer.read(cx).content(), "Keep this draft");

			s.snapshot.as_mut().unwrap().pending_events.clear();

			assert!(s.composer_unavailable_reason().is_none());
			assert_eq!(s.composer.read(cx).content(), "Keep this draft");
		});
	}

	#[gpui::test]
	fn first_snapshot_has_feedback_without_replacing_retained_history(
		cx: &mut gpui::TestAppContext,
	) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |s, cx| {
			s.state = LoadState::Loading;

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		let reserved = visual.update(|window, cx| {
			let s = surface.read(cx);

			(s.agent_tree_width(window), s.workspace_graph_size(window, true))
		});

		assert!(visual.debug_bounds("workspace-connecting").is_some());
		assert!(visual.debug_bounds("loading-feedback-Opening workspace").is_some());
		assert!(visual.debug_bounds("work-dock").is_none());

		surface.update(visual, |s, cx| {
			s.state = LoadState::Unavailable;

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("loading-feedback-Opening workspace").is_none());
		assert!(visual.debug_bounds("connection-open-diagnostics").is_some());
		assert!(visual.debug_bounds("work-dock").is_none());
		assert!(
			visual.debug_bounds("workspace-welcome").is_none(),
			"a cold connection is not an empty conversation"
		);

		surface.update(visual, |s, cx| {
			let reader_was_open = s.workspace.agent_tree_visible;

			s.visual_workspace_fixture(cx);

			s.workspace.agent_tree_visible = reader_was_open;
			s.workspace.graph_visible = false;
			s.state = LoadState::Loading;

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("loading-feedback-Loading workspace").is_none());

		let loaded = visual.update(|window, cx| {
			let s = surface.read(cx);

			(s.agent_tree_width(window), s.workspace_graph_size(window, true))
		});

		assert_eq!(reserved, loaded, "the first snapshot fills existing panel slots");

		let transcript = visual.debug_bounds("workspace-transcript").unwrap();

		surface.update(visual, |s, cx| {
			s.workspace.pages.push("release".into());
			cx.notify();
		});
		visual.update(crate::ui_frame::draw_current_frame);

		assert_eq!(
			transcript,
			visual.debug_bounds("workspace-transcript").unwrap(),
			"opening the first tab must not add another layout row"
		);
	}

	#[gpui::test]
	fn held_keys_do_not_repeat_workspace_actions(cx: &mut gpui::TestAppContext) {
		let (view, visual) = cx.add_window_view(|_, cx| ActionView(cx.new(AgentSurface::new)));
		let surface = view.read_with(visual, |v, _| v.0.clone());

		visual.update(crate::ui_frame::draw_current_frame);

		let bounds = visual.debug_bounds("test-action").expect("workspace action");

		visual.simulate_click(bounds.center(), gpui::Modifiers::default());
		surface.read_with(visual, |s, _| {
			assert_eq!(s.feedback.message, "x", "click activates action")
		});

		for key in ["enter", "space"] {
			visual.simulate_event(gpui::KeyDownEvent {
				keystroke: gpui::Keystroke::parse(key).expect("activation key"),
				is_held: true,
				prefer_character_input: false,
			});
			surface.read_with(visual, |s, _| {
				assert_eq!(s.feedback.message, "x", "held key repeats action")
			});
		}

		visual.simulate_keystrokes("enter space");
		surface.read_with(visual, |s, _| {
			assert_eq!(s.feedback.message, "xxx", "fresh keys activate action")
		});
	}

	#[gpui::test]
	fn running_worker_keeps_an_explicit_stop_control(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);
			s.open_page("verify", cx);

			s.snapshot
				.as_mut()
				.expect("snapshot")
				.work_items
				.iter_mut()
				.find(|work| work.id == "verify")
				.expect("worker")
				.active_turn_id = Some("worker-turn".into());

			s.composer.update(cx, |input, cx| input.set_content("Retained manager draft", cx));
		});

		visual.update(|window, cx| {
			window.resize(gpui::size(gpui::px(1_180.), gpui::px(1_200.)));
			window.draw(cx).clear(cx);
		});

		assert!(visual.debug_bounds("worker-stop").is_some(), "running worker has no stop control");

		surface.update(visual, |s, cx| {
			assert_eq!(s.running_turn().expect("running worker").0.as_str(), "verify");

			s.interrupt_current(cx);

			assert_eq!(s.feedback.message, "No service profile is configured.");
			assert_eq!(s.composer.read(cx).content(), "Retained manager draft");

			s.state = LoadState::Unavailable;

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("worker-stop").is_none(), "disconnected worker cannot stop");
	}

	#[gpui::test]
	fn unavailable_composer_keeps_its_draft_saved_and_resumes_after_recovery(
		cx: &mut gpui::TestAppContext,
	) {
		cx.update(crate::composer_input::bind_keys);

		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));
		let input = surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);
			s.snapshot.as_mut().unwrap().pending_events.clear();
			s.composer.update(cx, |input, cx| input.set_content("Saved", cx));

			s.attachments = vec![decodex_protocol::AgentAttachmentDto {
				path: ConversationWorkingDirectory::new("/tmp/retained.txt").unwrap(),
				image: false,
				skill_name: None,
			}];

			s.composer.clone()
		});

		visual.update(|window, cx| {
			window.resize(gpui::size(gpui::px(1_180.), gpui::px(1_200.)));
			window.focus(&input.focus_handle(cx), cx);
			window.draw(cx).clear(cx);
		});

		surface.update(visual, |s, cx| {
			s.state = LoadState::Stale;
			s.composer_menu = Some("attachments");

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);
		visual.run_until_parked();

		assert!(visual.debug_bounds("agent-composer").is_some());

		let composer = visual.debug_bounds("agent-composer").unwrap();
		let notice = visual.debug_bounds("conversation-unavailable").unwrap();

		assert!(notice.top() >= composer.top(), "status belongs to the disabled composer");
		assert!(notice.bottom() <= composer.bottom());
		assert!(
			(notice.center().y - composer.center().y).abs() < gpui::px(1.),
			"the shared status stays centered in the locked input bar"
		);
		assert!(visual.debug_bounds("composer-retained-draft").is_none());
		assert!(visual.debug_bounds("composer-editor-area").is_none());
		assert!(visual.debug_bounds("composer-action-row").is_none());
		assert!(visual.debug_bounds("composer-menu-popover").is_none());

		visual.simulate_keystrokes("cmd-end space e d i t e d enter cmd-enter");

		surface.update(visual, |s, cx| {
			assert_eq!(s.composer.read(cx).content(), "Saved");
			assert_eq!(s.attachments.len(), 1);
			assert!(s.composer_menu.is_none());

			s.escape_interrupt(cx);
			s.escape_interrupt(cx);
			s.interrupt_current(cx);

			assert!(!s.sending);
			assert!(s.submission.command.is_none());
			assert!(s.interrupt_task.is_none());
			assert!(s.escape_stop.is_none());

			s.state = LoadState::Ready;

			assert_eq!(s.composer.read(cx).content(), "Saved");
			assert!(s.submission.command.is_none(), "reconnection cannot submit retained edits");

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("composer-blocked").is_some(), "retain the lock during exit");

		thread::sleep(std::time::Duration::from_millis(220));

		visual.update(|window, cx| {
			ui_frame::draw_frame(window, cx);

			window.focus(&input.focus_handle(cx), cx);
		});

		assert!(visual.debug_bounds("composer-blocked").is_none());
		assert!(visual.debug_bounds("composer-editor-area").is_some());

		visual.simulate_keystrokes("cmd-end space e d i t e d");
		surface.update(visual, |s, cx| {
			assert_eq!(s.composer.read(cx).content(), "Saved edited");
			assert_eq!(s.attachments.len(), 1);
			assert!(s.submission.command.is_none());
		});
	}

	#[gpui::test]
	fn disconnected_empty_workspace_and_uncertain_delivery_keep_sending_blocked(
		cx: &mut gpui::TestAppContext,
	) {
		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, cx| {
			s.state = LoadState::Unavailable;

			s.composer.update(cx, |input, cx| input.set_content("Keep before connection", cx));

			assert!(s.composer_unavailable_reason().is_some());

			s.submit(cx);

			assert!(s.submission.command.is_none());

			s.state = LoadState::Ready;
			s.uncertain = true;

			s.composer.update(cx, |input, cx| input.set_content("Edited uncertain draft", cx));
			s.submit(cx);

			assert!(s.submission.command.is_none());
			assert_eq!(s.composer.read(cx).content(), "Edited uncertain draft");
		});
	}

	#[gpui::test]
	fn pages_reuse_identity_preserve_draft_and_return_to_agent(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);
			s.composer.update(cx, |input, cx| input.set_content("Keep my draft", cx));

			s.workspace.graph_pan = (15.0, 25.0);
			s.workspace.graph_zoom = 1.2;

			s.open_page("verify", cx);
			s.open_page("verify", cx);

			assert_eq!(s.workspace.pages, vec!["verify"]);
			assert_eq!(s.selected.as_deref(), Some("verify"));
			assert!(s.history.as_ref().is_some_and(|(id, _)| id == "verify"));

			s.close_page("verify", cx);

			assert_eq!(s.selected.as_deref(), Some("agent"));
			assert!(!s.workspace.closing_pages.contains("verify"));
			assert!(s.workspace.pages.is_empty());
			assert_eq!(s.workspace.graph_pan, (15.0, 25.0));
			assert_eq!(s.workspace.graph_zoom, 1.2);
			assert_eq!(s.workspace.graph_scope.as_deref(), Some("release"));
			assert_eq!(s.composer.read(cx).content(), "Keep my draft");

			s.open_page("missing", cx);

			assert_eq!(s.selected.as_deref(), Some("agent"));
		});

		visual.update(crate::ui_frame::draw_current_frame);
	}

	#[gpui::test]
	fn reopening_a_closing_tab_keeps_it_and_close_returns_to_main(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);
			s.open_page("verify", cx);
		});
		visual.update(crate::ui_frame::draw_frame);
		surface.update(visual, |s, cx| s.close_page("verify", cx));
		visual.update(crate::ui_frame::draw_frame);
		surface.update(visual, |s, cx| s.open_page("verify", cx));
		visual.update(crate::ui_frame::draw_frame);
		surface.update(visual, |s, _| {
			assert_eq!(s.workspace.pages, vec!["verify"]);
			assert_eq!(s.selected.as_deref(), Some("verify"));
			assert!(s.workspace.closing_pages.is_empty());
		});
		surface.update(visual, |s, cx| s.close_page("verify", cx));
		visual.update(crate::ui_frame::draw_frame);

		// Wait only for deferred removal; visual smoothness is not a unit-test claim.
		thread::sleep(std::time::Duration::from_millis(240));

		visual.update(crate::ui_frame::draw_frame);
		visual.run_until_parked();
		surface.update(visual, |s, _| {
			assert!(s.workspace.pages.is_empty());
			assert_eq!(s.selected.as_deref(), Some("agent"));
		});
	}

	#[gpui::test]
	fn manager_switches_keep_drafts_with_their_recipient(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);

			s.snapshot
				.as_mut()
				.unwrap()
				.work_items
				.iter_mut()
				.find(|work| work.id == "release")
				.unwrap()
				.kind = AgentWorkKindDto::Manager;

			s.composer.update(cx, |input, cx| input.set_content("Main Agent draft", cx));
			s.open_page("release", cx);

			assert_eq!(s.composer.read(cx).content(), "");

			s.composer.update(cx, |input, cx| input.set_content("Project Agent draft", cx));
			s.open_page("agent", cx);

			assert_eq!(s.composer.read(cx).content(), "Main Agent draft");

			s.open_page("release", cx);

			assert_eq!(s.composer.read(cx).content(), "Project Agent draft");
		});
	}

	#[gpui::test]
	fn graph_layers_dependencies_and_flags_cycles(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);

			let mut snapshot = s.snapshot.clone().expect("fixture has snapshot");
			let layout = graph::Layout::new(&snapshot, Some("release"));

			assert_eq!(layout.nodes.len(), 7);
			assert_eq!(layout.reports.len(), 6);
			assert_eq!(layout.edges.len(), 5);
			assert!(!layout.cyclic);

			let location =
				|id: &str| layout.nodes.iter().find(|n| n.id == id).expect("fixture node");

			assert_eq!(location("impact").x, location("improve").x);
			assert_ne!(location("impact").x, location("verify").x);

			for (a, b) in &layout.edges {
				assert!(layout.nodes[*a].y < layout.nodes[*b].y);
			}

			snapshot.dependencies.push(decodex_protocol::AgentDependencyDto {
				work_item_id: "flow".into(),
				depends_on_id: "ready".into(),
			});

			let cycle = graph::Layout::new(&snapshot, Some("release"));

			assert!(cycle.cyclic);
			assert_eq!(cycle.nodes.len(), 7);
			assert!(graph::Layout::new(&snapshot, Some("missing")).nodes.is_empty());
		});
	}
}
