//! Compact Agent composer. Controls apply to the next submitted message.

#[path = "agent_composer_controls.rs"] mod controls;
#[path = "agent_task_references.rs"] mod task_references;
#[path = "agent_composer_toolbar.rs"] mod toolbar;

use std::{
	env,
	f32::consts::{FRAC_PI_2, TAU},
	fs::{DirBuilder, OpenOptions},
	io::{Error, Result, Write},
	os::unix::fs::{DirBuilderExt, OpenOptionsExt},
	time::{Duration, Instant},
};

use gpui::{
	Anchor, AnyElement, ClipboardEntry, Div, ExternalPaths, Focusable as _, FontWeight, Image,
	ImageFormat, KeyDownEvent, MouseButton, MouseDownEvent, PathBuilder, PathPromptOptions, Rgba,
	Stateful,
};
use tokio::{runtime::Builder, time};
use ui_theme::{
	COMPOSER_PRIMARY_INSET, COMPOSER_TEXT_INSET, CONTROL_GAP, CONTROL_INSET, CONTROL_MARGIN,
	CONTROL_RADIUS, CONTROL_SIZE, HOVER_FILL, METADATA_GAP, METRIC_GROUP_GAP, TEXT, TEXT_MUTED,
	material::{Material, Surface},
};

#[cfg(test)] use crate::shell::agent_surface::ConversationModel;
use crate::{
	frame_trace, session_settings,
	shell::{
		AcceptSuggestion, InterruptReply,
		agent_surface::{
			self, AgentActionDto, AgentClient, AgentCommandResponse, AgentDispatchStateDto,
			AgentHistoryResult, AgentSnapshotResult, AgentSurface, CatalogEvent, ClipboardItem,
			ComposerInput, Context, ConversationReasoningEffort, ConversationWorkingDirectory,
			Entity, EntityId, FluentBuilder, HistoryText, IdempotencyKey, InteractiveElement,
			IntoElement, ParentElement, Role, SharedString, SmoothControl,
			StatefulInteractiveElement, Styled, SubmitComposer, Window, model_settings, prompts,
			ui_theme,
			ui_theme::{
				BODY_SIZE, COMPACT_BODY_LINE_HEIGHT, COMPACT_BODY_SIZE, COMPOSER_MATERIAL,
				COMPOSER_MIN_HEIGHT, COMPOSER_RADIUS, CONVERSATION_WIDTH, ERROR, INFO, LINE_STRONG,
				ON_PRIMARY, POPOVER_CONTENT_PADDING, POPOVER_PADDING, PRESSED_FILL, PRIMARY_FILL,
				TREE_ROW_HEIGHT, WARNING,
			},
			workspace::ARCHIVED_MESSAGE,
		},
		shortcuts, workspace_symbols,
		workspace_symbols::Symbol,
	},
	ui_feedback::{self, Feedback, Tone},
	ui_motion::{self, HoverHint as _},
	ui_theme::{ACCENT, COMPOSER_BOTTOM_GAP, COMPOSER_TOP_GAP, CONVERSATION_INSET, typography},
};
use controls::{PrimaryMark, PrimaryMode};
use decodex_protocol::{AgentAttachmentDto, AgentModelDto, NativeAgentsResult};
use toolbar::TextToolbar;

const MODEL_CONTROL_MAX_WIDTH: f32 = 220.0;

impl AgentSurface {
	pub(super) fn conversation_settings_button(
		&self,
		cx: &mut Context<Self>,
	) -> Option<AnyElement> {
		if self.native_agents.selected.is_some()
			|| !self.selected_has_conversation_composer()
			|| self.composer_unavailable_reason().is_some()
		{
			return None;
		}

		let owner = cx.entity().downgrade();
		let open = self.composer_menu == Some("agent-settings");

		Some(
			ui_theme::inline_icon_button("conversation-settings", "Conversation settings")
				.relative()
				.aria_expanded(open)
				.when(open, |button| button.bg(ui_theme::rgba(HOVER_FILL)))
				.hover_hint("Conversation settings")
				.on_click(cx.listener(|s, _, _, cx| s.toggle_composer_menu("agent-settings", cx)))
				.on_key_down(cx.listener(|s, event: &KeyDownEvent, _, cx| {
					if !event.is_held && matches!(event.keystroke.key.as_str(), "enter" | "space") {
						s.toggle_composer_menu("agent-settings", cx);
						cx.stop_propagation();
					}
				}))
				.child(workspace_symbols::icon(Symbol::Settings))
				.child(
					gpui::canvas(
						move |bounds, window, cx| {
							let below = window.viewport_size().height - bounds.bottom();
							let _ = owner.update(cx, |s, _| {
								s.conversation_settings_anchor = Some((bounds, below));
							});
						},
						|_, _, _, _| {},
					)
					.absolute()
					.inset_0(),
				)
				.into_any_element(),
		)
	}

	#[cfg(any(test, target_os = "macos"))]
	pub(super) fn native_composer_requested(&self, allowed: bool, supported: bool) -> bool {
		allowed
			&& supported
			&& !self.workspace_connecting()
			&& !self.workspace.browsing
			&& self.snapshot.is_some()
			&& (self.native_agents.selected.is_some()
				|| self.selected_has_conversation_composer()
				|| self.selected_is_archived())
	}

	/// Move keyboard and accessibility focus into the current message editor.
	pub(crate) fn focus_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.composer_unavailable_reason().is_some() {
			return;
		}

		self.dismiss_sidebar_preview(cx);

		#[cfg(all(target_os = "macos", not(test)))]
		if self.focus_native_message(cx) {
			return;
		}

