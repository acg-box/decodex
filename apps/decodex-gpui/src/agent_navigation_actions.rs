//! Conversation lifecycle actions retain exact native ownership and deletion cleanup.
use crate::{
	shell::{
		agent_surface::{AgentSurface, Context},
		workspace_symbols::{self, Symbol},
	},
	ui_motion::{
		HoverHint as _, {self},
	},
	ui_theme,
	ui_theme::typography,
};
use decodex_protocol::{
	AgentActionDto, AgentClient, AgentCommandResponse, EntityId, IdempotencyKey, WireText,
};
use gpui::{
	AnyElement, Bounds, Pixels, Role, SharedString,
	prelude::{
		FluentBuilder as _, InteractiveElement as _, IntoElement as _, ParentElement as _,
		StatefulInteractiveElement as _, Styled as _,
	},
};
use std::{cell::Cell, rc::Rc};
use tokio::runtime::Builder;

impl AgentSurface {
	pub(super) fn navigation_row_actions(
		&self,
		item: &super::Item,
		key: &str,
		opacity: f32,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let mut row = ui_theme::inline_action_group()
			.debug_selector({
				let key = key.to_owned();
				move || format!("navigation-actions-{key}")
			})
			.absolute()
			.right(gpui::px(1.))
			.top(gpui::px(2.))
			.h(gpui::px(ui_theme::CHROME_CONTROL_SIZE))
			.opacity(opacity)
			.when(opacity == 0., |row| row.invisible());
		let thread = self.item_thread(item);
		let pinned = thread.and_then(|t| self.native_pin_state(t)) == Some(true);
		for (action, label, glyph) in self.visible_navigation_actions(item, pinned) {
			let target = item.clone();
			let keyboard = target.clone();
			let row_key = key.to_owned();
			let key_target = row_key.clone();
			let debug = format!("navigation-{action}-{key}");
			let confirming = action == "delete"
				&& self.workspace.navigation.confirm_delete
				&& self.workspace.navigation.menu.as_deref() == Some(key);
			let idle = self
				.snapshot
				.as_ref()
				.and_then(|s| s.work_items.iter().find(|w| w.id == item.id))
				.is_none_or(|w| {
					w.active_turn_id.is_none()
						&& w.dispatch_state == decodex_protocol::AgentDispatchStateDto::Idle
				});
			let enabled = if action == "pin" {
				self.pins_ready()
			} else {
				self.workspace.navigation.mutation.is_none()
					&& idle
					&& (action != "archive" || !item.draft)
			};
			let tip = if !enabled {
				if action == "pin" {
					self.pin_error().unwrap_or("Waiting for pinned conversations.")
				} else if action == "archive" && item.draft {
					"This conversation has no messages to archive."
				} else if !idle {
					"Wait for the current turn to finish."
				} else {
					"Wait for the current change to finish."
				}
				.to_owned()
			} else if confirming && thread.is_some() {
				crate::shell::agent_surface::catalog_browser::DELETE_CONVERSATION_QUESTION
					.to_owned()
			} else if confirming {
				"Permanently delete this draft?".to_owned()
			} else {
				label.to_owned()
			};
			row = row.child(
				ui_theme::inline_action_slot()
					.id(SharedString::from(debug.clone()))
					.debug_selector(move || debug.clone())
					.role(Role::Button)
					.tab_index(if enabled { 0 } else { -1 })
					.aria_label(if confirming && thread.is_some() {
						format!("Permanently delete {} and any subagents", item.title)
					} else if confirming {
						format!("Permanently delete draft {}", item.title)
					} else {
						format!("{label} {}", item.title)
					})
					.opacity(if enabled { 1. } else { 0.35 })
					.when(enabled, |button| button.cursor_pointer())
					.text_color(if action == "pin" && pinned {
						super::style::section_color(super::Section::Pin)
					} else {
						ui_theme::rgb(ui_theme::TEXT_MUTED)
					})
					.hover(|s| s.bg(ui_theme::rgba(ui_theme::HOVER_FILL)))
					.focus_visible(|s| s.bg(ui_theme::rgba(ui_theme::HOVER_FILL)))
					.hover_hint(tip)
					.child(ui_motion::ConfirmationNudge {
						started: if confirming {
							self.workspace.navigation.confirm_started
						} else {
							None
						},
						child: super::Icon { glyph, size: ui_theme::NAVIGATION_ACTION_SIZE }
							.into_any_element(),
					})
					.on_click(cx.listener(move |s, _, _, cx| {
						cx.stop_propagation();
						if enabled {
							s.navigation_row_command(&target, &row_key, action, cx);
						}
					}))
					.on_key_down(cx.listener(move |s, e: &gpui::KeyDownEvent, _, cx| {
						if enabled
							&& !e.is_held
							&& ["enter", "space"].contains(&e.keystroke.key.as_str())
						{
							s.navigation_row_command(&keyboard, &key_target, action, cx);
							cx.stop_propagation();
						}
					})),
			);
		}
		row.into_any_element()
	}

