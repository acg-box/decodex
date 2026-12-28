//! The keyboard cursor and hover control preview. Clicking a row only changes the selection.
use super::{
	Action, AnyElement, Browser, Catalog, Chat, Client, EntityId, FontWeight, IntoElement, Origin,
	Owner, ParentElement, Selection, Signal, Stored, Styled, View, WireText, agent_name,
	archive_excerpt, caption, confirm_adoption, dynamic, effect, ink, label, muted, px, rgb,
	signal, spawn, stored, text, view,
};
use crate::{
	catalog as layout,
	motion::scroll,
	settings,
	workspace::{Dialog, dialog},
};
use nsh_core::prelude::{
	AccessibilityRole, Accessible, Composition, Element, FluentBuilder, Interactive, KeyOptions,
	Memo, PressEvent, computed, element_ref, on_key_with, rgba, untracked, when,
};
use std::collections::BTreeSet;

#[derive(Default, Clone, Eq, PartialEq)]
struct Picked {
	ids: BTreeSet<String>,
	anchor: Option<String>,
}

impl Picked {
	fn toggle(&mut self, rows: &[Chat], id: &str, extend: bool) {
		let index = |key: &str| rows.iter().position(|row| row.id == key);
		if extend
			&& !self.ids.is_empty()
			&& let Some(start) = self.anchor.as_deref().and_then(index)
			&& let Some(end) = index(id)
		{
			self.ids.extend(rows[start.min(end)..=start.max(end)].iter().map(|r| r.id.clone()));
			return;
		}
		self.anchor = Some(id.into());
		if !self.ids.remove(id) {
			self.ids.insert(id.into());
		}
	}
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Sort {
	Recent,
	Oldest,
	Name,
	Project,
}

fn filter(rows: &[Chat], query: &str, sort: Sort) -> Vec<Chat> {
	let words: Vec<_> = query.split_whitespace().collect();
	let mut matches: Vec<_> = rows
		.iter()
		.filter(|chat| {
			if words.is_empty() {
				return true;
			}
			let label = format!(
				"{} {} {}",
				chat.title,
				chat.assignment.as_deref().unwrap_or_default(),
				chat.project.as_deref().unwrap_or_default()
			)
			.to_lowercase();
			words.iter().all(|word| label.contains(word))
		})
		.cloned()
		.collect();
	if sort == Sort::Project {
		matches.sort_by_cached_key(|c| {
			(
				c.project.is_none(),
				c.project.as_ref().map(|s| s.to_lowercase()),
				std::cmp::Reverse(c.updated),
			)
		});
	} else {
		matches.sort_by(|a, b| match sort {
			Sort::Recent => b.updated.cmp(&a.updated).then(a.title.cmp(&b.title)),
			Sort::Oldest => a.updated.cmp(&b.updated).then(a.title.cmp(&b.title)),
			_ => a.title.cmp(&b.title).then(b.updated.cmp(&a.updated)),
		});
	}
	matches
}

#[derive(Clone, Copy)]
struct Page {
	owner: Owner,
	catalog: Catalog,
	selection: Selection,
	target: Stored<Option<String>>,
	wide: Signal<bool>,
	sort: Signal<Sort>,
	rows: Memo<Vec<Chat>>,
	current: Signal<Option<String>>,
	preview: Memo<Option<Chat>>,
	detail: Signal<bool>,
	picked: Signal<Picked>,
	confirming: Signal<Vec<Chat>>,
}

// A link to a missing archived conversation must not expose another chat's
// excerpt or offer to restore or delete that chat instead.
fn selected_chat<'a>(rows: &'a [Chat], id: Option<&str>, archived: bool) -> Option<&'a Chat> {
	match id {
		Some(id) if archived => rows.iter().find(|row| row.id == id),
		_ => rows.iter().find(|row| Some(row.id.as_str()) == id).or_else(|| rows.first()),
	}
}