		window.focus(&self.conversation_composer().focus_handle(cx), cx);
	}

	pub(super) fn running_turn(&self) -> Option<(EntityId, crate::shell::agent_surface::WireText)> {
		if self.native_agents.selected.as_ref().is_some_and(|(owner, thread)| {
			self.snapshot
				.as_ref()
				.and_then(|s| s.work_items.iter().find(|w| &w.id == owner))
				.is_none_or(|w| w.codex_thread_id.as_ref() != Some(thread))
		}) {
			return None;
		}

		let snapshot = self.snapshot.as_ref()?;
		let selected = self.selected.as_ref()?;
		let work = snapshot.work_items.iter().find(|work| &work.id == selected)?;

		if work.dispatch_state != AgentDispatchStateDto::Running
			|| self.current_turn_completed(work)
		{
			return None;
		}

		Some((
			EntityId::new(work.id.clone()).ok()?,
			crate::shell::agent_surface::WireText::new(work.active_turn_id.clone()?).ok()?,
		))
	}

	pub(super) fn configured_send(
		&self,
		root_id: EntityId,
		text: HistoryText,
		attachments: Vec<AgentAttachmentDto>,
	) -> AgentActionDto {
		if let Some((work_id, turn_id)) =
			self.running_turn().filter(|(id, _)| self.steer && id == &root_id)
		{
			AgentActionDto::Steer {
				work_id,
				turn_id,
				text,
				attachments,
				task_references: self.task_references.clone(),
			}
		} else {
			AgentActionDto::SendConfigured {
				execution: self.draft_profiles.execution.choice(root_id.as_str()),
				root_id,
				text,
				attachments,
				task_references: self.task_references.clone(),
			}
		}
	}

	fn awaiting_start(&self, cx: &Context<Self>) -> bool {
		// Steer submits into an existing turn; it must not show new-turn startup UI.
		(self.sending && self.workspace.opening_work.is_none() && self.running_turn().is_none())
			|| (self.running_turn().is_none()
				&& self.composer.read(cx).content().trim().is_empty()
				&& (self.feedback.message == "Message saved. Waiting for agent…"
					|| self.snapshot.as_ref().is_some_and(|snapshot| {
						snapshot.work_items.iter().any(|work| {
							Some(&work.id) == self.selected.as_ref()
								&& work.dispatch_state == AgentDispatchStateDto::Dispatching
						}) || snapshot.pending_events.iter().any(|event| {
							Some(&event.work_item_id) == self.selected.as_ref()
								&& event.event_kind == "user_message"
								&& !event.delivery_claimed
						})
					})))
	}

	fn stop_button(&self, cx: &Context<Self>) -> bool {
		self.awaiting_start(cx)
			|| self.interrupting.as_ref().is_some_and(|(id, _)| self.selected.as_ref() == Some(id))
			|| self.escape_stop_armed()
			|| (self.running_turn().is_some()
				&& self.composer.read(cx).content().trim().is_empty()
				&& self.attachments.is_empty()
				&& self.task_references.is_empty())
	}

	fn escape_stop_armed(&self) -> bool {
		self.escape_stop.as_ref().is_some_and(|(work, turn, at)| {
			at.elapsed() < Duration::from_secs(2)
				&& self
					.running_turn()
					.is_some_and(|(w, t)| w.as_str() == work && t.as_str() == turn)
		})
	}

	pub(crate) fn escape_interrupt(&mut self, cx: &mut Context<Self>) {
		if self.composer.read(cx).is_composing() {
			return;
		}
		if self.dismiss_relation_usage_options(cx) {
			self.escape_stop = None;

			return;
		}
		if self.composer_menu.take().is_some() || self.dictation.is_some() {
			self.cancel_dictation(cx);

			self.escape_stop = None;
			self.effort_drag = None;
			self.effort_pointer = None;

			cx.notify();

			return;
		}
		if !self.command_connection_ready() {
			self.escape_stop = None;

			return;
		}
		if self.escape_stop_armed() {
			self.escape_stop = None;

			self.interrupt_current(cx);

			return;
		}

		let Some((work, turn)) = self.running_turn() else {
			self.escape_stop = None;

			return;
		};
		let armed = (work.as_str().to_owned(), turn.as_str().to_owned(), Instant::now());

		self.escape_stop = Some(armed.clone());
		cx.spawn(async move |owner, cx| {
			cx.background_executor().timer(Duration::from_secs(2)).await;

			let _ = owner.update(cx, |s, cx| {
				if s.escape_stop.as_ref() == Some(&armed) {
					s.escape_stop = None;

					cx.notify();
				}
			});
		})
		.detach();

		cx.notify();
	}

	pub(crate) fn interrupt_current(&mut self, cx: &mut Context<Self>) {
		self.escape_stop = None;

		if !self.command_connection_ready() {
			return;
		}

		if let Some((work_id, turn_id)) = self.running_turn() {
			self.execute(AgentActionDto::Interrupt { work_id, turn_id }, None, cx);
		}
	}

	pub(super) fn request_interrupt(
		&mut self,
		work_id: EntityId,
		turn_id: decodex_protocol::WireText,
		cx: &mut Context<Self>,
	) {
		if self.interrupting.is_some() {
			return;
		}

		let Some(profile) = self.profile.clone() else {
			self.feedback = Feedback::error("No service profile is configured.");

			cx.notify();

			return;
		};
		let target = (work_id.as_str().to_owned(), turn_id.as_str().to_owned());

		self.interrupting = Some(target.clone());

		let target_for_readback = target.clone();
		let request = cx.background_executor().spawn(async move {
			let runtime = Builder::new_current_thread()
				.enable_all()
				.build()
				.map_err(|_| "Cannot start cancellation".to_string())?;

			runtime.block_on(async {
				let client = AgentClient::new(profile);
				let result = client
					.execute(
						AgentActionDto::Interrupt { work_id, turn_id },
						IdempotencyKey::new(agent_surface::unique_command()).expect("command identity"),
					)
					.await;
				// The turn can finish before interruption reaches Codex. Read back before
				// presenting an error, and never reuse the send/uncertain-delivery state.
				let mut snapshot = client.query().await.ok();

                if !matches!(&result, Ok(AgentCommandResponse::Accepted { .. })) {
                    for _ in 0..2 {
                        let ended = matches!(&snapshot, Some(AgentSnapshotResult::Available(s)) if s.work_items.iter().any(|w| w.id == target_for_readback.0 && w.active_turn_id.as_deref() != Some(target_for_readback.1.as_str())));

                        if ended { break; }

                        time::sleep(Duration::from_millis(80)).await;

                        snapshot = client.query().await.ok();
                    }
                }

				Ok::<_, String>((result, snapshot))
			})
		});

		self.interrupt_task = Some(cx.spawn(async move |surface, cx| {
			let result = request.await;
			let _ = surface.update(cx, |s, cx| {
				if s.interrupting.as_ref() != Some(&target) {
					return;
				}

				let accepted = match result {
					Ok((result, snapshot)) => {
						if let Some(snapshot) = snapshot {
							s.apply_result(Ok(snapshot));
						}

						matches!(result, Ok(AgentCommandResponse::Accepted { .. }))
					},

					Err(_) => false,
				};

				if !accepted && s.interrupting.as_ref() == Some(&target) {
					s.interrupting = None;
					s.feedback = Feedback::warning(
						"Stop not confirmed. Select Stop again if the turn is still running.",
					);
				}

				s.load_history(cx);
				cx.notify();
			});
		}));

		cx.notify();
	}

	pub(super) fn refresh_prompt(cx: &mut Context<Self>) {
		#[cfg(not(test))]
		cx.background_executor().spawn(async { prompts::refresh_cache() }).detach();

		#[cfg(test)]
		let _ = cx;
	}

	pub(super) fn render_composer(
		&self,
		window: &mut Window,
		cx: &mut Context<Self>,
	) -> AnyElement {
		#[cfg(all(target_os = "macos", not(test)))]
		if self.native_controls.composer.enabled {
			return self.render_native_composer_anchor(cx);
		}

		gpui::div()
			.w_full()
			.px(gpui::px(CONVERSATION_INSET))
			.pt(gpui::px(COMPOSER_TOP_GAP))
			.pb(gpui::px(COMPOSER_BOTTOM_GAP))
			.flex()
			.flex_col()
			.items_center()
			.child(
				self.render_composer_capsule(false, window, cx)
					.child(self.render_composer_popover(cx)),
			)
			.into_any_element()
	}

	fn update_message_placeholder(&self, cx: &mut Context<Self>) {
		let suggestion = self.prompt_suggestion(cx);
		let hint = suggestion.is_some().then(|| "Tab".into());
		let input = if self.native_agents.selected.is_some() {
			self.conversation_composer()
		} else {
			&self.composer
		};
		let placeholder = if let Some(suggestion) = suggestion {
			suggestion.to_owned()
		} else if self.native_agents.selected.is_none()
			&& input.read(cx).content().is_empty()
			&& (self.is_new_conversation()
				|| self.conversation_work().is_none_or(|work| work.codex_thread_id.is_none()))
			&& !self.sending
			&& !self
				.visible_conversation_feedback()
				.is_some_and(|feedback| matches!(feedback.tone, Tone::Error | Tone::Warning))
		{
			prompts::session_quote()
		} else {
			"Message".to_owned()
		};

		input.update(cx, |input, cx| {
			input.set_placeholder(placeholder, cx);
			input.set_placeholder_hint(hint, self.prompt_suggestion_busy(), cx);
		});
	}

	pub(super) fn render_composer_capsule(
		&self,
		native: bool,
		window: &mut Window,
		cx: &mut Context<Self>,
	) -> Stateful<Div> {
		let capsule = composer_capsule(native);
		let (blocked, opacity) = ui_feedback::composer_block(
			self.feedback_scope(),
			self.composer_unavailable_reason(),
			window,
			cx,
		);
		let ready = ui_motion::value(
			"composer-ready-opacity",
			if blocked.is_none() { 1. } else { 0. },
			window,
			cx,
		);

		if let Some(reason) = blocked {
			return self.render_blocked_composer(capsule, reason, opacity, window, cx);
		}

		self.update_message_placeholder(cx);

		let editor = self.composer_editor(native, window, cx);

		capsule
			.pb(gpui::px(COMPOSER_PRIMARY_INSET))
			.on_key_down(cx.listener(|s, e: &KeyDownEvent, _, cx| {
				if shortcuts::matches(&InterruptReply, &e.keystroke, cx) {
					if !e.is_held {
						s.escape_interrupt(cx);
					}

					cx.stop_propagation();
				}
			}))
			.on_drop(cx.listener(|s, paths: &ExternalPaths, _, cx| {
				if s.native_agents.selected.is_none() && s.async_question_composer().is_none() {
					s.attach_paths(paths.0.to_vec(), cx);
				}
			}))
			.child(
				gpui::div()
					.w_full()
					.flex()
					.flex_col()
					.gap(gpui::px(CONTROL_GAP))
					.opacity(ready)
					.when(
						self.native_agents.selected.is_none()
							&& !self.voice_on_current_conversation(),
						|d| d.child(self.composer_question_panel(cx)),
					)
					.when(
						self.native_agents.selected.is_none()
							&& self.async_question_composer().is_none(),
						|d| {
							d.children(self.attachment_row(cx))
								.children(self.task_reference_row(cx))
						},
					)
					.map(|capsule| {
						let controls = self.composer_toolbar(window, cx);

						if self.voice_on_current_conversation() {
							capsule.child(toolbar::action_row().child(editor).child(controls))
						} else {
							capsule
								.child(gpui::div().flex().flex_col().child(editor).child(controls))
						}
					}),
			)
	}

	fn composer_editor(
		&self,
		native: bool,
		window: &mut Window,
		cx: &mut Context<Self>,
	) -> Stateful<Div> {
		gpui::div()
			.id("composer-editor-area")
			.when(self.prompt_suggestion(cx).is_some() && !self.prompt_suggestion_busy(), |d| {
				d.key_context("PromptSuggestion")
			})
			.debug_selector(|| "composer-editor-area".into())
			.flex()
			.flex_col()
			.flex_1()
			.when(!self.voice_on_current_conversation(), |d| d.flex_none().w_full())
			.min_w_0()
			.when(native, |d| {
				d.on_mouse_down(
					MouseButton::Left,
					cx.listener(|s, _, _, cx| {
						s.composer_menu = None;

						cx.notify();
					}),
				)
			})
			.on_action(cx.listener(|s, _: &SubmitComposer, _, cx| {
				s.submit(cx);
				cx.stop_propagation();
			}))
			.on_action(cx.listener(|s, _: &AcceptSuggestion, window, cx| {
				if s.composer.focus_handle(cx).is_focused(window)
					&& s.prompt_suggestion(cx).is_some()
					&& !s.prompt_suggestion_busy()
				{
					s.accept_prompt_suggestion(cx);
					cx.stop_propagation();
				} else {
					cx.propagate();
				}
			}))
			.map(|editor| {
				if let Some(waveform) = self.voice_controls(window, cx) {
					editor.child(waveform)
				} else {
					editor.child(self.conversation_composer().clone())
				}
			})
	}

	fn render_blocked_composer(
		&self,
		capsule: Stateful<Div>,
		reason: &'static str,
		opacity: f32,
		window: &mut Window,
		cx: &mut Context<Self>,
	) -> Stateful<Div> {
		let input = self.conversation_composer();

		if input.focus_handle(cx).is_focused(window) {
			window.blur(cx);
		}
		if self.composer_menu.is_some() {
			let owner = cx.entity().downgrade();

			cx.defer(move |cx| {
				let _ = owner.update(cx, |s, cx| {
					s.composer_menu_content = None;

					s.dismiss_composer_menu(cx);
				});
			});
		}

		let archived = reason == ARCHIVED_MESSAGE;
		let reviewing = self.blocked_fork_review_visible();
		let notice = if reviewing {
			self.selected.as_deref().map(|work| self.prompt_edit_panel(work, cx))
		} else if archived {
			self.conversation_work().map(|work| self.archive_notice(&work, cx))
		} else {
			Some(self.connection_notice(reason, cx))
		};

		capsule.justify_center().child(
			gpui::div()
				.id("composer-blocked")
				.debug_selector(|| "composer-blocked".into())
				.opacity(opacity)
				.w_full()
				.flex_1()
				.px(gpui::px(8.))
				.flex()
				.flex_col()
				.justify_center()
				.text_center()
				.children(notice)
				.when(!reviewing && self.locked_branch_source().is_some(), |d| {
					d.child(self.workspace_button(
						"locked-thread-branch".into(),
						"Fork".into(),
						|s, cx| s.review_locked_branch(cx),
						cx,
					))
				})
				.when(self.voice_on_current_conversation() || self.dictation.is_some(), |d| {
					d.child(self.workspace_action(
						"composer-stop-recording".into(),
						"Stop recording".into(),
						|s, cx| s.stop_voice(cx),
						cx,
					))
				}),
		)
	}

	pub(super) fn render_composer_popover(&self, cx: &mut Context<Self>) -> impl IntoElement {
		if self.workspace_connecting() || self.composer_unavailable_reason().is_some() {
			return gpui::div().absolute();
		}
		#[cfg(all(target_os = "macos", not(test)))]
		if self.native_controls.composer.enabled && !self.native_controls.menu.failed {
			// The attached menu owns composition above the native composer.
			// Keep the outside-click listener mounted while menu state stays local.
			return gpui::div().absolute().inset_0().on_mouse_down_out(cx.listener(
				|s, event: &MouseDownEvent, _, cx| {
					if selection_menu(s.composer_menu) && !s.hits_open_conversation_settings(event)
					{
						s.dismiss_composer_menu(cx);
					}
				},
			));
		}

		let menu = self.composer_menu.or(self.composer_menu_content);

		if !selection_menu(menu) {
			return gpui::div().absolute();
		}

		let settings = menu == Some("agent-settings");
		let anchor = if settings {
			self.conversation_settings_anchor.map(|(bounds, _)| bounds)
		} else {
			menu.and_then(|key| self.menu_trigger_bounds.get(composer_menu_trigger(key)).copied())
		};
		let Some(anchor) = anchor else {
			return gpui::div().absolute();
		};
		let Some(content) = self.composer_options(cx) else {
			return gpui::div().absolute();
		};
		let padding = gpui::px(POPOVER_PADDING);
		let (alignment, position) = if settings {
			(
				Anchor::TopRight,
				gpui::point(
					anchor.right() + padding,
					anchor.bottom() + gpui::px(crate::shell::agent_surface::ui_theme::POPOVER_GAP)
						- padding,
				),
			)
		} else {
			(Anchor::BottomLeft, gpui::point(anchor.left() - padding, anchor.top()))
		};

		gpui::div().absolute().inset_0().child(
			gpui::deferred(
				gpui::anchored().anchor(alignment).snap_to_window().position(position).child(
					// Match the native panel's surface width; the arrival wrapper also
					// reserves an outer gutter for its shadow.
					gpui::div()
						.w(gpui::px(composer_menu_width(menu) + POPOVER_PADDING * 2.))
						.child(ui_motion::popover(
							"composer-popover-motion",
							self.composer_menu.is_some(),
							content,
						)),
				),
			)
			.priority(2),
		)
	}

	pub(in crate::shell) fn hits_open_conversation_settings(&self, event: &MouseDownEvent) -> bool {
		event.button == MouseButton::Left
			&& self.composer_menu == Some("agent-settings")
			&& self
				.conversation_settings_anchor
				.is_some_and(|(bounds, _)| bounds.contains(&event.position))
	}

	fn attachment_options(&self, cx: &mut Context<Self>) -> AnyElement {
		gpui::div()
			.flex()
			.flex_col()
			.gap(gpui::px(2.))
			.child(self.composer_control(
				"attachment-item",
				"Add attachments…".into(),
				"Add attachments",
				|s, cx| {
					s.composer_menu = None;

					s.pick_attachments(cx);
				},
				cx,
			))
			.child(ui_theme::menu_separator())
			.child(self.composer_control(
				"skill-item",
				"Use Skill…".into(),
				"Use Skill",
				|s, cx| {
					s.open_skill_picker(cx);
					s.notify_composer_controls(cx);
				},
				cx,
			))
			.child(self.composer_control(
				"task-reference-item",
				"Reference Conversation…".into(),
				"Reference Conversation",
				|s, cx| s.toggle_composer_menu("tasks", cx),
				cx,
			))
			.child(ui_theme::menu_separator())
			.child(self.composer_control(
				"conversation-details-item",
				"Conversation details".into(),
				"Conversation details",
				|s, cx| {
					s.composer_menu = None;

					if let Some(work) = s.selected.clone() {
						s.workspace.details_visible = true;

						s.workspace.details_focus_requested.set(true);
						s.open_recap(&work, cx);
					}

					cx.notify();
				},
				cx,
			))
			.child(self.composer_control(
				"manage-assistant-speed",
				"Manage Assistant speed…".into(),
				"Manage Assistant speed…",
				|s, cx| {
					s.dismiss_composer_menu(cx);
					cx.emit(CatalogEvent::OpenAgentSettings);
				},
				cx,
			))
			.when(self.subagent_speed_work().is_some(), |menu| {
				menu.child(self.composer_control(
					"subagent-speed",
					"Subagent speed…".into(),
					"Subagent speed…",
					|s, cx| {
						s.dismiss_composer_menu(cx);
						s.open_subagent_speed(cx);
					},
					cx,
				))
			})
			.child(ui_theme::menu_separator())
			.child(self.composer_control(
				"delivery",
				if self.steer { "Steer" } else { "Queue" }.into(),
				if self.steer { "Add to the current turn" } else { "Send after the current turn" },
				|s, cx| {
					s.steer = !s.steer;

					cx.notify();
				},
				cx,
			))
			.into_any_element()
	}

	fn composer_toolbar(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
		if self.native_agents.selected.is_some() {
			return toolbar::action_row()
				.h(gpui::px(CONTROL_SIZE))
				.gap(gpui::px(CONTROL_MARGIN))
				.child(
					gpui::div()
						.flex_1()
						.min_w_0()
						.text_ellipsis()
						.text_size(typography::text_size(11.))
						.text_color(crate::ui_theme::rgb(TEXT_MUTED))
						.child(match &self.native_agents.detail {
							Some(NativeAgentsResult::Conversation {
								permission_mode,
								model,
								reasoning_effort,
								service_tier,
								..
							}) => {
								let permissions = permission_mode
									.map_or("Permissions not reported", |mode| mode.label());
								let speed = match service_tier.as_deref() {
									Some(tier) => session_settings::speed_label(tier),
									None => "Speed not reported",
								};

								format!(
									"{} ({}, {permissions}, {speed})",
									model.as_deref().unwrap_or("Model unknown"),
									reasoning_effort.as_deref().unwrap_or("Effort unknown")
								)
							},
							_ => "Permissions and speed are managed by the parent Agent".into(),
						}),
				)
				.justify_end()
				.child(
					if self.running_turn().is_some()
						&& self.conversation_composer().read(cx).content().trim().is_empty()
					{
						self.composer_control(
							"stop",
							"".into(),
							"Stop",
							|s, cx| s.interrupt_current(cx),
							cx,
						)
						.into_any_element()
					} else {
						self.composer_control(
							"send",
							"".into(),
							"Send (Enter)",
							|s, cx| s.send_native_agent(cx),
							cx,
						)
						.into_any_element()
					},
				)
				.into_any_element();
		}

		if let Some(controls) = self.dictation_controls(window, cx) {
			return toolbar::action_row().child(controls).into_any_element();
		}

		if self.voice_on_current_conversation()
			&& let Some(controls) = self.voice_toolbar(cx)
		{
			return controls;
		}

		TextToolbar::new(self, cx).into_any_element()
	}

	pub(super) fn composer_control(
		&self,
		id: &'static str,
		label: String,
		tip: &'static str,
		action: fn(&mut Self, &mut Context<Self>),
		cx: &mut Context<Self>,
	) -> impl IntoElement {
		self.composer_control_with_window(id, label, tip, move |s, _, cx| action(s, cx), cx)
	}

	pub(super) fn composer_control_with_window(
		&self,
		id: &'static str,
		label: String,
		tip: &'static str,
		action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + Copy + 'static,
		cx: &mut Context<Self>,
	) -> AnyElement {
		if matches!(
			id,
			"attachment-item"
				| "delivery"
				| "task-sample-item"
				| "skill-item"
				| "task-reference-item"
				| "conversation-details-item"
				| "manage-assistant-speed"
				| "subagent-speed"
		) {
			return ui_theme::menu_row(format!("composer-{id}"), true)
				.debug_selector(move || format!("composer-{id}"))
				.aria_label(tip)
				.flex()
				.items_center()
				.gap(gpui::px(10.))
				.child(self.composer_control_content(id, label, cx))
				.on_click(cx.listener(move |s, _, window, cx| action(s, window, cx)))
				.on_key_down(cx.listener(move |s, e: &KeyDownEvent, window, cx| {
					if !e.is_held && ["enter", "space"].contains(&e.keystroke.key.as_str()) {
						action(s, window, cx);

						cx.stop_propagation();
					}
				}))
				.smooth()
				.into_any_element();
		}

		self.composer_button(id, &label, tip, action, cx)
			.child(self.composer_control_content(id, label, cx))
			.smooth()
			.into_any_element()
	}

	fn composer_button(
		&self,
		id: &'static str,
		label: &str,
		tip: &'static str,
		action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + Copy + 'static,
		cx: &mut Context<Self>,
	) -> Stateful<Div> {
		let send = id == "send";
		let dictation_action = self.dictation.is_some()
			&& matches!(id, "send" | "dictation-cancel" | "dictation-finish");
		let disabled = (send && self.composer_unavailable_reason().is_some())
			|| (id == "model" && self.composer_models(cx).is_none());
		let menu_active = self.composer_menu.is_some_and(|menu| composer_menu_trigger(menu) == id);
		let target = cx.entity().downgrade();
		let tooltip = self.composer_control_tip(id, label, tip, disabled, cx);

		gpui::div()
			.id(SharedString::from(format!("composer-{id}")))
			.debug_selector(move || format!("composer-{id}"))
			.role(Role::Button)
			.tab_index(if disabled { -1 } else { 0 })
			.aria_label(tooltip.clone())
			.h(gpui::px(CONTROL_SIZE))
			.px(gpui::px(6.0))
			.flex_none()
			.rounded(gpui::px(CONTROL_RADIUS))
			.when(!["model", "effort", "send", "voice-mute", "voice-end"].contains(&id), |d| {
				d.w(gpui::px(CONTROL_SIZE)).px_0()
			})
			.flex()
			.items_center()
			.justify_center()
			.text_size(typography::text_size(12.0))
			.line_height(typography::text_size(16.0))
			.whitespace_nowrap()
			.text_color(ui_theme::rgb(if send { ON_PRIMARY } else { TEXT_MUTED }))
			.when(id == "model", |d| {
				d.px_0()
					.text_size(typography::text_size(BODY_SIZE))
					.font_weight(FontWeight::NORMAL)
					.flex_shrink(1.)
					.min_w_0()
					.max_w(gpui::px(MODEL_CONTROL_MAX_WIDTH))
					.overflow_hidden()
			})
			.when(menu_active, |d| d.bg(ui_theme::rgba(HOVER_FILL)))
			.when(["model", "attach", "permissions"].contains(&id), |d| {
				d.aria_expanded(menu_active)
			})
			.when(send, |d| {
				d.size(gpui::px(CONTROL_SIZE)).rounded_full().bg(ui_theme::rgb(PRIMARY_FILL))
			})
			.when(dictation_action, |d| d.w(gpui::px(26.)).h(gpui::px(26.)).px_0().rounded_full())
			.when(disabled, |d| d.opacity(0.35))
			.when(!disabled, |d| d.cursor_pointer())
			.hover(move |d| {
				if disabled {
					return d;
				}

				d.bg(composer_hover_fill(send))
			})
			.focus_visible(move |d| d.bg(composer_hover_fill(send)))
			.when(
				!menu_active && !["model", "effort", "voice-mute", "voice-end"].contains(&id),
				|d| d.hover_hint(tooltip.clone()),
			)
			.on_click(cx.listener(move |s, _, window, cx| {
				if !disabled {
					action(s, window, cx);
				}
			}))
			.on_key_down(cx.listener(move |s, e: &KeyDownEvent, window, cx| {
				if !disabled && ["enter", "space"].contains(&e.keystroke.key.as_str()) {
					action(s, window, cx);

					cx.stop_propagation();
				}
			}))
			.when(["model", "effort", "attach", "permissions"].contains(&id), |d| {
				d.child(
					gpui::canvas(
						move |bounds, _, cx| {
							let _ = target.update(cx, |s, _| {
								s.menu_trigger_bounds.insert(id, bounds);
							});
						},
						|_, _, _, _| {},
					)
					.absolute()
					.inset_0(),
				)
			})
			.when(["model", "attach", "permissions"].contains(&id), |d| {
				d.active(|d| d.bg(ui_theme::rgba(PRESSED_FILL)))
			})
	}

	fn composer_control_tip(
		&self,
		id: &str,
		label: &str,
		tip: &str,
		disabled: bool,
		cx: &Context<Self>,
	) -> String {
		if disabled && id == "model" {
			format!("Model selection: {label}")
		} else if disabled {
			"Sending paused until the connection is restored".to_owned()
		} else if id == "model" {
			let speed = self.composer_turn_speed(cx).map(|speed| speed.selection);
			let detail = speed.filter(|speed| speed.is_fallback()).map_or_else(
				|| format!("Speed: {}", self.composer_speed_label(cx)),
				|speed| speed.notice(),
			);

			format!("Model and reasoning: {label}\n{detail}")
		} else if id == "permissions" && label != "Permissions" {
			format!("Permissions: {label}")
		} else {
			tip.to_owned()
		}
	}

	fn composer_control_content(&self, id: &str, label: String, cx: &Context<Self>) -> AnyElement {
		match id {
			"send" => PrimaryMark {
				mode: if self.native_agents.selected.is_some()
					|| self.dictation.is_some()
					|| self.async_question_composer().is_some()
				{
					PrimaryMode::Send
				} else if self.stop_button(cx) {
					PrimaryMode::Stop
				} else if self.composer.read(cx).content().trim().is_empty()
					&& self.attachments.is_empty()
					&& self.task_references.is_empty()
				{
					PrimaryMode::Live
				} else {
					PrimaryMode::Send
				},
				armed: self.escape_stop_armed(),
				pending: self.awaiting_start(cx) || self.interrupting.is_some(),
			}
			.into_any_element(),
			"attach" => workspace_symbols::icon(Symbol::Plus),
			"permissions" => workspace_symbols::icon(self.permission_symbol()),
			"attachment-item" => gpui::div()
				.flex()
				.items_center()
				.gap(gpui::px(10.))
				.child(workspace_symbols::icon(Symbol::Plus))
				.child("Add attachments…")
				.into_any_element(),
			"dictation" => workspace_symbols::icon_sized(Symbol::Microphone, 18.),
			"dictation-cancel" => workspace_symbols::icon_sized(Symbol::Close, 14.),
			"dictation-finish" => workspace_symbols::icon_sized(Symbol::Confirm, 14.),
			"delivery" => gpui::div()
				.w_full()
				.flex()
				.items_center()
				.gap(gpui::px(10.))
				.child(workspace_symbols::icon(Symbol::ActivityHandoff))
				.child("Send mode")
				.child(gpui::div().flex_1())
				.child(gpui::div().text_color(crate::ui_theme::rgb(TEXT)).child(label))
				.child(gpui::div().w(gpui::px(12.)).flex_none())
				.into_any_element(),
			"task-sample-item"
			| "skill-item"
			| "task-reference-item"
			| "conversation-details-item"
			| "manage-assistant-speed"
			| "subagent-speed" => gpui::div()
				.w_full()
				.min_w_0()
				.flex()
				.items_center()
				.gap(gpui::px(10.))
				.child(workspace_symbols::icon(match id {
					"task-sample-item" => Symbol::Plus,
					"skill-item" => Symbol::ActivityCommand,
					"task-reference-item" => Symbol::Link,
					"manage-assistant-speed" => Symbol::NavigationAssistant,
					"subagent-speed" => Symbol::Fast,
					_ => Symbol::Document,
				}))
				.child(gpui::div().flex_1().min_w_0().child(label))
				.into_any_element(),
			"model" => gpui::div()
				.flex()
				.min_w_0()
				.px(gpui::px(CONTROL_INSET))
				.child(self.composer_model_content(label, cx))
				.into_any_element(),
			_ => gpui::div().child(label).into_any_element(),
		}
	}

	fn composer_model_content(&self, label: String, cx: &Context<Self>) -> AnyElement {
		if self.composer_models(cx).is_none() {
			return gpui::div().text_ellipsis().child(label).into_any_element();
		}

		let available = self.composer_model_value(cx).is_some();
		let speed = self.composer_turn_speed(cx).map(|speed| speed.selection);

		gpui::div()
			.flex()
			.items_center()
			.min_w_0()
			.gap(gpui::px(2.))
			.whitespace_nowrap()
			.text_color(crate::ui_theme::rgb(TEXT))
			.when_some(
				speed.as_ref().filter(|speed| !speed.is_fallback()).and_then(|speed| {
					let tier = speed.effective.clone();

					session_settings::speed_symbol(tier.as_str()).map(|symbol| (tier, symbol))
				}),
				|d, (tier, symbol)| {
					d.child(
						gpui::div()
							.debug_selector(move || format!("model-speed-{}", tier.as_str()))
							.text_color(crate::ui_theme::rgb(ACCENT))
							.child(workspace_symbols::icon(symbol)),
					)
				},
			)
			.child(gpui::div().min_w_0().max_w(gpui::px(180.)).text_ellipsis().child(label))
			.when_some(
				available.then(|| self.composer_effort_value(cx)).flatten(),
				|row, effort| {
					row.child(
						gpui::div().ml(gpui::px(4.)).child(controls::effort_indicator(&effort)),
					)
				},
			)
			.when_some(speed.filter(|speed| speed.is_fallback()), |row, speed| {
				row.child(
					gpui::div()
						.debug_selector(|| "model-speed-fallback".into())
						.ml(gpui::px(4.))
						.flex()
						.items_center()
						.gap(gpui::px(3.))
						.text_color(ui_theme::rgb(WARNING))
						.child(Tone::Warning.icon())
						.child(session_settings::speed_label(speed.effective.as_str()).to_owned()),
				)
			})
			.into_any_element()
	}

	fn toggle_composer_menu(&mut self, name: &'static str, cx: &mut Context<Self>) {
		if name == "model" && self.composer_models(cx).is_none() {
			return;
		}

		let header_changed =
			name == "agent-settings" || self.composer_menu == Some("agent-settings");

		self.escape_stop = None;

		let same_menu = self.composer_menu == Some(name);

		self.composer_menu = if same_menu { None } else { Some(name) };

		frame_trace::popup_event("selection", self.composer_menu, self.composer_menu.is_some());

		if self.composer_menu.is_some() {
			self.composer_menu_content = self.composer_menu;

			if name == "permissions" {
				self.refresh_composer_permissions(true, cx);
			}
			if name == "agent-settings" {
				self.load_capabilities(cx);
				self.refresh_composer_model_settings(cx);
			}
		}

		self.notify_composer_controls(cx);

		if header_changed {
			cx.notify();
		}
	}

	pub(super) fn dismiss_composer_menu(&mut self, cx: &mut Context<Self>) {
		let header_changed = self.composer_menu.take() == Some("agent-settings");

		self.effort_drag = None;
		self.effort_pointer = None;

		self.notify_composer_controls(cx);

		if header_changed {
			cx.notify();
		}
	}

	pub(super) fn notify_composer_controls(&self, cx: &mut Context<Self>) {
		#[cfg(all(target_os = "macos", not(test)))]
		if self.notify_native_composer_controls(cx) {
			return;
		}

		cx.notify();
	}

	pub(super) fn composer_options(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
		// Retain the last content for reuse by the hidden native panel.
		let menu = self.composer_menu.or(self.composer_menu_content)?;

		Some(
			gpui::div()
				.id("composer-menu-popover")
				.occlude()
				.on_key_down(cx.listener(|s, event: &KeyDownEvent, window, cx| {
					if event.keystroke.key == "escape" {
						s.dismiss_composer_menu(cx);
						s.focus_message(window, cx);
						cx.stop_propagation();
					}
				}))
				.on_mouse_down_out(cx.listener(|s, event: &MouseDownEvent, _, cx| {
					let trigger_hit = {
						#[cfg(all(target_os = "macos", not(test)))]
						let same_window = !s.native_controls.composer.enabled;
						#[cfg(not(all(target_os = "macos", not(test))))]
						let same_window = true;

						same_window
							&& s.menu_trigger_bounds
								.values()
								.any(|bounds| bounds.contains(&event.position))
					};

					if trigger_hit || s.hits_open_conversation_settings(event) {
						return;
					}

					s.dismiss_composer_menu(cx);
				}))
				.p(gpui::px(POPOVER_CONTENT_PADDING))
				.w_full()
				.flex()
				.flex_col()
				.gap(gpui::px(6.))
				.child(if menu == "tasks" {
					self.task_reference_options(cx)
				} else if menu == "skills" {
					self.skill_options(cx)
				} else if menu == "permissions" {
					self.permission_options(cx)
				} else if menu == "agent-settings" {
					let height = self.conversation_settings_anchor.map_or(320., |(_, below)| {
						let insets = crate::shell::agent_surface::ui_theme::POPOVER_GAP
							+ 2. * (POPOVER_PADDING + POPOVER_CONTENT_PADDING);

						(f32::from(below) - insets).clamp(1., 480.)
					});

					gpui::div()
						.id("agent-settings-scroll")
						.debug_selector(|| "conversation-settings-popover".into())
						.max_h(gpui::px(height))
						.overflow_y_scroll()
						.child(self.render_preferences(cx))
						.into_any_element()
				} else if menu == "attachments" {
					self.attachment_options(cx)
				} else {
					self.model_options(self.composer_models(cx)?, cx)
				})
				.into_any_element(),
		)
	}

	fn model_options(&self, models: &[AgentModelDto], cx: &mut Context<Self>) -> AnyElement {
		let speed = self.composer_turn_speed(cx);
		let source = speed.as_ref().map_or("Default", |speed| speed.source.label());

		gpui::div()
			.id("model-options")
			.debug_selector(|| "model-options".into())
			.flex()
			.flex_col()
			.gap(gpui::px(2.))
			.child(self.model_palette(models, cx))
			.child(ui_theme::menu_separator())
			.child(ui_theme::menu_section(
				"Speed",
				gpui::div()
					.flex()
					.flex_col()
					.gap(gpui::px(2.))
					.child(
						gpui::div()
							.w_full()
							.flex()
							.px(gpui::px(POPOVER_PADDING))
							.child(self.service_tier_picker(cx)),
					)
					.child(
						gpui::div()
							.id("model-speed-source")
							.debug_selector(|| "model-speed-source".into())
							.role(Role::Status)
							.aria_label(format!("Speed source: {source}"))
							.flex()
							.items_center()
							.justify_between()
							.h(gpui::px(TREE_ROW_HEIGHT))
							.px(gpui::px(POPOVER_PADDING))
							.text_size(typography::text_size(COMPACT_BODY_SIZE))
							.line_height(typography::text_size(COMPACT_BODY_LINE_HEIGHT))
							.child(
								gpui::div().text_color(ui_theme::rgb(TEXT_MUTED)).child("Source"),
							)
							.child(source),
					)
					.children(self.model_speed_lock(cx)),
			))
			.when_some(
				speed.map(|speed| speed.selection).filter(|speed| speed.is_fallback()),
				|menu, speed| {
					menu.child(
						gpui::div()
							.debug_selector(|| "model-speed-fallback-note".into())
							.flex()
							.items_center()
							.gap(gpui::px(6.))
							.px(gpui::px(POPOVER_PADDING))
							.py(gpui::px(3.))
							.text_size(typography::text_size(COMPACT_BODY_SIZE))
							.line_height(typography::text_size(COMPACT_BODY_LINE_HEIGHT))
							.text_color(ui_theme::rgb(WARNING))
							.child(Tone::Warning.icon())
							.child(gpui::div().flex_1().min_w_0().child(speed.notice())),
					)
				},
			)
			.when(self.selected_model(cx).is_some(), |menu| {
				menu.child(ui_theme::menu_separator()).child(self.effort_scale(cx))
			})
			.into_any_element()
	}

	pub(super) fn select_composer_option(
		&mut self,
		menu: &str,
		value: &str,
		cx: &mut Context<Self>,
	) {
		if menu == "model" {
			if let Some(effort) = self
				.composer_effort_value(cx)
				.and_then(|effort| ConversationReasoningEffort::new(effort).ok())
			{
				self.effort = effort;
			}

			self.model.update(cx, |input, cx| input.set_content(value, cx));
			self.mark_model_intent(cx);
			self.reconcile_selected_model_effort(cx);
		} else {
			let Ok(effort) = ConversationReasoningEffort::new(value) else { return };

			self.effort = effort;

			self.mark_effort_intent(cx);
		}

		self.remember_composer_execution(cx);
		self.save_draft_document(cx);
		cx.notify();
	}

	pub(super) fn usage_line(&self, _cx: &mut Context<Self>) -> Option<AnyElement> {
		let context = self.context_usage_line();
		let cost = self.conversation_cost();

		if context.is_none() && cost.is_none() {
			return None;
		}

		Some(
			gpui::div()
				.debug_selector(|| "composer-usage-line".into())
				.min_w_0()
				.ml_auto()
				.flex_shrink(1.)
				.flex()
				.overflow_hidden()
				.child(
					gpui::div()
						.min_w_0()
						.flex()
						.items_center()
						.pl(gpui::px(CONTROL_MARGIN))
						.pr(gpui::px(CONTROL_MARGIN - CONTROL_GAP))
						.gap(gpui::px(METRIC_GROUP_GAP))
						.children(context)
						.children(cost),
				)
				.into_any_element(),
		)
	}

	fn context_usage_line(&self) -> Option<AnyElement> {
		let (id, AgentHistoryResult::Available { usage: Some(usage), .. }) =
			self.history.as_ref()?
		else {
			return None;
		};

		if self.selected.as_ref() != Some(id) || usage.context_tokens == 0 {
			return None;
		}

		let capacity = usage.context_window.filter(|size| *size > 0)?;
		let percent = usage.context_tokens as f64 / capacity as f64 * 100.0;

		Some(
			gpui::div()
				.id("composer-context-detail")
				.debug_selector(|| "composer-context-detail".into())
				.aria_label(format!("Context: {} of {} tokens", usage.context_tokens, capacity))
				.flex_shrink(1.)
				.min_w_0()
				.overflow_hidden()
				.flex()
				.justify_end()
				.items_center()
				.gap(gpui::px(METADATA_GAP))
				.text_size(typography::text_size(11.))
				.line_height(typography::text_size(16.))
				.text_color(crate::ui_theme::rgb(TEXT_MUTED))
				.child(context_ring((percent / 100.0).clamp(0.0, 1.0) as f32))
				.child(gpui::div().min_w_0().text_ellipsis().child(format!(
					"CTX {} / {}",
					agent_surface::compact_tokens(usage.context_tokens),
					agent_surface::compact_tokens(capacity),
				)))
				.into_any_element(),
		)
	}

	fn attachment_row(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
		if self.attachments.is_empty() {
			return None;
		}

		let mut row = gpui::div()
			.flex()
			.flex_wrap()
			.gap(gpui::px(CONTROL_GAP))
			.px(gpui::px(COMPOSER_TEXT_INSET));

		for file in &self.attachments {
			let path = std::path::PathBuf::from(file.path.as_str());
			let label = file
				.skill_name
				.as_ref()
				.map(|name| format!("Skill: {}", name.as_str()))
				.unwrap_or_else(|| {
					path.file_name().unwrap_or_default().to_string_lossy().into_owned()
				});
			let remove = file.clone();

			row = row.child(
				gpui::div()
					.id(SharedString::from(
						serde_json::json!([
							"attachment",
							file.path.as_str(),
							file.skill_name
								.as_ref()
								.map(crate::shell::agent_surface::WireText::as_str)
						])
						.to_string(),
					))
					.role(Role::Button)
					.tab_index(0)
					.aria_label(format!("Remove attachment {label}"))
					.h(gpui::px(CONTROL_SIZE))
					.max_w(gpui::px(220.0))
					.px(gpui::px(CONTROL_MARGIN))
					.flex()
					.items_center()
					.gap(gpui::px(CONTROL_GAP))
					.rounded(gpui::px(CONTROL_RADIUS))
					.bg(crate::ui_theme::rgba(0xffffff0a))
					.text_size(typography::text_size(11.0))
					.cursor_pointer()
					.when(file.image, |d| {
						d.child(
							gpui::img(path)
								.size(gpui::px(CONTROL_SIZE - 2. * CONTROL_INSET))
								.rounded(gpui::px(CONTROL_INSET)),
						)
					})
					.child(gpui::div().min_w_0().overflow_hidden().text_ellipsis().child(label))
					.child("×")
					.on_click(cx.listener({
						let remove = remove.clone();

						move |s, _, _, cx| {
							s.attachments.retain(|f| f != &remove);
							cx.notify();
						}
					}))
					.on_key_down(cx.listener(move |s, e: &KeyDownEvent, _, cx| {
						if ["enter", "space", "backspace"].contains(&e.keystroke.key.as_str()) {
							s.attachments.retain(|f| f != &remove);
							cx.notify();
							cx.stop_propagation();
						}
					}))
					.smooth(),
			);
		}

		Some(row.into_any_element())
	}

	fn pick_attachments(&mut self, cx: &mut Context<Self>) {
		let epoch = self.command_epoch;
		let owner = self.composer_manager.clone();
		let result = cx.prompt_for_paths(PathPromptOptions {
			files: true,
			directories: true,
			multiple: true,
			prompt: Some("Add to message".into()),
		});

		cx.spawn(async move |s, cx| {
			if let Ok(Ok(Some(paths))) = result.await {
				let _ = s.update(cx, |s, cx| {
					if s.command_epoch == epoch && s.composer_manager == owner {
						s.attach_paths(paths, cx);
					}
				});
			}
		})
		.detach();
	}

	fn attach_paths(&mut self, paths: Vec<std::path::PathBuf>, cx: &mut Context<Self>) {
		for path in paths {
			if self.attachments.len() >= 16 {
				self.feedback = Feedback::warning("Attach at most 16 files or folders.");

				break;
			}

			let Some(path) = path.canonicalize().ok().filter(|p| p.is_file() || p.is_dir()) else {
				self.feedback = Feedback::error("File or folder unavailable.");

				continue;
			};
			let image = path.is_file()
				&& path.extension().and_then(|s| s.to_str()).is_some_and(|s| {
					["png", "jpg", "jpeg", "webp", "gif"].contains(&s.to_ascii_lowercase().as_str())
				});
			let Ok(path) = ConversationWorkingDirectory::new(path.to_string_lossy().as_ref())
			else {
				continue;
			};
			let file = AgentAttachmentDto { path, image, skill_name: None };

			if !self.attachments.contains(&file) {
				self.attachments.push(file);
			}
		}

		cx.notify();
	}

	pub(super) fn attach_clipboard(&mut self, item: &ClipboardItem, cx: &mut Context<Self>) {
		for entry in &item.entries {
			match entry {
				ClipboardEntry::ExternalPaths(paths) => self.attach_paths(paths.0.to_vec(), cx),
				ClipboardEntry::Image(image) => match save_clipboard_image(image) {
					Ok(path) => self.attach_paths(vec![path], cx),
					Err(error) => {
						self.feedback = Feedback::error(format!("Could not attach image: {error}"));

						cx.notify();
					},
				},
				_ => {},
			}
		}
	}
}