	pub(super) fn visible_navigation_actions(
		&self,
		item: &super::Item,
		pinned: bool,
	) -> impl Iterator<Item = (&'static str, &'static str, super::Glyph)> {
		let has_thread = self.item_thread(item).is_some();
		let assistant = item.assistant;
		row_commands(pinned).into_iter().filter(move |(action, _, _)| match *action {
			"pin" => has_thread,
			_ => !assistant,
		})
	}

	fn navigation_row_command(
		&mut self,
		item: &super::Item,
		key: &str,
		action: &str,
		cx: &mut Context<Self>,
	) {
		if action == "delete"
			&& !(self.workspace.navigation.confirm_delete
				&& self.workspace.navigation.menu.as_deref() == Some(key))
		{
			self.workspace.navigation.menu = Some(key.into());
			self.workspace.navigation.confirm_delete = true;
			self.workspace.navigation.confirm_started = Some(std::time::Instant::now());
			cx.notify();
			return;
		}
		self.workspace.navigation.confirm_delete = false;
		self.workspace.navigation.confirm_started = None;
		self.workspace.navigation.menu = None;
		match action {
			"pin" => {
				if let Some(thread) = self.item_thread(item).map(str::to_owned)
					&& let Some(pinned) = self.native_pin_state(&thread)
				{
					self.change_native_pin(&thread, !pinned, cx);
				}
			},
			"archive" | "delete" =>
				self.mutate_navigation_conversation(item, key, action == "delete", cx),
			_ => {},
		}
		cx.notify();
	}

	pub(super) fn navigation_options(
		&self,
		section: super::Section,
		opacity: f32,
		_window: &mut gpui::Window,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let open = self.workspace.navigation.options == Some(section);
		let bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
		let measured = bounds.clone();
		let owner = cx.entity().downgrade();
		let dismiss = owner.clone();
		ui_theme::inline_action_slot()
			.relative()
			.child(
				gpui::div()
					.id(SharedString::from(format!("navigation-options-{}", section.key())))
					.debug_selector(move || format!("navigation-options-{}", section.key()))
					.role(Role::Button)
					.tab_index(0)
					.aria_label(format!("{} options", section.label()))
					.aria_expanded(open)
					.size_full()
					.opacity(if open { 1. } else { opacity })
					.focus_visible(|s| s.opacity(1.))
					.flex()
					.items_center()
					.justify_center()
					.rounded(gpui::px(4.))
					.text_color(ui_theme::rgb(ui_theme::TEXT_MUTED))
					.cursor_pointer()
					.hover(|s| s.bg(ui_theme::rgba(ui_theme::HOVER_FILL)))
					.child(
						gpui::canvas(move |b, _, _| measured.set(Some(b)), |_, _, _, _| {})
							.absolute()
							.inset_0(),
					)
					.child(super::Icon {
						glyph: super::Glyph::Sort,
						size: ui_theme::NAVIGATION_ICON_SIZE,
					})
					.on_click(cx.listener(move |s, _, _, cx| {
						cx.stop_propagation();
						s.workspace.navigation.options = if open { None } else { Some(section) };
						cx.notify();
					}))
					.on_key_down(cx.listener(move |s, e: &gpui::KeyDownEvent, _, cx| {
						if !e.is_held && ["enter", "space"].contains(&e.keystroke.key.as_str()) {
							s.workspace.navigation.options = Some(section);
							cx.stop_propagation();
							cx.notify();
						}
					})),
			)
			.child(
				gpui::deferred(
					gpui::div().absolute().top(gpui::px(26.)).right_0().w(gpui::px(176.)).child(
						ui_motion::popover_lazy(
							SharedString::from(format!("navigation-sort-menu-{}", section.key())),
							open,
							move |_, cx| {
								owner
									.update(cx, |s, cx| s.navigation_options_menu(section, cx))
									.unwrap_or_else(|_| gpui::div().into_any_element())
							},
						)
						.trigger(bounds)
						.on_dismiss(move |cx| {
							let _ = dismiss.update(cx, |s, cx| {
								s.workspace.navigation.options = None;
								cx.notify();
							});
						}),
					),
				)
				.priority(3),
			)
			.into_any_element()
	}

