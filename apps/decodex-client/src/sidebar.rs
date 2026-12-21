//! Personal Assistant and conversation directory. Only the directory scrolls.
mod actions;
mod catalog;
mod model;
mod options;
mod search;

use std::{
	collections::{HashMap, HashSet},
	rc::Rc,
	time::Duration,
};

use decodex_protocol::{ClientProfile, EntityId, NativeThreadCandidate, ProjectDto};
use nsh_core::prelude::{
	AccessibilityRole, AccessibilityState, Accessible, Cursor, Element, ElementRef, FluentBuilder,
	FontWeight, Interactive, IntoElement, Memo, Owner, ParentElement, RevealOptions, Rgba,
	ScrollAlignment, Signal, Styled, Text, View, computed, deg, dynamic, effect, element_ref, px,
	request_animation_frame, rgb, rgba, scroll, set_interval, signal, text, view,
};

use crate::{
	Client, Section, icon,
	settings::{self, ink, muted},
};
use catalog::{Browser, Origin};
use model::Chat;
pub(crate) use search::search;

#[derive(Clone, Copy)]
pub(crate) struct BrowserState {
	selection: Signal<Option<Browser>>,
	reveal_project: Signal<Option<String>>,
}

impl BrowserState {
	pub(crate) fn new() -> Self {
		Self { selection: signal(None), reveal_project: signal(None) }
	}
}

pub(crate) fn adopt(client: Client, agent: String) {
	if !client.snapshot.with_untracked(|s| {
		s.as_ref().is_some_and(|s| {
			s.assistant.agent_id.as_ref() != Some(&agent)
				&& !s.archived_work_ids.contains(&agent)
				&& s.agents.iter().any(|a| a.id == agent)
		})
	}) {
		client.error("This agent is no longer available.".into());
		return;
	}
	crate::composer::voice::cancel_dictation(client);
	client.search.set(false);
	client.browser.selection.set(Some(Browser::List(Origin::Agent(agent))));
}

pub(crate) fn archive(client: Client) {
	client.search.set(false);
	client.browser.selection.set(Some(Browser::List(Origin::Archive)));
}

#[derive(Clone, Copy)]
struct Sidebar {
	client: Client,
	owner: Owner,
	current: ElementRef,
	current_pin: ElementRef,
	project_target: ElementRef,
	source: Memo<Option<(ClientProfile, Option<EntityId>)>>,
	clock: Signal<i64>,
	pinned: Signal<Option<Result<Rc<Vec<NativeThreadCandidate>>, String>>>,
	draft: Memo<bool>,
	saving_pin: Signal<bool>,
	projects: Signal<HashSet<String>>,
	open: Signal<[bool; 3]>,
	preferences: Signal<[options::Preference; 3]>,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Group {
	Pinned,
	Projects,
	Chats,
}

impl Group {
	const ALL: [Self; 3] = [Self::Pinned, Self::Projects, Self::Chats];