pub(super) fn selection_menu(menu: Option<&str>) -> bool {
	matches!(
		menu,
		Some("model" | "permissions" | "attachments" | "tasks" | "skills" | "agent-settings")
	)
}

pub(super) fn composer_menu_trigger(menu: &str) -> &str {
	match menu {
		"model" | "permissions" => menu,
		_ => "attach",
	}
}

pub(super) fn composer_menu_width(menu: Option<&str>) -> f32 {
	match menu {
		Some("permissions") => 260.,
		Some("tasks") => 280.,
		Some("agent-settings" | "skills") => 320.,
		_ => 224.,
	}
}

#[cfg(any(test, target_os = "macos"))]
pub(super) fn composer_menu_bounds(
	anchor: gpui::Bounds<gpui::Pixels>,
	height: f32,
	width: f32,
	viewport: gpui::Size<gpui::Pixels>,
	below: bool,
) -> gpui::Bounds<gpui::Pixels> {
	let (left, top) = if below {
		(f32::from(anchor.right()) - width, f32::from(anchor.bottom()) + ui_theme::POPOVER_GAP)
	} else {
		(f32::from(anchor.left()), f32::from(anchor.top()) - height - ui_theme::POPOVER_GAP)
	};
	let x = left.clamp(8., (f32::from(viewport.width) - width - 8.).max(8.));
	let y = top.clamp(8., (f32::from(viewport.height) - height - 8.).max(8.));

	gpui::Bounds::new(
		gpui::point(gpui::px(x), gpui::px(y)),
		gpui::size(gpui::px(width), gpui::px(height)),
	)
}