	fn navigation_options_menu(
		&self,
		section: super::Section,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let pref = self.workspace.navigation.preferences.section(section);
		let mut menu = ui_theme::menu_outline(gpui::div())
			.p(gpui::px(4.))
			.flex()
			.flex_col()
			.text_size(typography::text_size(ui_theme::NAVIGATION_TITLE_SIZE));
		for (index, label, checked) in [
			(0, "Last updated", pref.sort == super::Sort::Updated),
			(1, "Alphabetical", pref.sort == super::Sort::Alphabetical),
			(2, "Scroll titles when idle", pref.auto_scroll),
		] {
			if index == 2 {
				menu = menu.child(
					gpui::div()
						.my(gpui::px(4.))
						.mx(gpui::px(3.))
						.h(gpui::px(1.))
						.bg(ui_theme::rgba(ui_theme::PANEL_DIVIDER)),
				);
			}
			menu = menu.child(
				gpui::div()
					.id(SharedString::from(format!("navigation-option-{}-{index}", section.key())))
					.debug_selector(move || format!("navigation-option-{}-{index}", section.key()))
					.role(if index == 2 { Role::MenuItemCheckBox } else { Role::MenuItemRadio })
					.aria_label(label)
					.aria_toggled(if checked { gpui::Toggled::True } else { gpui::Toggled::False })
					.tab_index(0)
					.h(gpui::px(26.))
					.px(gpui::px(7.))
					.flex()
					.items_center()
					.rounded(gpui::px(3.))
					.hover(|s| s.bg(ui_theme::rgba(ui_theme::HOVER_FILL)))
					.focus_visible(|s| s.bg(ui_theme::rgba(ui_theme::HOVER_FILL)))
					.child(gpui::div().flex_1().child(label))
					.when(checked, |s| s.child(workspace_symbols::icon_sized(Symbol::Confirm, 12.)))
					.on_click(cx.listener(move |s, _, _, cx| {
						s.select_navigation_preference(section, index, cx);
						cx.stop_propagation();
					}))
					.on_key_down(cx.listener(move |s, e: &gpui::KeyDownEvent, window, cx| {
						match e.keystroke.key.as_str() {
							"enter" | "space" if !e.is_held =>
								s.select_navigation_preference(section, index, cx),
							"down" => window.focus_next(cx),
							"up" => window.focus_prev(cx),
							"escape" => {
								s.workspace.navigation.options = None;
								cx.notify();
							},
							_ => return,
						}
						cx.stop_propagation();
					})),
			);
		}
		menu.into_any_element()
	}

	fn select_navigation_preference(
		&mut self,
		section: super::Section,
		index: i32,
		cx: &mut Context<Self>,
	) {
		let mut pref = self.workspace.navigation.preferences.section(section);
		match index {
			0 => pref.sort = super::Sort::Updated,
			1 => pref.sort = super::Sort::Alphabetical,
			_ => pref.auto_scroll = !pref.auto_scroll,
		}
		self.workspace.navigation.preferences.sections.insert(section, pref);
		self.workspace.navigation.preferences.save();
		if index < 2 {
			self.workspace.navigation.options = None;
		}
		cx.notify();
	}

	fn local_navigation_mutation(
		&mut self,
		id: &str,
		key: &str,
		label: &'static str,
		delete: bool,
		cx: &mut Context<Self>,
	) -> Option<AgentActionDto> {
		if self.assistant_id().as_deref() == Some(id) {
			return None;
		}
		let work = self.snapshot.as_ref()?.work_items.iter().find(|work| work.id == id)?;
		if work.codex_thread_id.is_none()
			&& (work.status != decodex_protocol::AgentWorkStatusDto::Wait
				|| work.dispatch_state != decodex_protocol::AgentDispatchStateDto::Idle
				|| !self.send_previews(id).is_empty())
		{
			self.workspace.navigation.feedback = Some(super::RowFeedback::error(
				key,
				label,
				"Wait for this conversation to finish starting.",
			));
			cx.notify();
			return None;
		}
		let owner = EntityId::new(id).expect("saved conversation identity");
		Some(match &work.codex_thread_id {
			Some(thread) => {
				let thread_id = WireText::new(thread.as_str()).expect("saved native identity");
				if delete {
					AgentActionDto::DeleteConversation { work_id: owner, thread_id }
				} else {
					AgentActionDto::ArchiveConversation { work_id: owner, thread_id }
				}
			},
			None if delete => AgentActionDto::DiscardEmptyWork { work_id: owner },
			None => return None,
		})
	}