	fn info(self) -> (&'static str, &'static str, u32, &'static str) {
		match self {
			Self::Pinned => ("Pinned", "navigation-pin", tone(0x796541, 0xc8b68f), "No pins yet."),
			Self::Projects =>
				("Projects", "navigation-projects", tone(0x476d6d, 0x93c0bb), "No projects yet."),
			Self::Chats => ("Chats", "navigation-chats", tone(0x596949, 0xb6c09f), "No chats yet."),
		}
	}
}

fn tone(light: u32, dark: u32) -> u32 {
	if crate::dark() { dark } else { light }
}

fn hover() -> Rgba {
	rgba(tone(0x252c3910, 0xffffff0c))
}

fn tip(label: impl Into<String>) -> View {
	view().rounded(px(6.)).px(px(8.)).py(px(5.)).max_w(px(340.)).bg(rgb(settings::canvas())).child(
		text(label.into())
			.font_family(settings::font_family)
			.text_size(px(12.))
			.text_color(rgb(ink()))
			.number_of_lines(6),
	)
}

fn row(selected: bool, label: impl Into<String>, activate: impl Fn() + 'static) -> View {
	let over = if selected { rgba(settings::accent_fill(0x30)) } else { hover() };
	view()
		.group()
		.role(AccessibilityRole::Button)
		.label(label.into())
		.accessibility_state(AccessibilityState { selected, ..Default::default() })
		.flex_row()
		.items_center()
		.w_full()
		.h(px(28.))
		.flex_none()
		.rounded(px(5.))
		.overflow_hidden()
		.cursor(Cursor::Pointer)
		.when(selected, |v| v.bg(rgba(settings::accent_fill(0x24))))
		.hover(|v| v.bg(over))
		.focus_visible(|v| v.bg(over))
		.active(|v| v.bg(rgba(tone(0x252c3918, 0xffffff18))))
		.on_press(activate)
}

fn label(title: impl Into<String>, color: u32) -> Text {
	text(title.into())
		.font_family(settings::font_family)
		.text_color(rgb(color))
		.text_size(px(12.5))
		.line_height(px(19.))
		.truncate()
}

fn slot() -> View {
	view().size(px(28.)).flex_none().items_center().justify_center()
}

fn utility(
	compact: bool,
	selected: bool,
	title: &'static str,
	glyph: &'static str,
	activate: impl Fn() + 'static,
) -> View {
	let search = glyph == "activity-search";
	let shortcut = search.then(|| settings::shortcut_label("mod+k")).filter(|key| !key.is_empty());
	let description =
		shortcut.as_ref().map_or_else(|| title.to_owned(), |key| format!("{title} ({key})"));
	row(selected, description.clone(), activate)
		.test_id(match title {
			"Search and commands" => "navigation-command-entry",
			"Automations" => "navigation-automations",
			"Codex conversations" => "codex-conversations",
			"Archived" => "archive-browser",
			_ => "navigation-utility",
		})
		.child(slot().child(icon(glyph, 16., muted())))
		.when(compact, |v| v.tooltip(tip(description)))
		.when(!compact, |v| {
			v.child(
				label(title, if search { muted() } else { ink() })
					.when(!search, |t| t.font_weight(FontWeight::MEDIUM))
					.flex_1(),
			)
			.when_some(shortcut, |v, key| v.child(caption(key).pr(px(4.))))
		})
}

fn caption(value: impl Into<String>) -> Text {
	text(value.into())
		.font_family(settings::font_family)
		.text_color(rgb(muted()))
		.text_size(px(10.5))
		.line_height(px(14.))
		.truncate()
}

fn chevron(open: bool) -> View {
	view()
		.size(px(24.))
		.flex_none()
		.justify_center()
		.items_center()
		.rotate(if open { deg(0.) } else { deg(-90.) })
		.child(icon("chevron-down", 12., muted()))
}

fn controls() -> View {
	view()
		.flex_row()
		.flex_none()
		.items_center()
		.hidden()
		.group_hover(|v| v.flex())
		.group_focus_within(|v| v.flex())
}

fn reveal(target: ElementRef) {
	target.reveal(
		RevealOptions::default()
			.vertical(ScrollAlignment::Nearest)
			.animated(!settings::reduced_motion()),
	);
}

fn source(client: Client) -> Memo<Option<(ClientProfile, Option<EntityId>)>> {
	computed(move || {
		if !client.connected.get() {
			return None;
		}
		let snapshot = client.snapshot.get()?;
		if snapshot.connection_initializing {
			return None;
		}
		Some((client.profile.get()?, snapshot.runtime_source.clone()))
	})
}

pub(crate) fn panel(client: Client) -> impl IntoElement {
	let sidebar = Sidebar {
		client,
		owner: Owner::current(),
		current: element_ref(),
		current_pin: element_ref(),
		project_target: element_ref(),
		source: source(client),
		clock: signal(model::now()),
		pinned: signal(None),
		saving_pin: signal(false),
		projects: signal(HashSet::new()),
		open: signal([false, true, true]),
		preferences: signal(options::load()),
		draft: computed(move || {
			client.selected.get().is_none()
				&& (client.draft.with(|d| !d.is_empty())
					|| client.composer.has_attachments_or_references())
		}),
	};
	effect(move || {
		let source = sidebar.source.get();
		sidebar.pinned.set(None);
		sidebar.saving_pin.set(false);
		if source.is_some() {
			sidebar.pins(None);
		}
	});
	effect(move || {
		let Some(id) = client.browser.reveal_project.get() else { return };
		client.collapsed.set(false);
		sidebar.open.update(|groups| groups[Group::Projects as usize] = true);
		sidebar.projects.update(|folders| {
			folders.insert(id.clone());
		});
		request_animation_frame(move |_| {
			if client.browser.reveal_project.get_untracked().as_ref() == Some(&id) {
				reveal(sidebar.project_target);
				client.browser.reveal_project.set(None);
			}
		});
	});
	let location = computed(move || {
		let selected = client.selected.get();
		let project = client.project.get();
		let Some(id) = selected else { return (None, project) };
		// A side chat is reached through its parent's directory entry.
		let Some(s) = client.snapshot.get() else { return (Some(id), project) };
		let source = s.side_chat_sources.get(&id).unwrap_or(&id);
		if s.assistant.agent_id.as_ref() == Some(source) {
			return (None, None);
		}
		let folder = s.projects.iter().find(|p| p.agent_ids.contains(source)).map(|p| p.id.clone());
		(Some(source.clone()), folder)
	});
	effect(move || {
		let (selected, project) = location.get();
		if let Some(id) = project {
			sidebar.open.update(|s| s[Group::Projects as usize] = true);
			sidebar.projects.update(|folders| {
				folders.insert(id);
			});
		} else if selected.is_some() || sidebar.draft.get() {
			sidebar.open.update(|s| s[Group::Chats as usize] = true);
		}
		if selected.is_some() || sidebar.draft.get() {
			request_animation_frame(move |_| {
				let target = if sidebar.current_pin.node().is_some() {
					sidebar.current_pin
				} else {
					sidebar.current
				};
				reveal(target);
			});
		}
	});
	set_interval(Duration::from_secs(60), move || {
		sidebar.clock.set(model::now());
		if sidebar.open.get_untracked()[0] {
			sidebar.pins(None);
		}
	});
	let destination = |title: &'static str, glyph: &'static str, kind: Browser| {
		dynamic(move || {
			let kind = kind.clone();
			utility(client.compact.get(), false, title, glyph, move || {
				client.browser.selection.set(Some(kind.clone()));
			})
		})
	};
	view()
		.test_id("navigation-content-canvas")
		.size_full()
		.px(px(6.))
		.py(px(4.))
		.overflow_hidden()
		.child(dynamic(move || {
			utility(
				client.compact.get(),
				false,
				"Search and commands",
				"activity-search",
				move || client.search.set(true),
			)
		}))
		.child(view().h(px(12.)).flex_none())
		.child(dynamic(move || sidebar.assistant()))
		.child(dynamic(move || {
			utility(
				client.compact.get(),
				matches!(client.section.get(), Section::Automations),
				"Automations",
				"light/timeline",
				move || client.section.set(Section::Automations),
			)
		}))
		.child(
			scroll().flex_1().min_h(px(0.)).my(px(12.)).child(dynamic(move || sidebar.directory())),
		)
		.child(destination("Codex conversations", "document", Browser::List(Origin::Native)))
		.child(destination("Archived", "archive", Browser::List(Origin::Archive)))
}

impl Sidebar {
	fn selected(self, id: &str) -> bool {
		let Some(current) = self.client.selected.get() else { return false };
		matches!(self.client.section.get(), Section::Chat)
			&& (current == id
				|| self.client.snapshot.get().is_some_and(|s| {
					s.side_chat_sources.get(&current).is_some_and(|source| source == id)
				}))
	}

