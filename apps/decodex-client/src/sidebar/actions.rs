//! Send actions against the identity the user saw, including after a confirmation.
use std::rc::Rc;

use nsh_core::prelude::{
	self, AccessibilityRole, Accessible as _, Cursor, Element as _, FluentBuilder as _,
	Interactive as _, Memo, ParentElement as _, Styled as _, View,
};

use crate::sidebar::{
	self, Browser, Chat, Group, LABEL_INSET, Origin, ROW, RowActions, Sidebar, model, rail,
	settings,
};
use decodex_protocol::{
	AgentActionDto, AgentClient, AgentCommandResponse, EntityId, IdempotencyKey, ProjectDto,
	WireText,
};

impl Sidebar {
	pub(super) fn project_actions(self, p: &ProjectDto) -> View {
		let id = p.id.clone();
		let name = p.name.clone();
		let chat = p.id.clone();

		sidebar::controls()
			.child(button(
				format!("Delete project ({name})"),
				"trash",
				crate::settings::muted(),
				move || {
					let Ok(project_id) = EntityId::new(id.clone()) else { return };
					let title = format!("Delete project “{name}”?");

					self.owner.run(|| {
						prelude::spawn(async move {
							if confirm(title, "Chats, work and files are kept.", "Delete project")
								.await
							{
								self.client.action(AgentActionDto::DeleteProject { project_id });
							}
						})
					});
				},
			))
			.child(button(
				format!("New chat in {}", p.name),
				"plus",
				crate::settings::muted(),
				move || {
					self.projects.update(|set| {
						set.insert(chat.clone());
					});
					self.owner.run(|| self.client.new_chat(Some(chat.clone())));
				},
			))
	}

	// The pin catalog is shared with Codex. A write is always followed by a read,
	// including when a transport failure leaves its outcome unknown.
	pub(super) fn pins(self, change: Option<AgentActionDto>) {
		let Some(source) = self.source.get_untracked() else { return };

		if self.saving_pin.get_untracked() {
			return;
		}

		self.saving_pin.set(true);

		let profile = source.0.clone();

		self.owner.run(|| {
			prelude::spawn(async move {
				let result = crate::background(async move {
					let service = AgentClient::new(profile);
					let error = if let Some(action) = change {
						let key =
							IdempotencyKey::new(crate::request_id()).expect("command identity");

						match service.execute(action, key).await {
							Ok(AgentCommandResponse::Accepted { .. }) => None,
							Ok(AgentCommandResponse::Rejected { .. }) =>
								Some("Codex rejected the pin change."),
							_ => Some(
								"The pin change could not be confirmed. Check Pinned before retrying.",
							),
						}
					} else {
						None
					};

					(service.pinned_threads().await, error)
				})
				.await;

				if self.source.get_untracked().as_ref() != Some(&source) {
					return;
				}

				self.saving_pin.set(false);

				let rows = match result {
					Ok((rows, warning)) => {
						if let Some(error) = warning {
							self.client.error(error.into());
						}

						rows.map(Rc::new)
							.map_err(|_| "Could not read Pinned. Reopen it to retry.".into())
					},
					Err(e) => Err(e),
				};

				self.pinned.set(Some(rows));
			})
		});
	}

	pub(super) fn pin_control(self, thread: &str, title: &str) -> Option<View> {
		let thread_id = EntityId::new(thread).ok()?;
		let Some(Ok(rows)) = self.pinned.get() else {
			return Some(disabled_action(
				format!("Pin {title}"),
				"navigation-pin",
				"The pinned list is unavailable.",
			));
		};
		let pinned = rows.iter().any(|c| c.thread_id == thread);
		let (name, color) = if pinned {
			("Unpin", Group::Pinned.info().2)
		} else {
			("Pin", crate::settings::muted())
		};

		Some(button(format!("{name} {title}"), "navigation-pin", color, move || {
			self.pins(Some(AgentActionDto::SetThreadPinned {
				thread_id: thread_id.clone(),
				pinned: !pinned,
			}));
		}))
	}

	fn archive_button(self, title: &str, archive: AgentActionDto) -> View {
		button(format!("Archive {title}"), "archive", crate::settings::muted(), move || {
			self.owner.run(|| self.client.action(archive.clone()));
		})
	}

