//! Send actions against the identity the user saw, including after a confirmation.
use std::rc::Rc;

use decodex_protocol::{
	AgentActionDto as Action, AgentClient, AgentCommandResponse, EntityId, IdempotencyKey,
	ProjectDto, WireText,
};
use nsh_base::alert_dialog;
use nsh_core::prelude::{
	AccessibilityRole, Accessible, Cursor, Element, FluentBuilder, FontWeight, Interactive,
	ParentElement, Styled, View, px, rgb, spawn, text, view,
};

use super::{
	Browser, Chat, Group, Origin, Sidebar, caption, controls, hover, icon, label, model, muted,
	row, slot, tip, tone,
};

pub(super) fn button(
	title: impl Into<String>,
	symbol: &'static str,
	color: u32,
	action: impl Fn() + 'static,
) -> View {
	let title = title.into();
	view()
		.role(AccessibilityRole::Button)
		.label(title.clone())
		.tooltip(tip(title))
		.w(px(20.))
		.h(px(24.))
		.rounded(px(5.))
		.items_center()
		.justify_center()
		.cursor(Cursor::Pointer)
		.hover(|v| v.bg(hover()))
		.focus_visible(|v| v.bg(hover()))
		.child(icon(symbol, 14., color))
		.on_press(action)
}

pub(super) async fn confirm(title: String, message: &'static str, action: &'static str) -> bool {
	alert_dialog()
		.title(title)
		.description(message)
		.close_on_escape(true)
		.cancel("cancel", "Cancel")
		.destructive("confirm", action)
		.show()
		.await
		.is_ok_and(|a| a.action.as_deref() == Some("confirm"))
}

impl Sidebar {
	pub(super) fn project_actions(self, p: &ProjectDto) -> View {
		let id = p.id.clone();
		let name = p.name.clone();
		let chat = p.id.clone();
		controls()
			.child(button(format!("Delete project ({name})"), "trash", muted(), move || {
				let Ok(project_id) = EntityId::new(id.clone()) else { return };
				let title = format!("Delete project “{name}”?");
				self.owner.run(|| {
					spawn(async move {
						if confirm(title, "Chats, work and files are kept.", "Delete project").await
						{
							self.client.action(Action::DeleteProject { project_id });
						}
					})
				});
			}))
			.child(button(format!("New chat in {}", p.name), "plus", muted(), move || {
				self.projects.update(|set| {
					set.insert(chat.clone());
				});
				self.owner.run(|| self.client.new_chat(Some(chat.clone())));
			}))
	}