	fn assistant(self) -> View {
		let client = self.client;
		let snapshot = client.snapshot.get();
		let id = snapshot.as_ref().and_then(|s| s.assistant.agent_id.as_deref());
		let mut v =
			row(id.is_some_and(|id| self.selected(id)), "Assistant", move || client.assistant())
				.test_id("navigation-section-assistant")
				.child(slot().child(icon("navigation-assistant", 16., tone(0x436187, 0x9fb8d8))));
		if client.compact.get() {
			return v.tooltip(tip("Assistant"));
		}
		v = v.child(label("Assistant", ink()).font_weight(FontWeight::MEDIUM).flex_1());
		if let (Some(id), Some(s)) = (id, &snapshot)
			&& let Some(thread) =
				s.work_items.iter().find(|w| w.id == id).and_then(|w| w.codex_thread_id.as_deref())
			&& let Some(pin) = self.pin_control(thread, "Assistant")
		{
			v = v.child(controls().child(pin));
		}
		v
	}

	fn directory(self) -> View {
		let snapshot = self.client.snapshot.get();
		let chats = snapshot.as_deref().map(model::conversations).unwrap_or_default();
		let draft = self.draft.get() && self.client.project.get().is_none();
		let mut list = view().w_full();
		for group in Group::ALL {
			let open = self.open.get()[group as usize];
			let alpha = self.preferences.get()[group as usize].alphabetical;
			let mut entries = Vec::new();
			let mut hint = group.info().3;
			if open && let Some(s) = snapshot.as_ref() {
				match group {
					Group::Projects => entries = self.project_rows(&s.projects, &chats, alpha),
					Group::Pinned => match self.pinned.get() {
						None => hint = "Loading…",
						Some(Err(_)) => hint = "Unavailable",
						Some(Ok(pins)) => {
							let mut rows = Vec::new();
							for candidate in pins.iter() {
								if let Some(w) = s.work_items.iter().find(|w| {
									w.codex_thread_id.as_ref() == Some(&candidate.thread_id)
								}) {
									if !s.side_chat_sources.contains_key(&w.id)
										&& !s.archived_work_ids.contains(&w.id)
									{
										rows.push(Chat::saved(s, w, None));
									}
								} else {
									rows.push(Chat::native(candidate));
								}
							}
							Chat::sort(&mut rows, alpha);
							entries.extend(rows.into_iter().map(|c| self.chat(c, group, "Pinned")));
						},
					},
					Group::Chats => {
						if draft {
							entries.push(self.new_draft());
						}
						let mut rows: Vec<_> =
							chats.iter().filter(|c| c.project.is_none()).cloned().collect();
						Chat::sort(&mut rows, alpha);
						entries.extend(rows.into_iter().map(|c| self.chat(c, group, "Chats")));
					},
				}
			}
			let empty = open && entries.is_empty() && snapshot.is_some();
			list = list.child(self.heading(group, open, empty.then_some(hint))).children(entries);
		}
		list
	}