	pub(super) fn personal_archive(self, chat: &Chat) -> Option<View> {
		let work_id = EntityId::new(chat.id.clone()).ok()?;
		let thread_id = WireText::new(chat.thread.as_ref()?).ok()?;

		if !chat.idle {
			return Some(disabled_action(
				format!("Archive {}", chat.title),
				"archive",
				"Wait for the current turn to finish.",
			));
		}

		Some(self.archive_button(
			&chat.title,
			AgentActionDto::ArchiveConversation { work_id, thread_id },
		))
	}

	fn chat_actions(self, chat: &Chat) -> (u8, View) {
		let mut count = 0;
		let mut actions = sidebar::controls();

		if let Some(thread) = &chat.thread
			&& let Some(pin) = self.pin_control(thread, &chat.title)
		{
			count += 1;
			actions = actions.child(pin);
		}

		if !chat.idle {
			let reason = "Wait for the current turn to finish.";

			return (
				count + 2,
				actions
					.child(disabled_action(format!("Archive {}", chat.title), "archive", reason))
					.child(disabled_action(format!("Delete {}", chat.title), "trash", reason)),
			);
		}

		let Ok(work_id) = EntityId::new(chat.id.clone()) else { return (count, actions) };
		let (archive, delete) = if chat.external {
			(
				Some(AgentActionDto::ArchiveNativeThread { thread_id: work_id.clone() }),
				AgentActionDto::DeleteNativeThread { thread_id: work_id },
			)
		} else if let Some(thread) = &chat.thread {
			let Ok(thread_id) = WireText::new(thread.clone()) else { return (count, actions) };

			(
				Some(AgentActionDto::ArchiveConversation {
					work_id: work_id.clone(),
					thread_id: thread_id.clone(),
				}),
				AgentActionDto::DeleteConversation { work_id, thread_id },
			)
		} else {
			actions = actions.child(disabled_action(
				format!("Archive {}", chat.title),
				"archive",
				"This conversation has no messages to archive.",
			));
			count += 1;

			(None, AgentActionDto::DiscardEmptyWork { work_id })
		};

		if let Some(archive) = archive {
			count += 1;
			actions = actions.child(self.archive_button(&chat.title, archive));
		}

		let name = chat.title.clone();
		let message = if chat.thread.is_some() {
			"This permanently deletes the conversation and any subagents."
		} else {
			"This permanently deletes the draft."
		};

		(
			count + 1,
			actions.child(button(
				format!("Delete {name}"),
				"trash",
				crate::settings::muted(),
				move || {
					let delete = delete.clone();
					let title = format!("Delete “{name}”?");

					self.owner.run(|| {
						prelude::spawn(async move {
							if confirm(title, message, "Delete").await {
								self.client.action(delete);
							}
						})
					});
				},
			)),
		)
	}

	fn row_detail(self, chat: &Chat, draft: Memo<bool>, motion: RowActions) -> View {
		let timestamp = chat.updated;
		let request = chat.request_label();

		prelude::view()
			.absolute()
			.top_0()
			.right(prelude::px(LABEL_INSET))
			.w(|| prelude::px(settings::control_size(39.)))
			.h(|| prelude::px(settings::control_size(ROW)))
			.flex_row()
			.items_center()
			.justify_end()
			.opacity(move || 0.85_f32 * (1. - motion.progress.get()))
			.child(
				prelude::text(move || {
					if let Some(action) = request {
						action.into()
					} else if draft.get() {
						"Draft".into()
					} else {
						model::relative_time(timestamp, self.clock.get())
					}
				})
				.font_family(settings::font_family)
				.tabular_nums()
				.text_color(move || {
					prelude::rgb(if request.is_some() {
						settings::palette().status_warning
					} else if draft.get() {
						settings::accent()
					} else {
						crate::settings::muted()
					})
				})
				.text_size(prelude::px(10.5))
				.number_of_lines(1)
				.line_height(prelude::px(14.)),
			)
	}