pub(super) fn composer_capsule(native: bool) -> Stateful<Div> {
	gpui::div()
		.id("agent-composer")
		.debug_selector(|| "agent-composer".into())
		.occlude()
		.relative()
		.w_full()
		.max_w(gpui::px(CONVERSATION_WIDTH))
		.min_w_0()
		.min_h(gpui::px(COMPOSER_MIN_HEIGHT))
		.p(gpui::px(CONTROL_MARGIN))
		.rounded(gpui::px(COMPOSER_RADIUS))
		.when(!native || Surface::InputBar.material() == Material::Thin, |d| {
			d.border_1().border_color(crate::ui_theme::rgb(LINE_STRONG).opacity(0.4))
		})
		// Native composition owns the surface. A second rounded fill creates a
		// second contour when its layout and the material resize at different times.
		.when(!native, |d| d.bg(crate::ui_theme::rgba(COMPOSER_MATERIAL)))
		.when(!native, |d| {
			d.shadow(vec![gpui::BoxShadow {
				inset: false,
				color: crate::ui_theme::rgba(0x0000001a).into(),
				offset: gpui::point(gpui::px(0.), gpui::px(4.)),
				blur_radius: gpui::px(16.),
				spread_radius: gpui::px(-5.),
			}])
		})
		.flex()
		.flex_col()
		.justify_end()
		.gap(gpui::px(CONTROL_GAP))
}