	fn mutate_navigation_conversation(
		&mut self,
		item: &super::Item,
		key: &str,
		delete: bool,
		cx: &mut Context<Self>,
	) {
		if self.workspace.navigation.mutation.is_some() || item.assistant {
			return;
		}
		let id = &item.id;
		let label = if delete { "Delete conversation" } else { "Archive conversation" };
		let action = if let Some(candidate) = &item.external {
			let Ok(thread_id) = EntityId::new(candidate.thread_id.clone()) else { return };
			if delete {
				AgentActionDto::DeleteNativeThread { thread_id }
			} else {
				AgentActionDto::ArchiveNativeThread { thread_id }
			}
		} else {
			let Some(action) = self.local_navigation_mutation(id, key, label, delete, cx) else {
				return;
			};
			action
		};
		self.submit_conversation_mutation(id, key, action, cx);
	}

	pub(in crate::shell::agent_surface) fn submit_conversation_mutation(
		&mut self,
		id: &str,
		key: &str,
		action: AgentActionDto,
		cx: &mut Context<Self>,
	) {
		if self.conversation_mutation_pending() {
			return;
		}
		let (label, delete, external) = match &action {
			AgentActionDto::ArchiveConversation { .. } => ("Archive conversation", false, false),
			AgentActionDto::ArchiveNativeThread { .. } => ("Archive conversation", false, true),
			AgentActionDto::DeleteConversation { .. } | AgentActionDto::DiscardEmptyWork { .. } =>
				("Delete conversation", true, false),
			AgentActionDto::DeleteNativeThread { .. } => ("Delete conversation", true, true),
			_ => return,
		};
		let archives_side_chat = !delete
			&& !external
			&& self.snapshot.as_ref().is_some_and(|s| s.side_chat_sources.contains_key(id));
		let Some(profile) = self.profile.clone() else { return };
		let connection = profile.clone();
		let epoch = self.command_epoch;
		let id = id.to_owned();
		let key = key.to_owned();
		self.workspace.navigation.menu = None;
		self.workspace.navigation.feedback = None;
		let request = cx.background_executor().spawn(async move {
			let runtime = Builder::new_current_thread()
				.enable_all()
				.build()
				.map_err(|_| "Could not connect.".to_owned())?;
			runtime
				.block_on(
					AgentClient::new(connection).execute(
						action,
						IdempotencyKey::new(super::super::unique_command())
							.expect("generated command identity"),
					),
				)
				.map_err(|e| e.to_string())
		});
		self.workspace.navigation.mutation = Some(cx.spawn(async move |surface, cx| {
			let result = request.await;
			let _ = surface.update(cx, |s, cx| {
				if s.command_epoch != epoch || s.profile.as_ref() != Some(&profile) {
					return;
				}
				s.workspace.navigation.mutation = None;
				if matches!(result, Ok(AgentCommandResponse::Accepted { .. })) {
					if archives_side_chat {
						s.workspace.navigation.feedback = Some(super::RowFeedback {
							key: key.clone(),
							action: "Side chat archived",
							feedback: crate::ui_feedback::Feedback::success(
								"Restore it from Archived.",
							),
						});
					}
					if external {
						if let Some(rows) = &mut s.workspace.navigation.pins.rows {
							rows.retain(|row| row.thread_id != id);
						}
					} else if archives_side_chat {
						s.close_page(&id, cx);
					} else {
						if delete {
							s.forget_deleted_conversation(&id, cx);
						}
						s.workspace.pages.retain(|page| page != &id);
						if s.selected.as_deref() == Some(&id) {
							s.close_native_agent(cx);
							s.history = None;
							s.selected = None;
							s.composer_manager = None;
							s.composer.update(cx, |input, cx| input.clear(cx));
							if let Some(other) = s
								.snapshot
								.as_ref()
								.and_then(|snapshot| {
									snapshot.work_items.iter().find(|w| {
										w.id != id && !snapshot.archived_work_ids.contains(&w.id)
									})
								})
								.map(|w| w.id.clone())
							{
								s.open_navigation_conversation(&other, cx);
							}
						}
					}
					s.refresh_navigation_pins(cx);
					s.refresh(cx);
				} else if let Ok(AgentCommandResponse::Rejected { error }) = result {
					s.workspace.navigation.feedback = Some(super::RowFeedback::error(
						&key,
						label,
						super::super::command_rejection_message(&error),
					));
				} else {
					s.workspace.navigation.feedback = Some(super::RowFeedback::error(
						&key,
						label,
						"The change was not confirmed. Refresh the conversation before retrying.",
					));
				}
				cx.notify();
			});
		}));
		cx.notify();
	}
}

fn row_commands(pinned: bool) -> [(&'static str, &'static str, super::Glyph); 3] {
	[
		("pin", if pinned { "Unpin" } else { "Pin" }, super::Glyph::Pin),
		("archive", "Archive", super::Glyph::Archive),
		("delete", "Delete", super::Glyph::Trash),
	]
}