pub(super) fn listing(
	client: Client,
	selection: Selection,
	origin: Origin,
	initial: Option<String>,
	query: Option<String>,
) -> AnyElement {
	settings::retain_controls();
	let archived = origin == Origin::Archive;
	let linked = archived && initial.is_some();
	let catalog = Catalog::new(client, archived);
	if let Some(query) = query {
		catalog.search.set(query);
	}
	let sort = signal(Sort::Recent);
	let wide = signal(nsh_core::element::window().width.0 >= 808.);
	let detail = signal(initial.is_some());
	let current = signal(initial);
	let rows = computed(move || {
		let query = if archived { catalog.search.get().to_lowercase() } else { String::new() };
		let order = sort.get();
		catalog.rows.with(|rows| filter(rows, &query, order))
	});
	let preview = computed(move || {
		let cursor = current.get();
		rows.with(|items| selected_chat(items, cursor.as_deref(), archived).cloned())
	});
	let page = Page {
		owner: Owner::current(),
		catalog,
		selection,
		target: stored(match origin {
			Origin::Agent(agent) => Some(agent),
			_ => None,
		}),
		wide,
		sort,
		rows,
		current,
		detail,
		preview,
		picked: signal(Picked::default()),
		confirming: signal(Vec::new()),
	};
	catalog.fetch(false);
	if linked {
		return page.linked_archive();
	}
	let title = if archived { "Archived" } else { "Codex conversations" };
	let close = move || page.close();
	dialog(
		title,
		Dialog::Catalog,
		close,
		layout::frame(wide)
			.p(px(12.))
			.gap(px(8.))
			.font_family(settings::font_family)
			.child(page.heading(title))
			.child(dynamic(move || {
				let split = wide.get();
				let reader = !split && detail.get();
				untracked(|| {
					layout::panes(
						(!reader).then(|| page.list(split)),
						(split || reader).then(|| page.reader(split)),
					)
				})
			}))
			.child(page.footer()),
	)
	.into_element()
}

fn list_width() -> f32 {
	((nsh_core::element::window().width.0 - 48.).min(1000.) - 24.) * 0.36
}