fn composer_hover_fill(send: bool) -> Rgba {
	if send {
		ui_theme::rgb(PRIMARY_FILL).blend(gpui::rgb(0xffffff).opacity(0.08))
	} else {
		crate::ui_theme::rgba(HOVER_FILL)
	}
}

fn save_clipboard_image(image: &Image) -> Result<std::path::PathBuf> {
	let home = env::var_os("HOME").ok_or_else(|| Error::other("Home directory unavailable"))?;
	let dir = std::path::PathBuf::from(home).join(".decodex/attachments");

	DirBuilder::new().recursive(true).mode(0o700).create(&dir)?;

	let ext = match image.format {
		ImageFormat::Png => "png",
		ImageFormat::Jpeg => "jpg",
		ImageFormat::Webp => "webp",
		ImageFormat::Gif => "gif",
		_ => return Err(Error::other("Paste a PNG, JPEG, WebP, or GIF image")),
	};
	let path = dir.join(format!("{}.{ext}", agent_surface::unique_command()));

	OpenOptions::new()
		.write(true)
		.create_new(true)
		.mode(0o600)
		.open(&path)?
		.write_all(&image.bytes)?;

	Ok(path)
}

fn context_ring(fraction: f32) -> impl IntoElement {
	let fill = crate::ui_theme::rgb(if fraction >= 0.9 {
		ERROR
	} else if fraction >= 0.7 {
		WARNING
	} else {
		INFO
	});

	gpui::canvas(
		|_, _, _| (),
		move |bounds, _, window, _| {
			for (portion, color) in [(1.0, crate::ui_theme::rgba(0xffffff24)), (fraction, fill)] {
				if portion <= 0.0 {
					continue;
				}

				let steps = (portion * 64.0).ceil() as usize;
				let mut path = PathBuilder::stroke(gpui::px(1.6));

				for step in 0..=steps {
					let angle = -FRAC_PI_2 + TAU * portion * step as f32 / steps as f32;
					let point = bounds.center()
						+ gpui::point(gpui::px(angle.cos() * 5.7), gpui::px(angle.sin() * 5.7));

					if step == 0 {
						path.move_to(point);
					} else {
						path.line_to(point);
					}
				}

				if let Ok(path) = path.build() {
					window.paint_path(path, color);
				}
			}
		},
	)
	.size(gpui::px(16.0))
}

#[cfg(test)]
mod tests {
	use std::{fs, thread};

	use gpui::AppContext as _;

	use crate::{
		shell::{
			agent_surface::{
				composer::{
					AgentActionDto, AgentDispatchStateDto, AgentSnapshotResult, AgentSurface,
					ConversationModel, ConversationReasoningEffort, EntityId, HistoryText,
				},
				native_timeline::Binding,
				speed::Source,
			},
			tests,
		},
		ui_theme,
	};
	use decodex_protocol::{
		AgentCapabilitiesResult, AgentModelDto, AgentServiceTierDto, AgentTimelineContent,
		AgentTimelineEntry, AssistantSpeedGrant, AssistantSpeedScope, AssistantSpeedTier,
		ServiceTier,
	};

	struct IsolatedComposer(gpui::Entity<AgentSurface>);
	impl gpui::Render for IsolatedComposer {
		fn render(
			&mut self,
			window: &mut gpui::Window,
			cx: &mut gpui::Context<Self>,
		) -> impl gpui::IntoElement {
			self.0.update(cx, |s, cx| s.render_composer_capsule(false, window, cx))
		}
	}

	fn model_catalog() -> AgentCapabilitiesResult {
		AgentCapabilitiesResult::Available {
			memory_enabled: None,
			models: vec![AgentModelDto {
				model: ConversationModel::new("custom").unwrap(),
				name: "Custom".into(),
				efforts: vec![ConversationReasoningEffort::High],
				default_effort: Some(ConversationReasoningEffort::High),
				supports_fast: false,
				service_tiers: vec![],
				default_service_tier: None,
				available_cyber_programs: None,
				specialty: None,
				supports_images: false,
				availability: None,
				upgrade: None,
			}],
		}
	}

	#[gpui::test]
	fn conversation_settings_open_below_the_header_button_and_keep_the_current_chat(
		cx: &mut gpui::TestAppContext,
	) {
		cx.update(crate::shell::bind_keys);

		let (shell, visual) = cx.add_window_view(|window, cx| {
			crate::shell::Shell::new(window, cx, crate::client_lifecycle::ConnectionView::Stopped)
		});
		let surface = shell.read_with(visual, |s, _| s.agent.clone());

		surface.update(visual, |s, cx| s.visual_workspace_fixture(cx));
		visual.update(crate::ui_frame::draw_frame);

		let selected = surface.read_with(visual, |s, _| s.selected.clone());
		let trigger = visual.debug_bounds("conversation-settings").expect("header settings button");

		visual.simulate_click(trigger.center(), Default::default());
		visual.run_until_parked();
		visual.update(crate::ui_frame::draw_frame);

		let panel = visual.debug_bounds("conversation-settings-popover").expect("settings panel");

		assert!(panel.top() >= trigger.bottom());

		surface.read_with(visual, |s, _| {
			assert_eq!(s.composer_menu, Some("agent-settings"));
			assert_eq!(s.selected, selected);
			assert!(!s.workspace.setup_expanded);
		});
		visual.simulate_click(trigger.center(), Default::default());

		assert!(surface.read_with(visual, |s, _| s.composer_menu.is_none()));
	}