	fn heading(self, group: Group, open: bool, hint: Option<&str>) -> View {
		let (title, symbol, color, _) = group.info();
		let index = group as usize;
		let client = self.client;
		let row = row(false, title, move || {
			self.open.update(|s| s[index] = !s[index]);
			if group == Group::Pinned && !open {
				self.pins(None);
			}
		})
		.test_id(&format!("navigation-section-{}", group.key()))
		.accessibility_state(AccessibilityState { expanded: Some(open), ..Default::default() })
		.child(slot().child(icon(symbol, 16., color)));
		if client.compact.get() {
			return row.tooltip(tip(title));
		}
		let options_open = signal(false);
		let actions = view()
			.flex_row()
			.flex_none()
			.items_center()
			.opacity(move || if options_open.get() { 1_f32 } else { 0_f32 })
			.group_hover(|v| v.opacity(1.))
			.group_focus_within(|v| v.opacity(1.))
			.child(self.options(group, options_open));
		let actions = match group {
			Group::Pinned => actions,
			Group::Chats => actions.child(
				actions::button("New chat", "plus", muted(), move || {
					self.open.update(|s| s[index] = true);
					self.owner.run(|| client.new_chat(None));
				})
				.test_id("navigation-create-chat"),
			),
			Group::Projects => actions.child(
				actions::button("New project", "plus", muted(), move || {
					self.open.update(|s| s[index] = true);
					self.owner.run(|| crate::work::add_project(client));
				})
				.test_id("navigation-create-projects"),
			),
		};
		row.child(label(title, muted()).font_weight(FontWeight::MEDIUM).flex_none())
			.child(
				view()
					.flex_1()
					.min_w(px(0.))
					.when_some(hint, |v, h| v.child(caption(h).ml(px(6.)))),
			)
			.child(actions)
			.child(chevron(open))
	}

