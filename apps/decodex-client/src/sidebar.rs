//! Personal Assistant and conversation directory. Only the directory scrolls.
mod actions;
mod catalog;
mod model;
mod options;
mod rail;
mod receipts;
mod search;

pub(crate) use self::{
	model::{chat_title, distinguish, duplicate_slots, provisional, unread_chats},
	search::{chooser, search},
};

use std::{
	cmp::Reverse,
	collections::{HashMap, HashSet},
	rc::Rc,
	time::Duration,
};

use nsh_core::{
	ClipInset,
	prelude::{
		self, AccessibilityRole, AccessibilityState, Accessible, AnyElement, Bounds, Cursor,
		Element, ElementRef, FluentBuilder, FontWeight, Interactive, IntoElement, Memo, Owner,
		Painter, ParentElement, Points, RevealOptions, Rgba, ScrollAlignment, Signal, Styled, Text,
		View,
	},
};

use crate::{
	Client, Section,
	composer::voice,
	menu, motion,
	overlay::{self, Overlay},
	settings, work,
};
use catalog::{Archived, Browser, Origin};
use decodex_protocol::{
	AgentActionDto, AgentSnapshotDto, ClientProfile, DesktopMessageState, EntityId,
	NativeThreadCandidate, ProjectDto,
};
use model::Chat;
use options::Preference;
use rail::{Disclosure, RowActions};

pub(crate) const RAIL: f32 = ROW + 2. * EDGE;

const EDGE: f32 = 6.;
const ROW: f32 = 28.;
const ROW_GAP: f32 = 2.;
const ROW_RADIUS: f32 = Overlay::Panel.radius() - EDGE;
const LABEL_INSET: f32 = 8.;

#[derive(Clone, Copy)]
pub(crate) struct BrowserState {
	archive: Signal<Option<Archived>>,
	find: Signal<u64>,
	adoption_sheet: Signal<bool>,
	selection: Signal<Option<Browser>>,
	reveal_project: Signal<Option<String>>,
}
impl BrowserState {
	pub(crate) fn dismiss_archive(self) -> bool {
		// A source link can be opened from either the list preview or the full reader.
		let preview = self.selection.with_untracked(|s| {
			matches!(s, Some(Browser::List(Origin::Archive) | Browser::Preview(Origin::Archive, _)))
		});

		if preview {
			self.selection.set(None);
		}

		let reader = self.archive.with_untracked(Option::is_some);

		if reader {
			self.archive.set(None);
		}

		preview || reader
	}

	pub(crate) fn reader(self, client: Client) -> Option<AnyElement> {
		let (chat, data) = self.archive.get()?;

		Some(prelude::untracked(|| catalog::read(client, chat, data).into_element()))
	}

	pub(crate) fn reading(self) -> bool {
		self.archive.with(Option::is_some)
	}

	pub(crate) fn archived_thread(self) -> Option<(String, String)> {
		self.archive.with(|open| {
			let chat = &open.as_ref()?.0;

			Some((chat.id.clone(), chat.thread.clone()?))
		})
	}

	pub(crate) fn searchable(self) -> bool {
		self.selection.with(|current| {
			matches!(
				current,
				Some(Browser::List(_) | Browser::Preview(..) | Browser::SearchTitles(_))
			)
		})
	}

	pub(crate) fn focus_search(self) {
		self.find.update(|pulse| *pulse = pulse.wrapping_add(1));
	}

	pub(crate) fn is_browsing(self) -> bool {
		self.selection.with(Option::is_some)
	}

	pub(crate) fn new() -> Self {
		Self {
			find: prelude::signal(0),
			adoption_sheet: prelude::signal(false),
			archive: prelude::signal(None),
			selection: prelude::signal(None),
			reveal_project: prelude::signal(None),
		}
	}
}