	#[gpui::test]
	fn expanded_composer_menu_suppresses_its_trigger_tooltip(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		visual.simulate_resize(gpui::size(gpui::px(1_400.), gpui::px(1_000.)));
		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);
			cx.notify();
		});

		for open in [false, true, false] {
			surface.update(visual, |s, cx| {
				s.composer_menu = open.then_some("attachments");
				s.composer_menu_content = Some("attachments");

				cx.notify();
			});

			visual.update(crate::ui_frame::draw_frame);

			let trigger = visual.debug_bounds("composer-attach").expect("plus menu trigger");

			visual.simulate_mouse_move(
				gpui::point(gpui::px(2.), gpui::px(2.)),
				None,
				Default::default(),
			);
			visual.simulate_mouse_move(trigger.center(), None, Default::default());
			visual.executor().advance_clock(std::time::Duration::from_secs(1));
			visual.run_until_parked();
			visual.update(crate::ui_frame::draw_frame);

			assert_eq!(visual.debug_bounds("hover-hint-surface").is_some(), !open);
		}
	}

	#[gpui::test]
	fn plus_menu_rows_use_the_available_width_and_one_alignment(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		visual.simulate_resize(gpui::size(gpui::px(1_400.), gpui::px(1_000.)));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);

			let selected = s.selected.clone();

			if let Some(work) = s.snapshot.as_mut().and_then(|snapshot| {
				snapshot.work_items.iter_mut().find(|work| Some(&work.id) == selected.as_ref())
			}) {
				work.codex_thread_id = Some("test-thread".into());
			}

			s.composer_menu = Some("attachments");
			s.composer_menu_content = Some("attachments");

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_frame);
		visual.run_until_parked();
		visual.update(crate::ui_frame::draw_frame);

		let mut previous: Option<gpui::Bounds<gpui::Pixels>> = None;

		for id in [
			"composer-attachment-item",
			"composer-skill-item",
			"composer-task-reference-item",
			"composer-conversation-details-item",
			"composer-manage-assistant-speed",
			"composer-delivery",
		] {
			let row = visual.debug_bounds(id).unwrap();

			assert!(f32::from(row.size.width) >= 200., "{id} cannot inherit an icon button width");
			assert_eq!(row.size.height, gpui::px(crate::ui_theme::CONTROL_SIZE));

			if let Some(previous) = previous {
				assert_eq!(row.left(), previous.left());
				assert_eq!(row.right(), previous.right());
				assert!(row.top() >= previous.bottom());
			}

			previous = Some(row);
		}
		for removed in [
			"composer-audio-item",
			"composer-task-sample-item",
			"composer-task-suggest-item",
			"composer-agent-settings",
		] {
			assert!(visual.debug_bounds(removed).is_none());
		}

		let steer = surface.read_with(visual, |s, _| s.steer);
		let delivery = visual.debug_bounds("composer-delivery").unwrap();

		visual.simulate_click(delivery.center(), Default::default());
		visual.run_until_parked();

		assert_ne!(surface.read_with(visual, |s, _| s.steer), steer);

		let details = visual.debug_bounds("composer-conversation-details-item").unwrap();

		visual.simulate_click(details.center(), Default::default());
		visual.update(crate::ui_frame::draw_frame);
		visual.run_until_parked();
		visual.update(crate::ui_frame::draw_frame);

		assert!(visual.debug_bounds("work-inspection-scroll").is_some());
		assert!(visual.debug_bounds("recap-toggle").is_some());
	}

	#[gpui::test]
	fn conversation_details_take_focus_from_the_menu_host_and_escape_to_the_workspace(
		cx: &mut gpui::TestAppContext,
	) {
		struct Menu(gpui::Entity<AgentSurface>);

		impl gpui::Render for Menu {
			fn render(
				&mut self,
				_: &mut gpui::Window,
				cx: &mut gpui::Context<Self>,
			) -> impl gpui::IntoElement {
				self.0.update(cx, |s, cx| s.attachment_options(cx))
			}
		}

		let mut menu_cx = cx.clone();
		let (shell, main) = tests::open_shell(cx);
		let surface = shell.read_with(main, |s, _| s.agent.clone());

		surface.update(main, |s, cx| s.visual_workspace_fixture(cx));
		main.simulate_resize(gpui::size(gpui::px(1_400.), gpui::px(1_000.)));
		main.update(crate::ui_frame::draw_frame);

		let (_, menu) = menu_cx.add_window_view(|_, _| Menu(surface.clone()));

		menu.update(|window, _| window.activate_window());
		menu.run_until_parked();
		menu.update(crate::ui_frame::draw_frame);
		menu.update(|window, cx| assert_eq!(cx.active_window(), Some(window.window_handle())));

		let option = menu.debug_bounds("composer-conversation-details-item").unwrap();

		menu.simulate_click(option.center(), Default::default());
		main.update(crate::ui_frame::draw_frame);
		main.run_until_parked();
		main.update(crate::ui_frame::draw_frame);

		assert!(main.debug_bounds("work-inspection-scroll").is_some());

		main.update(|window, cx| {
			assert_eq!(cx.active_window(), Some(window.window_handle()));
		});
		main.simulate_keystrokes("escape");
		main.update(|window, cx| {
			assert!(!surface.read(cx).workspace.details_visible);
			assert!(shell.read(cx).root_focus.is_focused(window));
		});
	}

	#[gpui::test]
	fn graph_and_inspector_keep_native_glass_and_the_current_draft(cx: &mut gpui::TestAppContext) {
		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, cx| {
			s.visual_workspace_fixture(cx);
			s.composer.update(cx, |input, cx| input.set_content("Keep this draft", cx));

			assert!(s.native_composer_requested(true, true));

			s.resources = Some((
				s.selected.clone().unwrap(),
				Some(decodex_protocol::AgentResourcesResult::Unavailable),
			));
			s.workspace.details_visible = true;

			assert!(s.native_composer_requested(true, true));

			s.workspace.details_visible = false;

			assert!(s.native_composer_requested(true, true));

			s.workspace.graph_visible = true;
			s.workspace.graph_expanded = true;

			assert!(s.graph_has_composer());
			assert!(s.native_composer_requested(true, true));

			s.workspace.details_visible = true;

			assert!(s.native_composer_requested(true, true));
			assert!(!s.native_composer_requested(false, true));
			assert!(!s.native_composer_requested(true, false));

			crate::ui_theme::material::Surface::InputBar
				.select(crate::ui_theme::material::Material::Thin, cx);

			assert!(s.native_composer_requested(true, true));
			assert_eq!(s.composer.read(cx).content(), "Keep this draft");

			crate::ui_theme::material::Surface::InputBar
				.select(crate::ui_theme::material::Material::LiquidGlass, cx);

			assert!(s.native_composer_requested(true, true));
		});
	}

	#[gpui::test]
	fn archived_and_locked_states_keep_the_standard_input_bar(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);

			let snapshot = s.snapshot.as_mut().unwrap();

			snapshot.pending_events.clear();

			snapshot
				.work_items
				.iter_mut()
				.find(|work| work.id == "agent")
				.unwrap()
				.codex_thread_id = Some("test-thread".into());

			s.composer.update(cx, |input, cx| input.set_content("", cx));
			cx.notify();
		});

		visual.simulate_resize(gpui::size(gpui::px(1_180.), gpui::px(900.)));
		visual.update(crate::ui_frame::draw_frame);

		let ready = visual.debug_bounds("agent-composer").expect("ready input bar");

		for archived in [true, false] {
			surface.update(visual, |s, cx| {
				let snapshot = s.snapshot.as_mut().unwrap();

				snapshot.archived_work_ids.clear();

				if archived {
					snapshot.archived_work_ids.insert("agent".into());
				} else {
					snapshot.pending_events.push(decodex_protocol::AgentPendingEventDto {
						id: 99,
						source_event_id: "writer-lock".into(),
						work_item_id: "agent".into(),
						event_kind: "thread_in_use_needs_attention".into(),
						created_at_micros: 1,
						delivery_claimed: false,
					});
				}

				assert!(s.composer_unavailable_reason().is_some());
				assert!(s.native_composer_requested(true, true));

				cx.notify();
			});

			visual.update(crate::ui_frame::draw_frame);

			thread::sleep(std::time::Duration::from_millis(220));

			visual.update(crate::ui_frame::draw_frame);

			let blocked = visual.debug_bounds("agent-composer").expect("disabled input bar");

			assert_eq!(blocked.size, ready.size, "read-only state uses the normal input geometry");
			assert_eq!(blocked.bottom(), ready.bottom());
			assert!(visual.debug_bounds("composer-blocked").is_some());
			assert!(visual.debug_bounds("composer-editor-area").is_none());
			assert!(surface.read_with(visual, |s, _| s.graph_has_composer()));
		}
	}

	#[test]
	fn native_menu_fits_above_the_trigger_without_covering_it() {
		let viewport = gpui::size(gpui::px(900.), gpui::px(720.));

		for x in [100., 850.] {
			let trigger = gpui::Bounds::new(
				gpui::point(gpui::px(x), gpui::px(650.)),
				gpui::size(gpui::px(120.), gpui::px(28.)),
			);
			let menu = super::composer_menu_bounds(
				trigger,
				240.,
				super::composer_menu_width(Some("model")),
				viewport,
				false,
			);

			assert_eq!(trigger.top() - menu.bottom(), gpui::px(crate::ui_theme::POPOVER_GAP));
			assert!(menu.left() >= gpui::px(8.));
			assert!(menu.right() <= viewport.width - gpui::px(8.));
		}
	}

	#[gpui::test]
	fn model_menu_stays_near_its_button_in_a_tall_composer(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		visual.simulate_resize(gpui::size(gpui::px(1_400.), gpui::px(1_000.)));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);

			s.capabilities.value = Some(model_catalog());

			s.composer.update(cx, |input, cx| input.set_content(&"Draft line\n".repeat(6), cx));

			s.composer_menu = Some("model");
			s.composer_menu_content = Some("model");

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);
		visual.update(|w, _| w.refresh());
		visual.update(crate::ui_frame::draw_current_frame);

		let trigger = visual.debug_bounds("composer-model").unwrap();
		let menu = visual.debug_bounds("popover-surface").unwrap();
		let composer = visual.debug_bounds("agent-composer").unwrap();
		let gap = f32::from(trigger.top() - menu.bottom());

		assert!((4. ..=16.).contains(&gap), "menu gap: {gap}");
		assert_eq!(menu.size.width, gpui::px(super::composer_menu_width(Some("model"))));
		assert!(menu.bottom() > composer.top() + gpui::px(50.));
	}

	fn composer_fit_fixture(s: &mut AgentSurface, cx: &mut gpui::Context<AgentSurface>) {
		s.visual_workspace_fixture(cx);
		s.visual_workspace_page("composer", cx);
		s.visual_conversation_cost("cost-estimated");
		s.model.update(cx, |input, cx| input.set_content("gpt-6-astra", cx));
		s.mark_model_intent(cx);
	}

	fn check_composer_buttons(visual: &mut gpui::VisualTestContext) -> gpui::Bounds<gpui::Pixels> {
		const BUTTONS: [&str; 5] = [
			"composer-attach",
			"composer-model",
			"composer-permissions",
			"composer-dictation",
			"composer-send",
		];

		let row = visual.debug_bounds("composer-action-row").unwrap();
		let capsule = visual.debug_bounds("agent-composer").unwrap();
		let editor = visual.debug_bounds("composer-editor-area").unwrap();
		let buttons = BUTTONS.map(|id| visual.debug_bounds(id).expect(id));

		for (index, button) in buttons.iter().enumerate() {
			assert_eq!(button.intersect(&row), *button, "{} is outside {row:?}", BUTTONS[index]);
			assert!(button.size.width >= gpui::px(ui_theme::CHROME_CONTROL_SIZE));
			assert!(buttons[..index].iter().all(|other| other.intersect(button).is_empty()));
		}

		let [attach, model, _, dictate, send] = buttons;

		assert_eq!(editor.bottom(), row.top());

		let leading_ink =
			attach.left() - capsule.left() + gpui::px((ui_theme::CHROME_CONTROL_SIZE - 10.) / 2.);

		assert_eq!(capsule.right() - send.right(), leading_ink);
		assert_eq!(capsule.bottom() - send.bottom(), leading_ink);
		assert_eq!(send.bottom(), row.bottom());

		if dictate.center().y == send.center().y {
			// The 18-point microphone mask paints about 9 points of ink.
			let gap =
				send.left() - dictate.right() + gpui::px((ui_theme::CHROME_CONTROL_SIZE - 9.) / 2.);

			assert!((gap - leading_ink).abs() <= gpui::px(1.));
		}

		model
	}

	#[gpui::test]
	fn narrow_sidebar_keeps_every_composer_button_inside_the_input(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, composer_fit_fixture);

		for width in [1_400., ui_theme::MAIN_WINDOW_MIN_WIDTH, 1_400.] {
			visual.simulate_resize(gpui::size(gpui::px(width), gpui::px(1_000.)));
			visual.update(crate::ui_frame::draw_current_frame);

			check_composer_buttons(visual);

			if width == ui_theme::MAIN_WINDOW_MIN_WIDTH {
				assert!(surface.read_with(visual, |s, _| s.workspace.sidebar_visible));

				thread::sleep(ui_theme::MOTION_PANEL + std::time::Duration::from_millis(40));

				visual.update(crate::ui_frame::draw_current_frame);

				let model = check_composer_buttons(visual);

				visual.simulate_click(model.center(), Default::default());
				surface.update(visual, |s, cx| {
					assert_eq!(s.composer_menu, Some("model"));

					s.dismiss_composer_menu(cx);
				});
			} else {
				assert!(visual.debug_bounds("composer-usage-line").is_some());
			}
		}
	}

	#[gpui::test]
	fn composer_releases_usage_then_model_text_before_wrapping_actions(
		cx: &mut gpui::TestAppContext,
	) {
		let (_, visual) = cx.add_window_view(|_, cx| {
			IsolatedComposer(cx.new(|cx| {
				let mut surface = AgentSurface::new(cx);

				composer_fit_fixture(&mut surface, cx);

				surface
			}))
		});

		for (width, usage, icon, wraps) in [
			(500., true, false, false),
			(300., false, false, false),
			(170., false, true, false),
			(95., false, true, true),
			(500., true, false, false),
		] {
			visual.simulate_resize(gpui::size(gpui::px(width), gpui::px(620.)));
			visual.update(crate::ui_frame::draw_current_frame);

			let model = check_composer_buttons(visual);
			let primary = visual.debug_bounds("composer-send").unwrap();

			assert_eq!(
				visual.debug_bounds("composer-usage-line").is_some(),
				usage,
				"width={width}"
			);
			assert_eq!(visual.debug_bounds("composer-model-icon").is_some(), icon, "width={width}");
			assert_eq!(model.bottom() <= primary.top(), wraps, "width={width}");
		}
	}

	#[gpui::test]
	fn composer_primary_keeps_its_position_from_live_to_send(cx: &mut gpui::TestAppContext) {
		let (isolated, visual) = cx.add_window_view(|_, cx| {
			IsolatedComposer(cx.new(|cx| {
				let mut surface = AgentSurface::new(cx);

				composer_fit_fixture(&mut surface, cx);

				surface
			}))
		});
		let surface = isolated.read_with(visual, |view, _| view.0.clone());

		for width in [500., 170.] {
			visual.simulate_resize(gpui::size(gpui::px(width), gpui::px(620.)));

			let mut live = None;

			for draft in ["", "Draft"] {
				surface.update(visual, |surface, cx| {
					surface.composer.update(cx, |input, cx| input.set_content(draft, cx));
					cx.notify();
				});
				visual.update(crate::ui_frame::draw_current_frame);

				check_composer_buttons(visual);

				let primary = visual.debug_bounds("composer-send").unwrap();

				if let Some(previous) = live {
					assert_eq!(previous, primary);
				} else {
					live = Some(primary);
				}
			}
		}
	}

	#[gpui::test]
	fn model_menu_speed_respects_message_choice_lock_and_supported_scope(
		cx: &mut gpui::TestAppContext,
	) {
		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, cx| {
			s.visual_workspace_fixture(cx);

			s.selected = Some("agent".into());
			s.composer_manager = Some("agent".into());
			s.draft_profiles.execution.change("agent".into(), |choice| {
				choice.model = Some(ConversationModel::new("custom").unwrap());
			});

			let AgentCapabilitiesResult::Available { mut models, memory_enabled } = model_catalog()
			else {
				unreachable!()
			};
			let fast = AgentServiceTierDto {
				id: ServiceTier::priority(),
				name: "Fast".into(),
				description: String::new(),
			};

			models[0].service_tiers.push(fast);

			s.capabilities.value =
				Some(AgentCapabilitiesResult::Available { models, memory_enabled });

			let snapshot = s.snapshot.as_mut().unwrap();

			snapshot.agents = serde_json::from_value(serde_json::json!([
				{"id":"agent","name":"Agent","assistant":false}
			]))
			.unwrap();
			snapshot.assistant.speed_policy = Some(decodex_protocol::AssistantSpeedPolicy {
				grant: AssistantSpeedGrant {
					scope: AssistantSpeedScope::Agent { agent_id: "agent".into() },
					maximum: AssistantSpeedTier::Fast,
				},
				grant_revision: "fixture".into(),
				tier: Some(AssistantSpeedTier::Fast),
				previous_tier: None,
			});

			let speed = s.composer_turn_speed(cx).unwrap();

			assert_eq!(speed.source, Source::Assistant);
			assert_eq!(speed.selection.effective, ServiceTier::priority());
			assert!(s.composer_execution_defaults(cx).service_tier.is_none());

			s.draft_profiles.execution.change("agent".into(), |choice| {
				choice.service_tier = Some(ServiceTier::standard());
			});

			let speed = s.composer_turn_speed(cx).unwrap();

			assert_eq!(speed.source, Source::Message);
			assert_eq!(speed.selection.effective, ServiceTier::standard());

			s.draft_profiles.execution.change("agent".into(), |choice| {
				choice.service_tier = None;
			});

			s.snapshot.as_mut().unwrap().assistant.manual_speed_agents.push("agent".into());

			assert_eq!(s.composer_turn_speed(cx).unwrap().source, Source::Default);

			let assistant = &mut s.snapshot.as_mut().unwrap().assistant;

			assistant.manual_speed_agents.clear();

			assistant.speed_policy.as_mut().unwrap().grant.scope =
				AssistantSpeedScope::Agent { agent_id: "outside".into() };

			assert_eq!(s.composer_turn_speed(cx).unwrap().source, Source::Default);

			s.snapshot.as_mut().unwrap().assistant.speed_policy.as_mut().unwrap().grant.scope =
				AssistantSpeedScope::All;
			s.capabilities.value = Some(model_catalog());

			assert_eq!(s.composer_turn_speed(cx).unwrap().source, Source::Default);
		});
	}

	#[gpui::test]
	fn permission_icon_keeps_toolbar_compact_and_speed_in_model_menu(
		cx: &mut gpui::TestAppContext,
	) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);
			s.new_work_conversation(cx);

			s.capabilities.value = Some(model_catalog());

			s.select_composer_option("model", "custom", cx);
		});

		for width in [1_180., 1_400.] {
			visual.simulate_resize(gpui::size(gpui::px(width), gpui::px(1_000.)));
			visual.update(crate::ui_frame::draw_current_frame);

			let model = visual.debug_bounds("composer-model").unwrap();
			let permissions = visual.debug_bounds("composer-permissions").unwrap();

			assert_eq!(permissions.size.width, gpui::px(ui_theme::CHROME_CONTROL_SIZE));
			assert!(visual.debug_bounds("composer-speed").is_none());

			let attach = visual.debug_bounds("composer-attach").unwrap();

			assert_eq!(model.left() - attach.right(), gpui::px(ui_theme::CONTROL_GAP));
			assert_eq!(permissions.left() - model.right(), gpui::px(ui_theme::CONTROL_GAP));

			let dictate = visual.debug_bounds("composer-dictation").unwrap();

			assert_eq!(
				visual.debug_bounds("composer-send").unwrap().left() - dictate.right(),
				gpui::px(2. * ui_theme::CONTROL_GAP)
			);
		}

		surface.update(visual, |s, cx| s.toggle_composer_menu("model", cx));
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("tier-default").is_some());
		assert!(visual.debug_bounds("tier-priority").is_some());
		assert!(visual.debug_bounds("tier-ultrafast").is_some());

		let picker = visual.debug_bounds("service-tier-picker").unwrap();
		let source = visual.debug_bounds("model-speed-source").unwrap();
		let reasoning = visual.debug_bounds("reasoning-configured").unwrap();

		assert_eq!(source.size.height, reasoning.size.height);
		assert_eq!(picker.left(), source.left() + gpui::px(ui_theme::POPOVER_PADDING));
		assert_eq!(picker.left(), reasoning.left());
		assert!(picker.right() <= source.right());
	}

	#[gpui::test]
	fn model_picker_opens_only_with_models_and_never_starts_a_read(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);

			s.capabilities.task = Some(gpui::Task::ready(()));

			s.toggle_composer_menu("model", cx);

			assert!(s.composer_menu.is_none());
			assert_eq!(s.composer_model_label(cx), "-");

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		let trigger = visual.debug_bounds("composer-model").unwrap();

		visual.simulate_click(trigger.center(), Default::default());
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("model-options").is_none());
		assert!(visual.debug_bounds("popover-surface").is_none());

		surface.update(visual, |s, cx| {
			assert!(s.composer_menu.is_none());

			s.capabilities.task = None;

			for catalog in [
				AgentCapabilitiesResult::Unavailable,
				AgentCapabilitiesResult::Available { models: vec![], memory_enabled: None },
			] {
				s.capabilities.value = Some(catalog);

				s.toggle_composer_menu("model", cx);

				assert!(s.composer_menu.is_none());
				assert_eq!(s.composer_model_label(cx), "-");
				assert!(s.composer_options(cx).is_none());
			}

			s.capabilities.value = Some(model_catalog());

			s.model.update(cx, |input, cx| input.set_content("custom", cx));

			let generation = s.capabilities.generation;

			s.toggle_composer_menu("model", cx);

			assert_eq!(s.composer_menu, Some("model"));
			assert!(s.capabilities.task.is_none());
			assert_eq!(s.capabilities.generation, generation);

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("model-options").is_some());

		surface.update(visual, |s, cx| {
			s.capabilities.value = None;

			assert!(s.composer_options(cx).is_none(), "stale content must not be retained");

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("popover-surface").is_none());
	}

	#[gpui::test]
	fn native_and_main_composers_keep_the_same_geometry(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		visual.simulate_resize(gpui::size(gpui::px(1_400.), gpui::px(1_200.)));
		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);
			cx.notify();
		});
		visual.update(crate::ui_frame::draw_current_frame);

		let main = visual.debug_bounds("agent-composer").unwrap();
		let main_send = visual.debug_bounds("composer-send").unwrap();

		surface.update(visual, |s, cx| {
			s.native_agents.selected = Some(("agent".into(), "child".into()));
			s.native_agents.connection =
				crate::shell::agent_surface::native_agents::NativeConnection::Ready;

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		let native = visual.debug_bounds("agent-composer").unwrap();
		let native_send = visual.debug_bounds("composer-send").unwrap();

		assert_eq!(main.size, native.size);
		assert_eq!(main.right() - main_send.right(), native.right() - native_send.right());
		assert_eq!(main.bottom() - main_send.bottom(), native.bottom() - native_send.bottom());
	}

	#[gpui::test]
	fn attachment_picker_keeps_the_opening_draft_owner(cx: &mut gpui::TestAppContext) {
		let directory = tempfile::tempdir().unwrap();
		let file = directory.path().join("reference.txt");

		fs::write(&file, "Fixture reference").unwrap();

		for change in ["none", "edit", "selection", "manager", "profile", "cancel"] {
			let surface = cx.new(AgentSurface::new);

			surface.update(cx, |s, cx| {
				s.visual_workspace_fixture(cx);

				s.snapshot
					.as_mut()
					.unwrap()
					.work_items
					.iter_mut()
					.find(|work| work.id == "release")
					.unwrap()
					.kind = decodex_protocol::AgentWorkKindDto::Manager;

				s.open_page("agent", cx);
				s.composer.update(cx, |input, cx| input.set_content("Opening draft", cx));
				s.pick_attachments(cx);
			});

			assert!(cx.did_prompt_for_paths());

			surface.update(cx, |s, cx| match change {
				"edit" => s.composer.update(cx, |input, cx| input.set_content("Later edit", cx)),
				"selection" => s.open_page("verify", cx),
				"manager" => s.open_page("release", cx),
				"profile" => s.bind_profile(None, cx),
				_ => {},
			});
			cx.simulate_path_prompt_response(|options| {
				assert!(options.files && options.directories && options.multiple);

				(change != "cancel").then(|| vec![file.clone()])
			});
			cx.run_until_parked();
			surface.update(cx, |s, cx| {
				assert_eq!(
					s.attachments.len(),
					usize::from(matches!(change, "none" | "edit" | "selection")),
					"{change}"
				);
				assert_eq!(
					s.composer.read(cx).content(),
					match change {
						"edit" => "Later edit",
						"manager" => "",
						_ => "Opening draft",
					}
				);
				assert!(!s.sending);
			});
		}
	}

	#[gpui::test]
	fn composer_accepts_directory_references_without_image_conversion(
		cx: &mut gpui::TestAppContext,
	) {
		let directory = tempfile::tempdir().unwrap();
		let folder = directory.path().join("notes.png");

		fs::create_dir(&folder).unwrap();

		let file = directory.path().join("reference.txt");

		fs::write(&file, "Fixture reference").unwrap();

		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, cx| {
			s.attach_paths(vec![folder.clone(), file.clone(), folder.clone()], cx);

			assert_eq!(s.attachments.len(), 2);
			assert!(!s.attachments.iter().any(|attachment| attachment.image));
			assert_eq!(
				s.attachments[0].path.as_str(),
				folder.canonicalize().unwrap().to_str().unwrap()
			);
		});
	}

	#[gpui::test]
	fn native_completion_stops_response_ui_before_the_snapshot_catches_up(
		cx: &mut gpui::TestAppContext,
	) {
		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, cx| {
			s.visual_workspace_fixture(cx);
			s.composer.update(cx, |input, cx| input.clear(cx));

			let work = s
				.snapshot
				.as_mut()
				.unwrap()
				.work_items
				.iter_mut()
				.find(|w| w.id == "agent")
				.unwrap();

			work.codex_thread_id = Some("thread".into());
			work.active_turn_id = Some("turn".into());
			work.dispatch_state = AgentDispatchStateDto::Running;

			let work = work.clone();

			s.timeline.native.binding = Some(Binding {
				work: work.id.clone(),
				thread: "thread".into(),
				account: "account".into(),
			});

			assert!(s.response_in_progress(&work));
			assert!(s.stop_button(cx));

			for status in ["completed", "interrupted", "failed"] {
				s.timeline.native.entries = vec![AgentTimelineEntry {
					position: 1,
					content: AgentTimelineContent::TurnBoundary {
						started_at_micros: None,
						turn_id: "turn".into(),
						completed: true,
						status: Some(status.into()),
						duration_ms: None,
						timing: None,
						usage_summary: None,
						usage: None,
						error: None,
					},
				}];

				assert!(!s.response_in_progress(&work));
				assert!(s.running_turn().is_none());
				assert!(!s.stop_button(cx));
			}

			let mut newer = work.clone();

			newer.active_turn_id = Some("next-turn".into());

			assert!(s.response_in_progress(&newer), "an old completion must not stop new work");

			s.timeline.native.binding.as_mut().unwrap().thread = "other-thread".into();

			assert!(s.response_in_progress(&work), "completion belongs to its exact conversation");
		});
	}

	#[gpui::test]
	fn delivered_messages_do_not_keep_the_composer_waiting_after_stop(
		cx: &mut gpui::TestAppContext,
	) {
		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, cx| {
			s.visual_workspace_fixture(cx);
			s.composer.update(cx, |input, cx| input.clear(cx));
			s.snapshot.as_mut().unwrap().pending_events.push(
				decodex_protocol::AgentPendingEventDto {
					id: 99,
					source_event_id: "test".into(),
					work_item_id: "agent".into(),
					event_kind: "user_message".into(),
					created_at_micros: 1,
					delivery_claimed: true,
				},
			);

			s.feedback = crate::ui_feedback::Feedback::neutral("Message saved. Waiting for agent…");

			s.apply_result(Ok(AgentSnapshotResult::Available(s.snapshot.clone().unwrap())));

			assert!(!s.awaiting_start(cx));
			assert!(!s.stop_button(cx));

			s.snapshot.as_mut().unwrap().pending_events.last_mut().unwrap().delivery_claimed =
				false;

			assert!(s.awaiting_start(cx), "undelivered input still waits for its turn");
		});
	}

	#[gpui::test]
	fn cancellation_is_separate_from_send_and_clears_when_the_turn_ends(
		cx: &mut gpui::TestAppContext,
	) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);
			s.composer.update(cx, |input, cx| input.set_content("Keep this draft", cx));

			s.interrupting = Some(("agent".into(), "cancelled-turn".into()));

			assert!(s.stop_button(cx));
			assert!(!s.sending);
			assert!(!s.awaiting_start(cx));

			s.apply_result(Ok(AgentSnapshotResult::Available(s.snapshot.clone().unwrap())));

			assert!(s.interrupting.is_none());
			assert!(!s.uncertain);
			assert_eq!(s.composer.read(cx).content(), "Keep this draft");
			assert!(s.status_notice().is_none());
		});
	}

	#[gpui::test]
	fn model_selection_uses_native_default_and_capabilities(cx: &mut gpui::TestAppContext) {
		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, cx| {
			s.capabilities.value = Some(decodex_protocol::AgentCapabilitiesResult::Available {
				models: vec![decodex_protocol::AgentModelDto {
					model: ConversationModel::new("custom-model").unwrap(),
					name: "Custom".into(),
					efforts: vec![
						ConversationReasoningEffort::Low,
						ConversationReasoningEffort::Medium,
					],
					default_effort: Some(ConversationReasoningEffort::Medium),
					supports_fast: false,
					service_tiers: vec![],
					default_service_tier: None,
					available_cyber_programs: None,
					specialty: None,
					supports_images: false,
					availability: None,
					upgrade: None,
				}],
				memory_enabled: Some(true),
			});
			s.composer_menu = Some("model");
			s.effort = ConversationReasoningEffort::Ultra;
			s.service_tier = Some(decodex_protocol::ServiceTier::priority());

			s.select_composer_option("model", "custom-model", cx);

			assert_eq!(s.composer_model_label(cx), "Custom");
			assert_eq!(s.composer_model_value(cx).as_deref(), Some("custom-model"));

			if let Some(decodex_protocol::AgentCapabilitiesResult::Available { models, .. }) =
				&mut s.capabilities.value
			{
				models[0].name = "Renamed catalog label".into();
			}

			assert_eq!(s.composer_model_label(cx), "Renamed catalog label");
			assert_eq!(s.composer_model_value(cx).as_deref(), Some("custom-model"));
			assert_eq!(s.effort, ConversationReasoningEffort::Medium);
			assert_eq!(
				s.service_tier.as_ref().unwrap().as_str(),
				"priority",
				"model selection keeps the requested speed"
			);

			let speed = s.composer_speed(cx).unwrap();

			assert_eq!(speed.requested.as_str(), "priority");
			assert_eq!(speed.effective.as_str(), "default");
			assert_eq!(s.model_efforts(cx).len(), 2);

			s.select_composer_option("effort", "low", cx);
			s.select_composer_option("model", "custom-model", cx);

			assert_eq!(s.effort, ConversationReasoningEffort::Low);
			assert_eq!(s.composer_menu, Some("model"));

			if let Some(decodex_protocol::AgentCapabilitiesResult::Available { models, .. }) =
				&mut s.capabilities.value
			{
				let mut other = models[0].clone();

				other.model = ConversationModel::new("other-model").unwrap();

				models.push(other);
			}

			s.select_composer_option("model", "other-model", cx);

			assert_eq!(s.composer_model_label(cx), "Renamed catalog label");
			assert_eq!(s.composer_model_value(cx).as_deref(), Some("other-model"));

			s.capabilities.value = None;
			s.capabilities.task = Some(gpui::Task::ready(()));

			assert_eq!(s.composer_model_label(cx), "other-model");
			assert_eq!(s.composer_model_value(cx).as_deref(), Some("other-model"));

			s.capabilities.task = None;
			s.capabilities.value = Some(decodex_protocol::AgentCapabilitiesResult::Unavailable);

			assert_eq!(s.composer_model_label(cx), "other-model");
		});
	}

	#[gpui::test]
	fn escape_requires_two_presses_for_the_same_current_turn(cx: &mut gpui::TestAppContext) {
		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, cx| {
			s.visual_workspace_fixture(cx);

			let work = s
				.snapshot
				.as_mut()
				.unwrap()
				.work_items
				.iter_mut()
				.find(|w| w.id == "agent")
				.unwrap();

			work.dispatch_state = AgentDispatchStateDto::Running;
			work.active_turn_id = Some("turn".into());

			s.feedback.clear();

			s.workspace.details_visible = true;
			s.composer_menu = Some("model");

			s.escape_interrupt(cx);

			assert!(s.composer_menu.is_none());
			assert!(!s.escape_stop_armed());

			s.escape_interrupt(cx);

			assert!(s.escape_stop_armed());
			assert!(s.workspace.details_visible, "inspection must not intercept Escape");
			assert!(s.feedback.is_empty(), "first Escape must not dispatch an interrupt");

			s.escape_stop.as_mut().unwrap().2 -= std::time::Duration::from_secs(3);

			s.escape_interrupt(cx);

			assert!(s.feedback.is_empty(), "expired confirmation must only rearm");

			s.escape_stop.as_mut().unwrap().1 = "old-turn".into();

			s.escape_interrupt(cx);

			assert!(s.feedback.is_empty(), "confirmation must not cross turn identities");

			s.escape_interrupt(cx);

			assert!(!s.escape_stop_armed());
			assert_eq!(
				s.feedback.message, "No service profile is configured.",
				"second Escape reaches the native interrupt path"
			);
		});
	}

	#[gpui::test]
	fn accepted_message_does_not_flash_the_live_voice_control(cx: &mut gpui::TestAppContext) {
		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, cx| {
			s.visual_workspace_fixture(cx);
			s.composer.update(cx, |input, cx| input.clear(cx));

			s.sending = true;

			assert!(s.awaiting_start(cx));

			s.sending = false;
			s.feedback = crate::ui_feedback::Feedback::neutral("Message saved. Waiting for agent…");

			assert!(s.awaiting_start(cx));

			s.feedback.clear();

			let work = s
				.snapshot
				.as_mut()
				.unwrap()
				.work_items
				.iter_mut()
				.find(|w| w.id == "agent")
				.unwrap();

			work.dispatch_state = AgentDispatchStateDto::Dispatching;

			assert!(s.awaiting_start(cx));

			let work = s
				.snapshot
				.as_mut()
				.unwrap()
				.work_items
				.iter_mut()
				.find(|w| w.id == "agent")
				.unwrap();

			work.dispatch_state = AgentDispatchStateDto::Running;
			work.active_turn_id = Some("turn".into());

			assert!(!s.awaiting_start(cx));
			assert!(s.stop_button(cx));
		});
	}

	#[gpui::test]
	fn delivery_mode_and_stop_follow_the_selected_turn(cx: &mut gpui::TestAppContext) {
		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, cx| {
			s.visual_workspace_fixture(cx);

			let work = s
				.snapshot
				.as_mut()
				.unwrap()
				.work_items
				.iter_mut()
				.find(|w| w.id == "agent")
				.unwrap();

			work.dispatch_state = AgentDispatchStateDto::Running;
			work.active_turn_id = Some("exact-turn".into());

			let action = |s: &AgentSurface| {
				s.configured_send(
					EntityId::new("agent").unwrap(),
					HistoryText::new("Supplement").unwrap(),
					vec![],
				)
			};

			assert!(
				matches!(action(s),AgentActionDto::Steer {turn_id,..} if turn_id.as_str()=="exact-turn")
			);

			s.composer.update(cx, |i, cx| i.clear(cx));

			assert!(s.stop_button(cx));

			s.uncertain = true;

			s.interrupt_current(cx);

			assert_eq!(s.feedback.message, "No service profile is configured.");

			s.uncertain = false;

			s.composer.update(cx, |i, cx| i.set_content("Supplement", cx));

			assert!(!s.stop_button(cx));

			s.sending = true;

			assert!(!s.awaiting_start(cx), "steering does not restart the current turn");
			assert!(!s.stop_button(cx), "keep the send glyph while the supplement is submitted");

			s.sending = false;
			s.steer = false;

			assert!(matches!(action(s), AgentActionDto::SendConfigured { .. }));

			s.steer = true;

			let work = s
				.snapshot
				.as_mut()
				.unwrap()
				.work_items
				.iter_mut()
				.find(|w| w.id == "agent")
				.unwrap();

			work.dispatch_state = AgentDispatchStateDto::Idle;
			work.active_turn_id = None;

			assert!(matches!(action(s), AgentActionDto::SendConfigured { .. }));
			assert!(!s.stop_button(cx));
		});
	}
}