	// The pin catalog is shared with Codex. A write is always followed by a read,
	// including when a transport failure leaves its outcome unknown.
	pub(super) fn pins(self, change: Option<Action>) {
		let Some(source) = self.source.get_untracked() else { return };
		if self.saving_pin.get_untracked() {
			return;
		}
		self.saving_pin.set(true);
		let profile = source.0.clone();
		self.owner.run(|| {
			spawn(async move {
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
		let rows = self.pinned.get()?.ok()?;
		let thread_id = EntityId::new(thread).ok()?;
		let pinned = rows.iter().any(|c| c.thread_id == thread);
		let (name, color) =
			if pinned { ("Unpin", Group::Pinned.info().2) } else { ("Pin", muted()) };
		Some(button(format!("{name} {title}"), "navigation-pin", color, move || {
			self.pins(Some(Action::SetThreadPinned {
				thread_id: thread_id.clone(),
				pinned: !pinned,
			}));
		}))
	}

	fn chat_actions(self, chat: &Chat) -> View {
		let mut actions = controls();
		if let Some(thread) = &chat.thread
			&& let Some(pin) = self.pin_control(thread, &chat.title)
		{
			actions = actions.child(pin);
		}
		if !chat.idle
			|| self
				.client
				.snapshot
				.with(|s| s.as_ref().and_then(|s| s.assistant.agent_id.as_ref()) == Some(&chat.id))
		{
			return actions;
		}
		let Ok(work_id) = EntityId::new(chat.id.clone()) else { return actions };
		let (archive, delete) = if chat.external {
			(
				Some(Action::ArchiveNativeThread { thread_id: work_id.clone() }),
				Action::DeleteNativeThread { thread_id: work_id },
			)
		} else if let Some(thread) = &chat.thread {
			let Ok(thread_id) = WireText::new(thread.clone()) else { return actions };
			(
				Some(Action::ArchiveConversation {
					work_id: work_id.clone(),
					thread_id: thread_id.clone(),
				}),
				Action::DeleteConversation { work_id, thread_id },
			)
		} else {
			(None, Action::DiscardEmptyWork { work_id })
		};
		if let Some(archive) = archive {
			actions = actions.child(button(
				format!("Archive {}", chat.title),
				"archive",
				muted(),
				move || {
					self.owner.run(|| self.client.action(archive.clone()));
				},
			));
		}
		let name = chat.title.clone();
		let message = if chat.thread.is_some() {
			"This permanently deletes the conversation and any subagents."
		} else {
			"This permanently deletes the draft."
		};
		actions.child(button(format!("Delete {name}"), "trash", muted(), move || {
			let delete = delete.clone();
			let title = format!("Delete “{name}”?");
			self.owner.run(|| {
				spawn(async move {
					if confirm(title, message, "Delete").await {
						self.client.action(delete);
					}
				})
			});
		}))
	}

	pub(super) fn chat(self, chat: Chat, group: Group, location: &str) -> View {
		let selected = !chat.external && self.selected(&chat.id);
		let id = chat.id.clone();
		let preview = chat.external.then(|| chat.clone());
		let description = format!(
			"{} ({location})\n{}{}",
			chat.title,
			chat.status,
			chat.assignment.as_ref().map_or(String::new(), |s| format!("\n{s}"))
		);
		let key = if let Some(project) = &chat.project {
			format!("navigation-project-{project}-{}", chat.id)
		} else {
			format!("navigation-{}-{}", group.key(), chat.id)
		};
		let root = row(selected, description.clone(), move || {
			if let Some(preview) = &preview {
				self.client
					.browser
					.selection
					.set(Some(Browser::Preview(Origin::Native, preview.clone())));
			} else {
				self.owner.run(|| self.client.open(id.clone()));
			}
		})
		.test_id(&key)
		.when(selected, |v| {
			v.element_ref(if group == Group::Pinned { &self.current_pin } else { &self.current })
		})
		.key(key)
		.tooltip(tip(description));
		let (mark, color) = status(chat.status);
		if self.client.compact.get() {
			return root.child(slot().child(
				label(model::initial(&chat.title), color).font_weight(FontWeight::SEMIBOLD),
			));
		}
		let timestamp = chat.updated;
		let time = text(move || model::relative_time(timestamp, self.clock.get()))
			.tabular_nums()
			.text_color(rgb(muted()))
			.text_size(px(10.5))
			.opacity(0.85)
			.flex_none()
			.pr(px(6.))
			.group_hover(|v| v.hidden())
			.group_focus_within(|v| v.hidden());
		let title = view()
			.flex_row()
			.flex_1()
			.items_center()
			.min_w(px(0.))
			.pl(px(9.))
			.pr(px(4.))
			.child(self.title(group, &chat.title))
			.children(mark);
		let line = view()
			.flex_none()
			.w_full()
			.h(px(28.))
			.flex_row()
			.items_center()
			.child(title)
			.when(chat.thread.is_some(), |v| v.child(time))
			.child(self.chat_actions(&chat));
		root.flex_col()
			.h(px(if chat.assignment.is_some() { 45. } else { 28. }))
			.child(line)
			.when_some(chat.assignment, |v, detail| {
				v.child(caption(detail).text_size(px(11.)).w_full().px(px(6.)).mt(px(-3.)))
			})
	}
}

fn status(state: &str) -> (Option<View>, u32) {
	match state {
		"Running" | "Starting" => {
			let color = crate::settings::accent();
			let dots = view()
				.flex_row()
				.gap(px(1.5))
				.ml(px(5.))
				.flex_none()
				.when(!crate::settings::reduced_motion(), |v| v.animate_pulse())
				.children((0..3).map(|_| view().size(px(2.5)).rounded_full().bg(rgb(color))));
			(Some(dots), color)
		},
		"Needs attention" | "Needs you" | "Blocked" => {
			let color = tone(0x875720, 0xe0b56f);
			(
				Some(
					view()
						.size(px(6.))
						.flex_none()
						.ml(px(6.))
						.border_1()
						.rounded_full()
						.border_color(rgb(color)),
				),
				color,
			)
		},
		_ => (None, muted()),
	}
}