#[derive(Clone, Copy)]
struct Sidebar {
	reveal: Memo<f32>,
	canvas_width: Signal<f32>,
	client: Client,
	owner: Owner,
	current: ElementRef,
	current_pin: ElementRef,
	project_target: ElementRef,
	source: Memo<Option<(ClientProfile, Option<EntityId>)>>,
	receipts: receipts::Receipts,
	clock: Signal<i64>,
	pinned: Signal<Option<Result<Rc<Vec<NativeThreadCandidate>>, String>>>,
	draft: Memo<bool>,
	parked: Memo<HashSet<Option<String>>>,
	saving_pin: Signal<bool>,
	projects: Signal<HashSet<String>>,
	open: Signal<[bool; 3]>,
	preferences: Signal<[Preference; 3]>,
}
impl Sidebar {
	// Reserve one stable row per entry. Only the rounded mask moves. The rail and the full
	// list share the same focus targets, measured titles and current scroll position.
	fn entry(
		self,
		selected: bool,
		label: impl Into<String>,
		activate: impl Fn() + 'static,
	) -> View {
		row(selected, label, activate)
			.my(prelude::px(ROW_GAP / 2.))
			.rounded(prelude::px(ROW_RADIUS))
			.clip_path(move || {
				let hidden = (self.canvas_width.get() - RAIL).max(0.) * (1. - self.reveal.get());

				ClipInset::new().right(prelude::px(hidden)).rounded(prelude::px(ROW_RADIUS))
			})
	}

	fn selected(self, id: &str) -> bool {
		let Some(current) = self.client.selected.get() else { return false };

		matches!(self.client.section.get(), Section::Chat)
			&& (current == id
				|| self.client.snapshot.get().is_some_and(|s| {
					s.side_chat_sources.get(&current).is_some_and(|source| source == id)
				}))
	}

	fn search_entry(self) -> View {
		let key = settings::shortcut_label("mod+k");
		let title = "Search and commands";
		let hint = if key.is_empty() { title.into() } else { format!("{title} ({key})") };

		self.entry(false, title, move || menu::open_commands(self.client))
			.test_id("navigation-command-entry")
			.bg(|| prelude::rgba(settings::palette().hover_fill()))
			.hover(|s| s.bg(|| prelude::rgba(settings::palette().pressed_fill())))
			.focus_visible(|s| s.bg(|| prelude::rgba(settings::accent_fill(0x34))))
			.tooltip(tip(hint))
			.child(slot().child(crate::icon("activity-search", 16., settings::muted)))
			.child(
				label("Search", settings::muted()).flex_1().clip_path(move || self.text_clip(ROW)),
			)
			.child(caption(key).text_size(prelude::px(11.5)).mr(prelude::px(LABEL_INSET)))
	}

	fn assistant(self) -> View {
		let client = self.client;
		let snapshot = client.snapshot.get();
		let chat = snapshot.as_ref().and_then(|s| {
			let id = client.assistant_target(s)?;
			let work = s.work_items.iter().find(|w| w.id == id)?;

			Some(Chat::saved(s, work, None))
		});
		let selected = chat.as_ref().is_some_and(|c| self.selected(&c.id));
		let draft = !selected
			&& chat.as_ref().is_some_and(|c| client.parked.with(|d| d.chats.contains(&c.id)));
		let detail = chat.as_ref().and_then(Chat::request_label).or(draft.then_some("Draft"));
		let title = detail.map_or_else(|| "Assistant".to_owned(), |s| format!("Assistant ({s})"));
		let row = self
			.entry(selected, title, move || {
				self.owner.run(|| client.assistant());

				if selected {
					self.receipts.reopen();
				}
			})
			.test_id("navigation-section-assistant")
			.child(slot().child(crate::icon("navigation-assistant", 16., move || {
				if selected { settings::accent() } else { settings::palette().navigation_icon(0) }
			})))
			.tooltip(tip("Return to your personal Assistant"))
			.child(
				label("Assistant", settings::ink()).flex_1().clip_path(move || self.text_clip(ROW)),
			)
			.when_some(detail, |row, text| row.child(caption(text).mr(prelude::px(LABEL_INSET))))
			.children(chat.as_ref().and_then(|c| rail::mark(c.indicator(), self.reveal)));

		// Only the visible personal conversation can be archived from this fixed row.
		if selected && let Some(archive) = chat.as_ref().and_then(|c| self.personal_archive(c)) {
			let motion = RowActions::new(client.compact);

			motion.track(row).child(motion.strip(1, controls().child(archive)))
		} else {
			row
		}
	}