	pub(super) fn chat(self, mut chat: Chat, group: Group, location: &str) -> View {
		let selected = !chat.external && self.selected(&chat.id);

		chat.unread = chat.unread && self.source.get().is_some();

		if chat.status == "Resolved" && self.receipts.result_ready(&chat.id) {
			chat.status = "Result ready";
		}

		let indicator = chat.indicator();
		let id = chat.id.clone();
		let preview = chat.external;
		let description = format!(
			"{} ({location})\n{}{}{}",
			chat.title,
			chat.status,
			if chat.unread { " (unread)" } else { "" },
			chat.assignment.as_ref().map_or(String::new(), |s| format!("\n{s}"))
		);
		let owner = chat.id.clone();
		let draft = prelude::computed(move || {
			!selected && !preview && self.client.parked.with(|d| d.chats.contains(&owner))
		});
		let name = description.clone();
		let key = if let Some(project) = &chat.project {
			format!("navigation-project-{project}-{}", chat.id)
		} else {
			format!("navigation-{}-{}", group.key(), chat.id)
		};
		let root = self
			.entry(selected, description.clone(), move || {
				if preview {
					self.client
						.browser
						.selection
						.set(Some(Browser::Preview(Origin::Native, id.clone())));
				} else {
					self.owner.run(|| {
						self.client.open(id.clone());

						if selected {
							self.receipts.reopen();
						}
					});
				}
			})
			.label(move || if draft.get() { format!("{name} (draft)") } else { name.clone() })
			.test_id(&key)
			.when(selected, |v| {
				v.element_ref(if group == Group::Pinned {
					&self.current_pin
				} else {
					&self.current
				})
			})
			.key(key)
			.tooltip(sidebar::tip(description));
		let reveal = self.reveal;
		let motion = RowActions::new(self.client.compact);
		let (count, buttons) = self.chat_actions(&chat);
		let detail = self.row_detail(&chat, draft, motion);
		let base = if chat.thread.is_some() { 39. + LABEL_INSET } else { 0. };
		let action_space = 4. + 24. * f32::from(count);
		let line = prelude::view()
			.flex_none()
			.w_full()
			.h(|| prelude::px(settings::control_size(ROW)))
			.flex_row()
			.items_center()
			.overflow_hidden()
			.pr(move || {
				let space = settings::control_size(base);

				prelude::px(space + (action_space - space) * motion.progress.get())
			})
			.child(self.title(group, &chat.title, Some(indicator), Some(motion), chat.title_slot))
			.children(rail::mark(indicator, reveal));
		let extra = if chat.assignment.is_some() { 17. } else { 0. };

		motion
			.track(root)
			.relative()
			.flex_col()
			.h(move || prelude::px(settings::control_size(ROW + extra * reveal.get())))
			.child(line)
			.when_some(chat.assignment, |v, detail| {
				v.child(
					sidebar::caption(detail)
						.text_size(prelude::px(11.))
						.w_full()
						.pl(prelude::px(rail::title_inset(group, false)))
						.pr(prelude::px(LABEL_INSET))
						.mt(prelude::px(-3.))
						.flex_none()
						.opacity(move || reveal.get()),
				)
			})
			.when(chat.thread.is_some(), |v| v.child(detail))
			.when(count > 0, |v| {
				v.child(
					motion
						.strip(count, buttons)
						.absolute()
						.top(|| prelude::px((settings::control_size(ROW) - 24.) / 2.))
						.right(prelude::px(1.)),
				)
			})
	}
}

pub(super) fn button(
	title: impl Into<String>,
	symbol: &'static str,
	color: u32,
	action: impl Fn() + 'static,
) -> View {
	let title = title.into();

	prelude::view()
		.role(AccessibilityRole::Button)
		.label(title.clone())
		.tooltip(sidebar::tip(title))
		.w(prelude::px(24.))
		.h(prelude::px(24.))
		.rounded(prelude::px(5.))
		.items_center()
		.justify_center()
		.cursor(Cursor::Pointer)
		.hover(|v| v.bg(sidebar::hover()))
		.focus_visible(|v| v.bg(sidebar::hover()))
		.child(crate::icon(symbol, 14., color))
		.on_press(action)
}

pub(super) async fn confirm(title: String, message: &'static str, action: &'static str) -> bool {
	nsh_base::alert_dialog()
		.title(title)
		.description(message)
		.close_on_escape(true)
		.cancel("cancel", "Cancel")
		.destructive("confirm", action)
		.show()
		.await
		.is_ok_and(|a| a.action.as_deref() == Some("confirm"))
}

fn disabled_action(title: String, symbol: &'static str, hint: &str) -> View {
	prelude::view()
		.role(AccessibilityRole::Button)
		.label(title)
		.disabled(true)
		.size(prelude::px(24.))
		.flex_none()
		.items_center()
		.justify_center()
		.opacity(0.35)
		.tooltip(sidebar::tip(hint))
		.child(crate::icon(symbol, 14., crate::settings::muted))
}