	fn new_draft(self) -> View {
		let draft =
			row(self.client.section.get() == Section::Chat, "New chat (draft)", move || {
				self.client.section.set(Section::Chat);
			})
			.element_ref(&self.current);
		if self.client.compact.get() {
			draft.child(slot().child(label("N", muted()))).tooltip(tip("New chat (draft)"))
		} else {
			draft.child(label("New chat", ink()).pl(px(9.)))
		}
	}

	fn project_rows(self, folders: &[ProjectDto], chats: &[Chat], alpha: bool) -> Vec<View> {
		let mut members = HashMap::<&str, Vec<Chat>>::new();
		for chat in chats {
			if let Some(id) = &chat.project {
				members.entry(id).or_default().push(chat.clone());
			}
		}
		let mut folders: Vec<_> = folders.iter().collect();
		folders.sort_by_cached_key(|p| {
			let last =
				members.get(p.id.as_str()).and_then(|rows| rows.iter().map(|r| r.updated).max());
			((!alpha).then_some(std::cmp::Reverse(last)), p.name.to_lowercase())
		});
		let mut rows = Vec::new();
		for p in folders {
			let open = self.projects.with(|set| set.contains(&p.id));
			let draft = self.draft.get() && self.client.project.get().as_ref() == Some(&p.id);
			let mut chats = members.remove(p.id.as_str()).unwrap_or_default();
			let id = p.id.clone();
			let compact = self.client.compact.get();
			let mut folder = row(false, format!("{} project", p.name), move || {
				self.projects.update(|set| {
					if !set.remove(&id) {
						set.insert(id.clone());
					}
				});
			})
			.when(
				self.client.browser.reveal_project.with(|target| target.as_ref() == Some(&p.id)),
				|v| v.element_ref(&self.project_target),
			)
			.test_id(&format!("project-header-{}", p.id))
			.key(format!("project-{}", p.id))
			.tooltip(tip(if compact { &p.name } else { &p.directory }))
			.accessibility_state(AccessibilityState { expanded: Some(open), ..Default::default() });
			if compact {
				folder = folder.child(slot().child(label(model::initial(&p.name), ink())));
			} else {
				folder = folder
					.child(slot().child(icon("navigation-folder", 16., muted())))
					.child(
						view()
							.flex_1()
							.min_w_0()
							.flex_row()
							.child(self.title(Group::Projects, &p.name)),
					)
					.when(open && !draft && chats.is_empty(), |v| v.child(caption("No chats yet.")))
					.child(self.project_actions(p))
					.child(chevron(open));
			}
			rows.push(folder);
			if open {
				if draft {
					rows.push(self.new_draft());
				}
				Chat::sort(&mut chats, alpha);
				rows.extend(chats.into_iter().map(|c| self.chat(c, Group::Projects, &p.name)));
			}
		}
		rows
	}
}