	fn directory(self, sections: [Disclosure; 3]) -> View {
		// The popovers and keyboard focus of the three section headers outlive
		// any snapshot. Only their rows and empty hints track the directory.
		let chats = prelude::computed(move || {
			Rc::new(
				self.client
					.snapshot
					.with(|s| s.as_deref().map(model::directory).unwrap_or_default()),
			)
		});
		let mut list = prelude::view().w_full();

		for group in Group::ALL {
			let disclosure = sections[group as usize];
			let empty_hint = prelude::signal(None);
			let rows = prelude::dynamic(move || {
				let snapshot = self.client.snapshot.get();
				let chats = chats.get();
				let alpha = self.preferences.get()[group as usize].alphabetical;
				let mut entries = Vec::new();
				let mut hint = group.info().3;

				if disclosure.present.get()
					&& let Some(s) = snapshot.as_ref()
				{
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
										if !s.assistant.is_conversation(&w.id)
											&& !s.side_chat_sources.contains_key(&w.id)
											&& !s.archived_work_ids.contains(&w.id)
										{
											let slot = chats
												.iter()
												.find(|c| c.id == w.id)
												.and_then(|c| c.title_slot);

											rows.push(Chat::saved(s, w, None).with_slot(slot));
										}
									} else {
										rows.push(Chat::native(candidate));
									}
								}

								Chat::sort(&mut rows, alpha);

								entries.extend(
									rows.into_iter().map(|c| self.chat(c, group, "Pinned")),
								);
							},
						},
						Group::Chats => {
							if self.has_draft(None) {
								entries.push(self.new_draft(None));
							}

							let mut rows: Vec<_> =
								chats.iter().filter(|c| c.project.is_none()).cloned().collect();

							Chat::sort(&mut rows, alpha);

							entries.extend(rows.into_iter().map(|c| self.chat(c, group, "Chats")));
						},
					}
				}

				let empty = disclosure.open.get() && entries.is_empty() && snapshot.is_some();

				empty_hint.set(empty.then_some(hint));

				(!entries.is_empty()).then(|| {
					disclosure.clip(prelude::view().w_full().flex_none().children(entries))
				})
			});

			list = list.child(self.heading(group, disclosure, empty_hint)).child(rows);
		}

		list
	}

	fn heading(
		self,
		group: Group,
		disclosure: Disclosure,
		hint: Signal<Option<&'static str>>,
	) -> View {
		let (title, symbol, _, _) = group.info();
		let index = group as usize;
		let client = self.client;
		let row = self
			.entry(false, title, move || {
				let opening = !disclosure.open.get_untracked();

				self.open.update(|s| s[index] = opening);

				if group == Group::Pinned && opening {
					self.pins(None);
				}
			})
			.test_id(&format!("navigation-section-{}", group.key()))
			.accessibility_state(move || AccessibilityState {
				expanded: Some(disclosure.open.get()),
				..Default::default()
			})
			.child(slot().child(crate::icon(symbol, 16., move || group.info().2)));
		let row = row.tooltip(tip(title));
		let motion = RowActions::new(self.client.compact);
		let row = motion.track(row);
		let actions = controls().child(self.options(group, motion.menu));
		let actions = match group {
			Group::Pinned | Group::Chats => actions,
			Group::Projects => actions.child(
				actions::button("New project", "plus", settings::muted(), move || {
					self.open.update(|s| s[index] = true);

					self.owner.run(|| work::add_project(client));
				})
				.test_id("navigation-create-projects"),
			),
		};

		row.child(
			label(title, settings::muted()).flex_none().clip_path(move || self.text_clip(ROW)),
		)
		.child(
			prelude::view().flex_1().min_w(prelude::px(0.)).child(prelude::dynamic(move || {
				hint.get().map(|h| caption(h).ml(prelude::px(6.)))
			})),
		)
		.child(motion.strip(if group == Group::Projects { 2 } else { 1 }, actions))
		.child(chevron(disclosure.progress))
	}

	fn has_draft(self, project: Option<&String>) -> bool {
		self.parked.with(|all| all.contains(&project.cloned()))
			|| (self.draft.get() && self.client.project.get().as_ref() == project)
	}

	fn new_draft(self, project: Option<String>) -> View {
		let selected = self.client.section.get() == Section::Chat
			&& self.client.selected.get().is_none()
			&& self.client.project.get() == project;
		let group = if project.is_some() { Group::Projects } else { Group::Chats };
		let label = "New chat (draft)";

		self.entry(selected, label, move || self.client.new_chat(project.clone()))
			.when(selected, |row| row.element_ref(&self.current))
			.child(self.title(group, label, Some("Open"), None, None))
			.tooltip(tip(label))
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

			((!alpha).then_some(Reverse(last)), p.name.to_lowercase())
		});

		let mut rows = Vec::new();

		for p in folders {
			let project = p.id.clone();
			let disclosure =
				Disclosure::new(move || self.projects.with(|set| set.contains(&project)));
			let draft = self.has_draft(Some(&p.id));
			let mut chats = members.remove(p.id.as_str()).unwrap_or_default();
			let id = p.id.clone();
			let folder = self
				.entry(false, format!("{} project", p.name), move || {
					self.projects.update(|set| {
						if !set.remove(&id) {
							set.insert(id.clone());
						}
					});
				})
				.when(
					self.client
						.browser
						.reveal_project
						.with(|target| target.as_ref() == Some(&p.id)),
					|v| v.element_ref(&self.project_target),
				)
				.test_id(&format!("project-header-{}", p.id))
				.key(format!("project-{}", p.id))
				.tooltip(tip(&p.directory))
				.accessibility_state(move || AccessibilityState {
					expanded: Some(disclosure.open.get()),
					..Default::default()
				});
			let folder = {
				let motion = RowActions::new(self.client.compact);

				motion
					.track(folder)
					.child(self.title(Group::Projects, &p.name, None, Some(motion), None))
					.when(!draft && chats.is_empty(), |v| {
						v.child(prelude::dynamic(move || {
							disclosure.open.get().then(|| caption("No chats yet."))
						}))
					})
					.child(motion.strip(2, self.project_actions(p)))
					.child(chevron(disclosure.progress))
			};

			rows.push(folder);

			if draft || !chats.is_empty() {
				let name = p.name.clone();
				let target = Some(p.id.clone());

				Chat::sort(&mut chats, alpha);

				rows.push(disclosure.clip(prelude::dynamic(move || {
					disclosure.present.get().then(|| {
						prelude::view()
							.w_full()
							.flex_none()
							.when(draft, |v| v.child(self.new_draft(target.clone())))
							.children(
								chats.iter().cloned().map(|c| self.chat(c, Group::Projects, &name)),
							)
					})
				})));
			}
		}

		rows
	}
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
			Self::Pinned =>
				("Pinned", "navigation-pin", settings::palette().navigation_icon(3), "No pins yet."),
			Self::Projects => (
				"Projects",
				"navigation-projects",
				settings::palette().navigation_icon(1),
				"No projects yet.",
			),
			Self::Chats => (
				"Chats",
				"navigation-chats",
				settings::palette().navigation_icon(2),
				"No chats yet.",
			),
		}
	}
}