impl Page {
	// A link already identifies one conversation. Do not let hover over a
	// different row redirect the preview or its restore action.
	fn linked_archive(self) -> AnyElement {
		let client = self.catalog.client;
		let close = move || self.selection.set(None);
		let error = signal(None::<&'static str>);
		super::sheet(
			"Archived chat",
			view()
				.flex_1()
				.min_h_0()
				.gap(px(8.))
				.child(view().flex_1().min_h_0().child(self.reader(false)))
				.child(dynamic(move || {
					let line = view().flex_row().items_center().gap(px(6.)).px(px(8.));
					if self.catalog.error.get().is_some() {
						return line
							.child(settings::action("Retry", move || self.catalog.fetch(false)));
					}
					let Some(chat) = self.preview.get() else { return line };
					let op = restore(&chat);
					let Some(data) = self.catalog.saved.get() else { return line };
					line.child(
						view()
							.flex_1()
							.when_some(error.get(), |v, message| v.child(caption(message))),
					)
					.child(settings::action("Open read-only", move || {
						client.browser.archive.set(Some((chat.clone(), data.clone())));
						client.section.set(crate::Section::Chat);
						close();
					}))
					.when_some(op, |line, op| {
						line.child(
							settings::primary_action(
								"Unarchive and open",
								"Unarchive and open",
								move || self.unarchive_and_open(op.clone(), error),
							)
							.disabled(move || client.busy.get() || !client.connected.get()),
						)
					})
				})),
			close,
		)
	}

	fn unarchive_and_open(self, action: Action, error: Signal<Option<&'static str>>) {
		let client = self.catalog.client;
		let Action::RestoreArchivedThread { work_id, .. } = &action else { return };
		if client.busy.get_untracked() || !client.connected.get_untracked() {
			return;
		}
		let expected = work_id.as_str().to_owned();
		error.set(None);
		client.track(action, move |result| {
			// The sheet can be dismissed, even if the same chat is opened again.
			if !self.owner.is_live() {
				return;
			}
			match result {
				crate::client::ActionResult::Accepted(id) if id == expected => {
					self.selection.set(None);
					client.open(id);
				},
				crate::client::ActionResult::Rejected =>
					error.set(Some("Could not unarchive this chat.")),
				_ => error.set(Some("Check Archived before trying again.")),
			}
		});
	}

	fn close(self) {
		if !self.confirming.get_untracked().is_empty() {
			self.confirming.set(Vec::new());
		} else if !self.wide.get_untracked() && self.detail.get_untracked() {
			self.detail.set(false);
		} else if !self.picked.with_untracked(|p| p.ids.is_empty()) {
			self.picked.set(Picked::default());
		} else {
			self.selection.set(None);
		}
	}

	fn search(self, archived: bool) -> View {
		let hint =
			if archived { "Search by title, source or project" } else { "Search conversations" };
		let field = element_ref();
		let requests = self.catalog.client.browser.find;
		let initial = requests.get_untracked();
		effect(move || {
			let next = requests.get();
			if initial == next {
				return;
			}
			if !self.wide.get_untracked() {
				self.detail.set(false);
			}
			nsh_core::element::after_render(move || {
				field.focus();
				field.select_all();
			});
		});
		let focused = signal(false);
		let composing = signal(false);
		effect(move || {
			if focused.get() && !composing.get() {
				on_key_with(
					"escape",
					KeyOptions {
						when: nsh_core::keymap::When::Always,
						for_focus: true,
						..Default::default()
					},
					move |_| self.close(),
				);
				for (key, forward) in [("up", false), ("down", true)] {
					on_key_with(
						key,
						KeyOptions {
							when: nsh_core::keymap::When::Always,
							for_focus: true,
							repeat: true,
							..Default::default()
						},
						move |_| self.step(forward),
					);
				}
			}
		});
		let search = nsh_core::element::input()
			.element_ref(&field)
			.auto_focus(true)
			.auto_correct(false)
			.label(hint)
			.placeholder(if archived { hint } else { "Search by title" })
			.value(self.catalog.search)
			.on_change(move |query: &str| {
				if query == self.catalog.search.get_untracked() {
					return;
				}
				self.catalog.search.set(query.to_owned());
				self.picked.set(Picked::default());
				self.current.set(None);
				self.confirming.set(Vec::new());
				if !archived {
					self.owner.run(|| self.catalog.fetch(false));
				}
			})
			.on_focus(move || focused.set(true))
			.on_blur(move || focused.set(false))
			.on_composition_change(move |event: &Composition| composing.set(event.composing))
			.on_submit(move |_: &str| {
				if let Some(chat) = self.preview.get_untracked() {
					self.select(&chat.id, false)
				}
			})
			.flex_1()
			.text_size(px(12.5))
			.text_color(|| rgb(ink()));
		let tools = view()
			.flex_row()
			.items_center()
			.gap(px(8.))
			.flex_none()
			.child(
				view()
					.min_w_0()
					.flex_1()
					.flex_row()
					.items_center()
					.h(|| px(settings::control_size(30.)))
					.rounded(px(6.))
					.px(px(8.))
					.bg(rgba(settings::tint()))
					.child(search),
			)
			.when(archived, |v| {
				v.child(dynamic(move || {
					settings::segmented(
						"Sort archived",
						&[(Sort::Recent, "Recent"), (Sort::Oldest, "Oldest"), (Sort::Name, "Name")],
						self.sort.get(),
						None,
						move |value, _| self.sort.set(value),
					)
				}))
			});
		tools.max_w(move || {
			px(if self.wide.get() {
				if archived { list_width() + 176. } else { list_width() }
			} else {
				1000.
			})
		})
	}

	fn heading(self, title: &'static str) -> View {
		let archived = self.catalog.archived;
		let symbol = if archived { "archive" } else { "navigation-chats" };
		let mut header = view()
			.flex_row()
			.items_center()
			.min_h(px(24.))
			.gap(px(8.))
			.pl(px(4.))
			.flex_none()
			.child(when(
				move || !self.wide.get() && self.detail.get(),
				move || {
					super::super::actions::button(
						"Back to conversations",
						"chevron-left",
						muted(),
						move || self.detail.set(false),
					)
				},
			))
			.child(crate::icon(symbol, 14., muted))
			.child(
				text(move || {
					if archived && !self.catalog.loading.get() {
						format!("{title} ({})", self.catalog.rows.with(Vec::len))
					} else {
						title.into()
					}
				})
				.text_color(|| rgb(ink()))
				.text_size(px(12.5))
				.font_weight(FontWeight::MEDIUM)
				.truncate(),
			);
		if !archived {
			header = header.child(view().flex_1()).child(dynamic(move || {
				settings::segmented(
					"Group conversations",
					&[(Sort::Recent, "Time"), (Sort::Project, "Project")],
					self.sort.get(),
					Some(56.),
					move |value, _| self.sort.set(value),
				)
			}));
		}
		let tools = move || self.search(archived);
		let intro = view().gap(px(8.)).flex_none().child(header).when_some(
			self.target.get(),
			move |v, id| {
				v.child(dynamic(move || {
					caption(
						agent_name(self.catalog.client, &id)
							.map(|n| format!("Choose a conversation for {n}."))
							.unwrap_or_else(|| "This agent is no longer available.".into()),
					)
				}))
			},
		);
		view()
			.flex_none()
			.gap(px(8.))
			.child(if archived {
				intro
			} else {
				intro.max_w(move || px(if self.wide.get() { list_width() } else { 1000. }))
			})
			.child(when(move || self.wide.get() || !self.detail.get(), tools))
	}

	fn step(self, forward: bool) {
		let previous = self.preview.get_untracked();
		self.rows.with_untracked(|items| {
			if items.is_empty() {
				return;
			}
			let index =
				previous.and_then(|c| items.iter().position(|r| r.id == c.id)).unwrap_or_default();
			let to =
				if forward { (index + 1).min(items.len() - 1) } else { index.saturating_sub(1) };
			self.current.set(Some(items[to].id.clone()));
		});
	}

	fn select(self, id: &str, extend: bool) {
		self.current.set(Some(id.to_owned()));
		if self.target.get().is_some()
			|| (!self.wide.get_untracked()
				&& !self.catalog.archived
				&& self.picked.with_untracked(|p| p.ids.is_empty()))
		{
			self.detail.set(true);
			return;
		}
		self.confirming.set(Vec::new());
		self.rows.with_untracked(|rows| self.picked.update(|p| p.toggle(rows, id, extend)));
	}

	fn list(self, wide: bool) -> View {
		let catalog = self.catalog;
		let entries = dynamic(move || {
			let sort = self.sort.get();
			let mut section = String::new();
			self.rows.with(|items| {
				let mut list = view().w_full().min_w_0();
				for chat in items {
					let group = match sort {
						Sort::Project => chat.project.as_deref().map_or_else(
							|| "Chats".to_owned(),
							|name| {
								if name == "Chats" {
									"Chats (project)".into()
								} else {
									name.to_owned()
								}
							},
						),
						Sort::Name => String::new(),
						_ => layout::day(chat.updated),
					};
					if section != group {
						list = list.child(layout::section(&group).py(px(2.)));
						section = group;
					}
					list = list.child(untracked(|| self.row(chat, wide)));
				}
				list
			})
		});
		let loader = dynamic(move || {
			let more = catalog.next.get().is_some();
			let resume = move || self.owner.run(|| catalog.fetch(more));
			if let Some(error) = catalog.error.get() {
				view()
					.p(px(8.))
					.gap(px(4.))
					.child(caption(error))
					.child(settings::action("Try again", resume))
			} else if catalog.loading.get() {
				view().p(px(8.)).child(caption("Loading…"))
			} else if more {
				view().p(px(4.)).child(settings::action("Load more", resume))
			} else if self.rows.with(Vec::is_empty) {
				view().p(px(8.)).child(caption(if catalog.search.get().is_empty() {
					"No conversations."
				} else if catalog.archived {
					"No matches."
				} else {
					"No matching conversation titles."
				}))
			} else {
				view()
			}
		});
		view().size_full().child(scroll().size_full().child(entries).child(loader))
	}

	fn archive_actions(self, mut row: View, chat: &Chat) -> View {
		use super::super::actions::button;
		if self.catalog.archived {
			let archived = chat.clone();
			row = row.child(button(
				format!("Open {}", chat.title),
				"navigation-chats",
				muted(),
				move || {
					if let Some(data) = self.catalog.saved.get() {
						let client = self.catalog.client;
						client.browser.archive.set(Some((archived.clone(), data)));
						client.section.set(crate::Section::Chat);
						self.selection.set(None);
					}
				},
			));
			if let Some(restore) = restore(chat) {
				row = row.child(button(
					format!("Unarchive {}", chat.title),
					"unarchive",
					muted(),
					move || {
						self.catalog.client.action(restore.clone());
						self.selection.set(None);
					},
				));
			}
			let deleted = chat.clone();
			row =
				row.child(button(format!("Delete {}", chat.title), "trash", muted(), move || {
					self.confirming.set(vec![deleted.clone()]);
				}));
		}
		row
	}

	fn row(self, chat: &Chat, wide: bool) -> View {
		let id = stored(chat.id.clone());
		let active =
			computed(move || self.preview.with(|c| c.as_ref().is_some_and(|r| r.id == id.get())));
		let picked = computed(move || self.picked.with(|p| p.ids.contains(&id.get())));
		let editing = computed(move || !self.picked.with(|p| p.ids.is_empty()));
		let target = element_ref();
		effect(move || {
			if active.get() {
				super::super::reveal_row(target)
			}
		});
		let enter = move || {
			if wide {
				self.current.set(Some(id.get()));
			}
		};
		let title = chat.title.clone();
		let mut description = view().flex_1().min_w_0().child(dynamic(move || {
			label(&title, ink()).font_weight(if active.get() {
				FontWeight::MEDIUM
			} else {
				FontWeight::NORMAL
			})
		}));
		if self.catalog.archived
			&& let Some(source) = &chat.assignment
		{
			description = description.child(caption(source));
		}
		if !wide {
			description = description.child(caption(layout::timestamp(chat.updated)));
		}
		let mut row = view()
			.key(chat.id.clone())
			.element_ref(&target)
			.flex_row()
			.items_center()
			.w_full()
			.min_w_0()
			.min_h(|| px(settings::control_size(27.)))
			.flex_none()
			.rounded(px(4.))
			.pl(px(8.))
			.pr(px(4.))
			.gap(px(4.))
			.cursor_pointer()
			.bg(move || rgba(if picked.get() { settings::palette().selection_fill } else { 0 }))
			.hover(|v| v.bg(|| rgba(settings::palette().hover_fill())))
			.on_mouse_enter(move |_: &nsh_core::prelude::MouseEvent| enter())
			.child(
				view()
					.role(AccessibilityRole::Button)
					.label(chat.title.clone())
					.accessibility_description(
						if !wide && !self.catalog.archived && !editing.get_untracked() {
							"Show preview"
						} else if self.target.get().is_some() {
							"Preview this conversation"
						} else {
							"Select for conversation actions"
						},
					)
					.accessibility_state(move || nsh_core::prelude::AccessibilityState {
						selected: picked.get(),
						..Default::default()
					})
					.focusable(true)
					.focus_visible(|v| v.bg(|| rgba(settings::palette().hover_fill())))
					.flex_1()
					.min_w_0()
					.flex_row()
					.items_center()
					.gap(px(4.))
					.min_h(|| px(settings::control_size(27.)))
					.on_focus(enter)
					.on_press(move |e: &PressEvent| self.select(&id.get(), e.modifiers.shift))
					.child(when(
						move || editing.get(),
						move || {
							dynamic(move || {
								view()
									.size(px(14.))
									.items_center()
									.justify_center()
									.border(px(1.))
									.border_color(rgb(muted()))
									.rounded(px(4.))
									.when(picked.get(), |v| {
										v.child(crate::icon("confirm", 12., ink))
									})
							})
						},
					))
					.child(description),
			);
		use super::super::actions::button;
		if !wide && self.catalog.archived {
			row = row.child(button(format!("Preview {}", chat.title), "eye", muted(), move || {
				self.current.set(Some(id.get()));
				self.detail.set(true);
			}));
		}
		self.archive_actions(row, chat)
	}

	fn reader(self, wide: bool) -> View {
		view().size_full().child(dynamic(move || {
			let Some(chat) = self.preview.get() else {
				if !self.catalog.archived
					|| self.current.get().is_none()
					|| self.catalog.loading.get()
				{
					return None;
				}
				let message = if self.catalog.error.get().is_some() {
					"Could not open Archived."
				} else {
					"This chat isn’t in Archived."
				};
				return Some(scroll().size_full().child(view().p(px(8.)).child(caption(message))));
			};
			let title = chat.title.clone();
			let mut article = view()
				.flex_none()
				.gap(px(8.))
				.px(px(8.))
				.pb(px(8.))
				.child(layout::article(false, title).pb(px(0.)));
			if self.catalog.archived
				&& let Some(source) = &chat.assignment
			{
				article = article.child(caption(source));
			}
			if (self.catalog.archived || self.sort.get() == Sort::Project)
				&& let Some(name) = &chat.project
			{
				article = article.child(caption(format!("Project: {name}")));
			}
			article = article.child(caption(if chat.updated > 0 {
				format!("Updated {}", layout::timestamp(chat.updated))
			} else {
				"Update time unavailable".into()
			}));
			let excerpt = if self.catalog.archived {
				archive_excerpt(self.catalog.client, &chat)
			} else {
				text(chat.assignment.unwrap_or_default())
					.text_size(px(12.5))
					.line_height(px(19.))
					.selectable(true)
					.text_color(|| rgb(ink()))
					.into_element()
			};
			Some(
				scroll().size_full().key(chat.id).child(
					view()
						.min_h(move || px(if wide { 320. } else { 120. }))
						.justify_center()
						.child(article.child(view().pt(px(8.)).child(excerpt))),
				),
			)
		}))
	}

	fn footer(self) -> View {
		let client = self.catalog.client;
		let archived = self.catalog.archived;
		view()
			.w_full()
			.min_h(px(32.))
			.pt(px(8.))
			.flex_none()
			.border_t(px(1.))
			.border_color(rgb(muted()).alpha(0.12))
			.child(dynamic(move || {
				let picked = self.picked.get();
				let confirming = self.confirming.get();
				let row = view().flex_row().items_center().min_w_0().w_full().gap(px(6.));
				if !confirming.is_empty() {
					let prompt = if confirming.len() == 1 {
						format!("Delete “{}” and any subagents permanently?", confirming[0].title)
					} else {
						format!(
							"Delete {} conversations and their subagents permanently?",
							confirming.len()
						)
					};
					return row
						.child(label(prompt, ink()).min_w_0().flex_1())
						.child(settings::action("Cancel", move || self.confirming.set(Vec::new())))
						.child(settings::action("Delete", move || {
							for chat in &confirming {
								if let Some(op) = delete(chat) {
									client.action(op);
								}
							}
							self.selection.set(None);
						}));
				}
				if !picked.ids.is_empty() {
					let selected = self.rows.with(|rows| {
						rows.iter()
							.filter(|r| picked.ids.contains(&r.id))
							.cloned()
							.collect::<Vec<_>>()
					});
					let all = self.rows.with(|rows| selected.len() == rows.len());
					let archive = selected.clone();
					return row
						.child(label(format!("{} selected", selected.len()), ink()).flex_1())
						.child(settings::action(
							if all { "Deselect all" } else { "Select all" },
							move || {
								let ids = if all {
									BTreeSet::new()
								} else {
									self.rows.with_untracked(|rows| {
										rows.iter().map(|c| c.id.clone()).collect()
									})
								};
								self.picked.set(Picked { ids, anchor: None });
							},
						))
						.when(!archived, |row| {
							row.child(settings::action("Archive", move || {
								for chat in &archive {
									if let Ok(thread_id) = EntityId::new(&chat.id) {
										client.action(Action::ArchiveNativeThread { thread_id });
									}
								}
								self.selection.set(None);
							}))
						})
						.child(settings::action("Delete", move || {
							self.confirming.set(selected.clone())
						}))
						.child(settings::action("Done", move || {
							self.picked.set(Picked::default())
						}));
				}
				let Some(chat) = self.preview.get() else {
					return row;
				};
				let mut row = row.child(identifier(client, &chat));
				if !archived
					&& let Some(id) = client.snapshot.with(|s| {
						s.as_ref()?
							.work_items
							.iter()
							.find(|w| w.codex_thread_id.as_deref() == Some(&chat.id))
							.map(|w| w.id.clone())
					}) {
					return row.child(settings::action("Open chat", move || {
						self.selection.set(None);
						client.open(id.clone())
					}));
				}
				if !archived {
					let target = self.target.get();
					if target.is_none()
						&& client.snapshot.with(|s| {
							s.as_ref().is_some_and(|s| {
								s.agents.iter().any(|a| !s.archived_work_ids.contains(&a.id))
							})
						}) {
						let candidate = chat.clone();
						row = row.child(super::super::actions::button(
							"Assign to an agent…",
							"agents",
							muted(),
							move || self.selection.set(Some(Browser::Assign(candidate.clone()))),
						));
					}
					row = row.child(adopt(
						if target.is_some() { "Assign" } else { "Adopt" },
						move || {
							self.owner.run(|| {
								confirm_adoption(client, self.selection, &chat, target.clone())
							});
						},
					));
				}
				row
			}))
	}
}

fn adopt(name: &'static str, press: impl Fn() + 'static) -> View {
	view()
		.role(AccessibilityRole::Button)
		.label(name)
		.focusable(true)
		.cursor_pointer()
		.rounded(px(5.))
		.px(px(8.))
		.min_h(|| px(settings::control_size(24.)))
		.justify_center()
		.bg(rgba(settings::accent_fill(0xbb)))
		.hover(|v| v.bg(rgba(settings::accent_fill(0xe4))))
		.on_press(press)
		.child(label(name, 0xffffff).font_weight(FontWeight::MEDIUM))
}

fn identifier(client: Client, chat: &Chat) -> View {
	let row = view().flex_1().min_w_0().flex_row().items_center().gap(px(6.));
	let Some(thread) = chat.thread.clone() else {
		return row;
	};
	row.child(caption("Thread ID").flex_none())
		.child(caption(&thread).font_family(settings::code_font_family).selectable(true).min_w_0())
		.child(super::super::actions::button("Copy thread ID", "copy", muted(), move || {
			let value = thread.clone();
			spawn(async move {
				use nsh_core::prelude::{ClipboardWrite, set_clipboard_text};
				if let ClipboardWrite::Failed = set_clipboard_text(value).await {
					client.error("Could not copy the thread ID.".into());
				}
			});
		}))
}

pub(super) fn restore(chat: &Chat) -> Option<Action> {
	Some(Action::RestoreArchivedThread {
		work_id: EntityId::new(&chat.id).ok()?,
		thread_id: WireText::new(chat.thread.as_ref()?).ok()?,
	})
}

pub(super) fn delete(chat: &Chat) -> Option<Action> {
	if chat.external {
		Some(Action::DeleteNativeThread { thread_id: EntityId::new(&chat.id).ok()? })
	} else {
		Some(Action::DeleteArchivedThread {
			work_id: EntityId::new(&chat.id).ok()?,
			thread_id: WireText::new(chat.thread.as_ref()?).ok()?,
		})
	}
}

#[cfg(test)]
mod tests {
	use super::{Action, Chat, Picked, Sort, delete, filter, restore, selected_chat};
	fn row(id: &str, n: i64) -> Chat {
		Chat {
			id: id.into(),
			title: "Side chat 1".into(),
			title_slot: None,
			updated: n,
			thread: Some(format!("thread-{id}")),
			assignment: Some(format!("From {id}")),
			project: Some("Field Notes".into()),
			status: "Archived",
			unread: false,
			idle: true,
			external: false,
		}
	}