pub(crate) fn age(micros: i64) -> String {
	model::relative_time(micros, model::now())
}

pub(crate) fn can_adopt(snapshot: &AgentSnapshotDto, work: &str) -> bool {
	!snapshot.assistant.is_conversation(work)
		&& !snapshot.archived_work_ids.contains(work)
		&& snapshot.agents.iter().any(|agent| agent.id == work)
}

pub(crate) fn adopt(client: Client, agent: String) {
	if !client.snapshot.with_untracked(|s| s.as_ref().is_some_and(|s| can_adopt(s, &agent))) {
		client.error("This agent is no longer available.".into());

		return;
	}

	voice::cancel_dictation(client);

	client.search.set(false);
	client.browser.selection.set(Some(Browser::List(Origin::Agent(agent))));
}

pub(crate) fn native_browser(client: Client) {
	client.search.set(false);
	client.browser.selection.set(Some(Browser::List(Origin::Native)));
}

pub(crate) fn reference_chat(client: Client) {
	client.search.set(false);
	client.browser.selection.set(Some(Browser::Reference));
}

pub(crate) fn archive(client: Client) {
	client.search.set(false);
	client.browser.selection.set(Some(Browser::List(Origin::Archive)));
}

pub(crate) fn preview_archived(client: Client, id: String) {
	client.search.set(false);
	client.browser.selection.set(Some(Browser::Preview(Origin::Archive, id)));
}

pub(crate) fn panel(client: Client, reveal: Memo<f32>) -> impl IntoElement {
	let sidebar = setup(client, reveal);
	let sections =
		Group::ALL.map(|group| Disclosure::new(move || sidebar.open.get()[group as usize]));
	let destination = |title: &'static str, glyph: &'static str, kind: Browser| {
		prelude::dynamic(move || {
			let kind = kind.clone();

			utility(sidebar, false, title, glyph, move || {
				client.browser.selection.set(Some(kind.clone()));
			})
		})
	};

	prelude::view()
		.test_id("navigation-content-canvas")
		.on_layout(move |bounds: &Bounds<Points>| sidebar.canvas_width.set(bounds.size.width.0))
		.size_full()
		.px(prelude::px(EDGE))
		// Each row supplies half the gap, including nested rows inside disclosures.
		.py(prelude::px(EDGE - ROW_GAP / 2.))
		.overflow_hidden()
		.child(prelude::dynamic(move || sidebar.search_entry()))
		.child(prelude::dynamic(move || sidebar.assistant()))
		.child(prelude::dynamic(move || {
			utility(
				sidebar,
				matches!(client.section.get(), Section::Automations),
				"Automations",
				"light/timeline",
				move || client.section.set(Section::Automations),
			)
		}))
		.child(
			motion::scroll()
				.test_id("navigation-directory")
				.flex_1()
				.min_h(prelude::px(0.))
				.my(prelude::px(EDGE))
				.child(sidebar.directory(sections)),
		)
		.child(destination("Codex conversations", "document", Browser::List(Origin::Native)))
		.child(destination("Archived", "archive", Browser::List(Origin::Archive)))
}

fn hover() -> Rgba {
	prelude::rgba(settings::palette().hover_fill())
}

fn tip(label: impl Into<String>) -> View {
	overlay::hint(label.into())
}

fn row(selected: bool, label: impl Into<String>, activate: impl Fn() + 'static) -> View {
	row_body(selected, label).on_press(activate)
}

fn row_body(selected: bool, label: impl Into<String>) -> View {
	let over = if selected { prelude::rgba(settings::palette().selection_hover) } else { hover() };

	prelude::view()
		.group()
		.role(AccessibilityRole::Button)
		.label(label.into())
		.accessibility_state(AccessibilityState { selected, ..Default::default() })
		.flex_row()
		.items_center()
		.w_full()
		.h(|| prelude::px(settings::control_size(ROW)))
		.flex_none()
		.rounded(prelude::px(5.))
		.overflow_hidden()
		.cursor(Cursor::Pointer)
		.when(selected, |v| v.bg(|| prelude::rgba(settings::palette().selection_fill)))
		.hover(|v| v.bg(over))
		.focus_visible(|v| v.bg(over))
		.active(|v| {
			v.bg(if selected { over } else { prelude::rgba(settings::palette().pressed_fill()) })
		})
}

fn label(title: impl Into<String>, color: u32) -> Text {
	prelude::text(title.into())
		.font_family(settings::font_family)
		.font_weight(FontWeight::NORMAL)
		.text_color(prelude::rgb(color))
		.text_size(prelude::px(12.5))
		.line_height(prelude::px(19.))
		.truncate()
}

fn slot() -> View {
	prelude::view().size(prelude::px(ROW)).flex_none().items_center().justify_center()
}

fn utility(
	sidebar: Sidebar,
	selected: bool,
	title: &'static str,
	glyph: &'static str,
	activate: impl Fn() + 'static,
) -> View {
	sidebar
		.entry(selected, title, activate)
		.opacity(0.96)
		.transition_opacity()
		.duration(|| if settings::reduced_motion() { 0. } else { 200_f32 })
		.ease_out()
		.hover(|s| s.opacity(1.))
		.active(|s| s.opacity(0.9))
		.test_id(match title {
			"Automations" => "navigation-automations",
			"Codex conversations" => "codex-conversations",
			"Archived" => "archive-browser",
			_ => "navigation-utility",
		})
		.child(slot().child(crate::icon(glyph, 16., settings::muted)))
		.tooltip(tip(title))
		.child(label(title, settings::ink()).flex_1().clip_path(move || sidebar.text_clip(ROW)))
}

fn caption(value: impl Into<String>) -> Text {
	prelude::text(value.into())
		.font_family(settings::font_family)
		.text_color(|| prelude::rgb(settings::muted()))
		.text_size(prelude::px(10.5))
		.line_height(prelude::px(14.))
		.truncate()
}