	#[test]
	fn archive_links_never_fall_through_to_the_most_recent_chat() {
		let rows = [row("shore", 2), row("forest", 1)];
		assert_eq!(selected_chat(&rows, None, true), rows.first());
		assert_eq!(selected_chat(&rows, Some("forest"), true), rows.get(1));
		assert!(selected_chat(&rows, Some("removed"), true).is_none());
		assert!(selected_chat(&[], Some("shore"), true).is_none());
		assert_eq!(selected_chat(&rows, Some("other-page"), false), rows.first());
	}

	#[test]
	fn archives_disambiguate_shared_titles_and_keep_the_exact_thread() {
		let rows = [row("shore", 2), row("forest", 1), row("city", 3)];
		let results = filter(&rows, "1 forest notes", Sort::Oldest);
		assert_eq!(results, vec![rows[1].clone()]);
		assert!(
			matches!(restore(&results[0]),Some(Action::RestoreArchivedThread{work_id,thread_id})if work_id.as_str()=="forest" && thread_id.as_str()=="thread-forest")
		);
		assert!(
			matches!(delete(&results[0]),Some(Action::DeleteArchivedThread{work_id,thread_id})if work_id.as_str()=="forest"&&thread_id.as_str()=="thread-forest")
		);
		let mut external = rows[0].clone();
		external.external = true;
		assert!(
			matches!(delete(&external),Some(Action::DeleteNativeThread{thread_id})if thread_id.as_str()=="shore")
		);
	}
	#[test]
	fn shift_selection_follows_display_order_in_both_directions() {
		let rows = filter(&[row("shore", 2), row("forest", 1), row("city", 3)], "", Sort::Recent);
		assert_eq!(rows[0].id, "city");
		for (a, b) in [("city", "forest"), ("forest", "city")] {
			let mut picked = Picked::default();
			picked.toggle(&rows, a, false);
			picked.toggle(&rows, b, true);
			assert_eq!(picked.ids.len(), 3);
			picked.toggle(&rows, "shore", false);
			assert!(!picked.ids.contains("shore"));
		}
	}
}