fn chevron(progress: Signal<f32>) -> View {
	prelude::view()
		.size(prelude::px(24.))
		.flex_none()
		.justify_center()
		.items_center()
		.rotate(move || prelude::deg(90. * progress.get()))
		.child(
			prelude::canvas(|| {
				Painter::new()
					.stroke_color(prelude::rgb(settings::muted()))
					.line_width(1.4_f32)
					.stroke_svg("M4 2.5L7.5 6L4 9.5")
			})
			.size(prelude::px(12.)),
		)
}

fn controls() -> View {
	prelude::view().flex_row().flex_none().items_center()
}

fn reveal_row(target: ElementRef) {
	target.reveal(
		RevealOptions::default()
			.vertical(ScrollAlignment::Nearest)
			.animated(!settings::reduced_motion()),
	);
}

fn source(client: Client) -> Memo<Option<(ClientProfile, Option<EntityId>)>> {
	prelude::computed(move || {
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

fn setup(client: Client, reveal: Memo<f32>) -> Sidebar {
	let source = source(client);
	let sidebar = Sidebar {
		reveal,
		canvas_width: prelude::signal(RAIL),
		client,
		owner: Owner::current(),
		current: prelude::element_ref(),
		current_pin: prelude::element_ref(),
		project_target: prelude::element_ref(),
		source,
		receipts: receipts::Receipts::observe(client, source),
		clock: prelude::signal(model::now()),
		pinned: prelude::signal(None),
		saving_pin: prelude::signal(false),
		projects: prelude::signal(HashSet::new()),
		open: prelude::signal([false, true, true]),
		preferences: prelude::signal(options::load()),
		parked: prelude::computed(move || parked_projects(client)),

		draft: prelude::computed(move || {
			client.selected.get().is_none()
				&& (client.draft.with(|d| !d.is_empty())
					|| client.composer.has_attachments_or_references())
		}),
	};

	prelude::effect(move || {
		let source = sidebar.source.get();

		sidebar.pinned.set(None);
		sidebar.saving_pin.set(false);

		if source.is_some() {
			sidebar.pins(None);
		}
	});
	prelude::effect(move || {
		let Some(id) = client.browser.reveal_project.get() else { return };

		client.collapsed.set(false);

		sidebar.open.update(|groups| groups[Group::Projects as usize] = true);

		sidebar.projects.update(|folders| {
			folders.insert(id.clone());
		});

		prelude::request_animation_frame(move |_| {
			if client.browser.reveal_project.get_untracked().as_ref() == Some(&id) {
				reveal_row(sidebar.project_target);

				client.browser.reveal_project.set(None);
			}
		});
	});

	let location = prelude::computed(move || {
		let selected = client.selected.get();
		let project = client.project.get();
		let Some(id) = selected else { return (None, project) };
		// A side chat is reached through its parent's directory entry.
		let Some(s) = client.snapshot.get() else { return (Some(id), project) };
		let source = s.side_chat_sources.get(&id).unwrap_or(&id);

		if s.assistant.is_conversation(source) {
			return (None, None);
		}

		let folder = s.projects.iter().find(|p| p.agent_ids.contains(source)).map(|p| p.id.clone());

		(Some(source.clone()), folder)
	});

	prelude::effect(move || {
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
			prelude::request_animation_frame(move |_| {
				let target = if sidebar.current_pin.node().is_some() {
					sidebar.current_pin
				} else {
					sidebar.current
				};

				reveal_row(target);
			});
		}
	});

	prelude::set_interval(Duration::from_secs(60), move || {
		sidebar.clock.set(model::now());

		if sidebar.open.get_untracked()[0] {
			sidebar.pins(None);
		}
	});

	sidebar
}

fn parked_projects(client: Client) -> HashSet<Option<String>> {
	let mut drafts = client.parked.with(|d| d.new_chats.clone());

	client.book.messages.with(|messages| {
		for message in messages.values() {
			if let AgentActionDto::NewConversation { project_id, .. } = &message.action
				&& message.state != DesktopMessageState::Sending
			{
				drafts.insert(project_id.as_ref().map(|id| id.as_str().to_owned()));
			}
		}
	});

	drafts
}

#[cfg(test)] mod layout_tests;
