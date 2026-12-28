//! A saved tab can be hidden locally. Only a confirmed temporary attachment can be discarded.
pub(crate) mod find;
mod options;
pub(crate) use options::{ConversationSettings, can_export, open_transcript};
use std::{cell::Cell, collections::HashSet};

use decodex_protocol::{
	AgentActionDto, AgentClient, AgentDispatchStateDto, AgentSnapshotDto, AgentWorkItemDto,
	AgentWorkKindDto, AgentWorkStatusDto, AttachedBranchesResult, EntityId, PromptForkBoundary,
	PromptForkPhase, WireText,
};
use nsh_base::{MenuButtonItem, menu_button};
use nsh_core::{
	RevealOptions, ScrollAlignment,
	prelude::{
		AccessibilityRole, AccessibilityState, Accessible, AnyElement, Bounds, ComponentBuilder,
		Element, ElementRef, FluentBuilder, Interactive, IntoElement, Memo, ParentElement, Points,
		ReadSignal, Resource, Rgba, SharedString, Signal, Styled, Text, View, computed, dynamic,
		each, effect, element_ref, global, next_frame, px, resource, rgb, rgba, scroll, signal,
		spawn, text, view, when,
	},
};

use crate::{
	Client,
	composer::voice,
	icon,
	motion::extent,
	settings::{ink, muted, palette, reduced_motion, shortcut_label},
};

const MAX_TAB_WIDTH: f32 = 156.;
const REVEAL_MS: f32 = 200.;

#[derive(Clone, PartialEq, Eq)]
struct Target {
	work: EntityId,
	thread: WireText,
}

impl Target {
	fn of(item: &AgentWorkItemDto) -> Option<Self> {
		Some(Self {
			work: EntityId::new(&item.id).ok()?,
			thread: WireText::new(item.codex_thread_id.as_deref()?).ok()?,
		})
	}
}

fn visible<'a>(snapshot: &'a AgentSnapshotDto, work: &str) -> Option<&'a AgentWorkItemDto> {
	if snapshot.archived_work_ids.contains(work) {
		return None;
	}
	snapshot.work_items.iter().find(|item| item.id == work)
}

/// Independent of titles, live turns and selection within the same family.
#[derive(Clone, PartialEq, Eq)]
struct Family {
	runtime: EntityId,
	main: Target,
	children: Vec<Target>,
}

impl Family {
	fn source(snapshot: &AgentSnapshotDto, selected: &str) -> Option<Target> {
		visible(snapshot, selected)?.codex_thread_id.as_ref()?;
		let root = snapshot.side_chat_sources.get(selected).map_or(selected, String::as_str);
		let item = visible(snapshot, root)?;
		if item.kind != AgentWorkKindDto::Manager
			&& !(item.kind == AgentWorkKindDto::Goal && item.parent_goal_id.is_none())
			&& snapshot.assistant.agent_id.as_deref() != Some(root)
			&& !snapshot.agents.iter().any(|agent| agent.id == root)
		{
			return None;
		}
		Target::of(item)
	}

	fn selected(snapshot: &AgentSnapshotDto, selected: &str) -> Option<Self> {
		let runtime = snapshot.runtime_source.clone()?;
		let main = Self::source(snapshot, selected)?;
		let children = snapshot
			.side_chat_sources
			.iter()
			.filter(|(_, source)| source.as_str() == main.work.as_str())
			.filter_map(|(id, _)| Target::of(visible(snapshot, id)?))
			.collect();
		Some(Self { runtime, main, children })
	}

	fn branches(&self, result: AttachedBranchesResult) -> Option<Branches> {
		let AttachedBranchesResult::Available { branches, truncated } = result else { return None };
		let receipts = branches
			.into_iter()
			.filter(|r| {
				r.work_id == self.main.work
					&& r.thread_id == self.main.thread
					&& r.boundary.is_side_chat()
			})
			.map(|r| {
				let target = r
					.target_thread_id
					.map(|thread| Target { work: r.target_work_id, thread })
					.filter(|target| {
						r.phase == PromptForkPhase::Forked && self.children.contains(target)
					});
				let kind = if r.boundary == PromptForkBoundary::TemporarySideChat {
					Kind::Temporary
				} else {
					Kind::Saved
				};
				Receipt { target, kind, phase: r.phase }
			})
			.collect();
		Some(Branches { receipts, truncated })
	}
}

struct Branches {
	receipts: Vec<Receipt>,
	truncated: bool,
}

// Keep incomplete attempts visible for recovery. Only a matching saved attachment can be opened.
struct Receipt {
	target: Option<Target>,
	kind: Kind,
	phase: PromptForkPhase,
}

impl Receipt {
	fn tab<'a>(&self, tabs: &'a [Tab]) -> Option<&'a Tab> {
		let target = self.target.as_ref()?;
		tabs.iter().find(|tab| &tab.target == target && tab.kind == self.kind)
	}

	fn message(&self) -> &'static str {
		match self.phase {
			PromptForkPhase::Uncertain =>
				"This side chat may already exist. Refresh to check its status and avoid creating a duplicate.",
			PromptForkPhase::Acknowledged =>
				"Codex created this side chat. Refresh to check whether it is ready to open.",
			PromptForkPhase::Rejected =>
				"Could not create the side chat. Your original conversation is unchanged.",
			PromptForkPhase::Forked =>
				"Side chat unavailable. If it was archived, restore it from Archived.",
		}
	}
}

#[derive(Clone, PartialEq, Eq)]
struct Tab {
	runtime: EntityId,
	target: Target,
	label: String,
	active: bool,
	running: bool,
	status: Option<&'static str>,
	visible: bool,
	kind: Kind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
	Main,
	Saved,
	Temporary,
}

impl Tab {
	fn new(
		snapshot: &AgentSnapshotDto,
		target: &Target,
		kind: Kind,
		selected: &str,
		open: &HashSet<String>,
	) -> Option<Self> {
		let item = visible(snapshot, target.work.as_str())?;
		if item.codex_thread_id.as_deref() != Some(target.thread.as_str()) {
			return None;
		}
		let label = match kind {
			Kind::Main if snapshot.assistant.agent_id.as_ref() == Some(&item.id) =>
				"Assistant".into(),
			Kind::Main if item.parent_goal_id.is_some() => recipient(snapshot, item),
			Kind::Main => "Main".into(),
			_ => snapshot
				.conversation_titles
				.get(target.thread.as_str())
				.unwrap_or(&item.title)
				.clone(),
		};
		let status = match item.dispatch_state {
			AgentDispatchStateDto::Dispatching => Some("Starting"),
			AgentDispatchStateDto::Running => Some("Running"),
			AgentDispatchStateDto::Unknown => Some("Needs attention"),
			AgentDispatchStateDto::Idle if item.status == AgentWorkStatusDto::Resolved => None,
			AgentDispatchStateDto::Idle
				if snapshot.dependencies.iter().any(|link| {
					link.work_item_id == item.id
						&& snapshot.work_items.iter().any(|other| {
							other.id == link.depends_on_id
								&& (other.dispatch_state != AgentDispatchStateDto::Idle
									|| other.status != AgentWorkStatusDto::Resolved)
						})
				}) =>
				Some("Blocked"),
			AgentDispatchStateDto::Idle if item.status == AgentWorkStatusDto::UserDecision =>
				Some("Needs you"),
			AgentDispatchStateDto::Idle => None,
		};
		Some(Self {
			runtime: snapshot.runtime_source.clone()?,
			target: target.clone(),
			label,
			active: item.id == selected,
			running: item.active_turn_id.is_some()
				|| item.dispatch_state != AgentDispatchStateDto::Idle,
			status,
			visible: kind != Kind::Saved || item.id == selected || open.contains(&item.id),
			kind,
		})
	}

	fn title(&self) -> String {
		if self.kind == Kind::Temporary {
			format!("{} (temporary)", self.label)
		} else {
			self.label.clone()
		}
	}

	fn mutation(&self) -> Option<AgentActionDto> {
		let work_id = self.target.work.clone();
		let thread_id = self.target.thread.clone();
		match self.kind {
			Kind::Temporary => Some(AgentActionDto::CloseSideChat { work_id, thread_id }),
			Kind::Saved if !self.running =>
				Some(AgentActionDto::ArchiveConversation { work_id, thread_id }),
			_ => None,
		}
	}
}

#[derive(Clone, Default)]
struct OpenTabs {
	runtime: Option<EntityId>,
	ids: HashSet<String>,
}

/// Keep the selected tab and its parent bound to the same native threads until the fork returns.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct SideChatSource {
	runtime: EntityId,
	selected: Target,
	main: Target,
}

impl SideChatSource {
	pub(crate) fn current(client: Client) -> Option<Self> {
		let snapshot = client.snapshot.get()?;
		let selected = client.selected.get()?;
		if snapshot.connection_initializing {
			return None;
		}
		Some(Self {
			runtime: snapshot.runtime_source.clone()?,
			selected: Target::of(visible(&snapshot, &selected)?)?,
			main: Family::source(&snapshot, &selected)?,
		})
	}

	pub(crate) fn action(&self, target_work_id: EntityId) -> AgentActionDto {
		AgentActionDto::OpenSideChat {
			work_id: self.main.work.clone(),
			thread_id: self.main.thread.clone(),
			target_work_id,
		}
	}
}

pub(crate) fn creation_source(client: Client) -> Option<SideChatSource> {
	if !client.connected.get()
		|| client.busy.get()
		|| voice::active(client)
		|| crate::composer::blocked(client)
	{
		return None;
	}
	SideChatSource::current(client)
}

pub(crate) fn can_create(client: Client) -> bool {
	creation_source(client).is_some()
}

#[derive(Clone, Copy)]
struct Strip {
	client: Client,
	family: Memo<Option<Family>>,
	tabs: Memo<Vec<Tab>>,
	open: Signal<OpenTabs>,
	ready: Memo<bool>,
	opening: Signal<bool>,
	inspecting: Signal<bool>,
	branches: Resource<(Family, Branches), ()>,
}

pub(crate) fn panel(client: Client) -> impl IntoElement {
	let family = computed(move || {
		if !client.connected.get() {
			return None;
		}
		Family::selected(client.snapshot.get()?.as_ref(), &client.selected.get()?)
	});
	let open = global::<OpenTabs>();
	let ready = computed(move || can_create(client));
	let opening = signal(false);
	effect(move || {
		if !client.busy.get() {
			opening.set(false);
		}
	});
	let runtime = computed(move || client.snapshot.get()?.runtime_source.clone());
	effect(move || {
		let Some(runtime) = runtime.get() else { return };
		let work = client.selected.get();
		open.update(|open| {
			if open.runtime.as_ref() != Some(&runtime) {
				open.ids.clear();
				open.runtime = Some(runtime);
			}
			if let Some(work) = work {
				open.ids.insert(work);
			}
		});
	});
	// Do not read history for an ordinary chat until the user asks. The settings
	// panel and the tab strip use the same receipts and refresh together.
	let inspecting = signal(false);
	let branches = resource(
		move || {
			Some((
				client.profile.get()?,
				family.get().filter(|f| !f.children.is_empty() || inspecting.get())?,
			))
		},
		|(profile, current), _| async move {
			let work = current.main.work.clone();
			let response = crate::background(async move {
				AgentClient::new(profile).attached_branches(work).await
			})
			.await
			.map_err(|_| ())?
			.map_err(|_| ())?;
			let children = current.branches(response).ok_or(())?;
			Ok((current, children))
		},
	);
	let tabs = computed(move || {
		let (Some(current), Some(snapshot), Some(selected)) =
			(family.get(), client.snapshot.get(), client.selected.get())
		else {
			return Vec::new();
		};
		let tab = |target: &Target, kind| {
			open.with(|open| Tab::new(&snapshot, target, kind, &selected, &open.ids))
		};
		let Some(main) = tab(&current.main, Kind::Main) else { return Vec::new() };
		let mut result = vec![main];

		branches.with(|data| {
			if let Some((loaded, children)) = data
				&& *loaded == current
			{
				// The service returns newest first. Keep tab positions stable when another is
				// created.
				result.extend(
					children
						.receipts
						.iter()
						.rev()
						.filter_map(|record| tab(record.target.as_ref()?, record.kind)),
				);
			}
		});
		result
	});
	let strip = Strip { client, family, tabs, open, branches, ready, opening, inspecting };
	header(strip)
}

// A delegated conversation can have neither a row in the sidebar nor a
// side-chat tab. Name its recipient in the same space as the tabs.
fn recipient(snapshot: &AgentSnapshotDto, item: &AgentWorkItemDto) -> String {
	let name = crate::work::actor_title(snapshot, item);
	match snapshot.agent_slots.get(&item.id) {
		Some(n) => format!("A{n} {name}"),
		None => name.to_owned(),
	}
}

// "Main" only distinguishes a conversation from a side chat. Until another
// tab is open, the actual title helps identify a chat reopened from search.
fn single_title(snapshot: &AgentSnapshotDto, tabs: &[Tab]) -> Option<String> {
	let mut shown = tabs.iter().filter(|tab| tab.visible);
	let tab = shown.next()?;
	if !tab.active || tab.kind != Kind::Main || shown.next().is_some() {
		return None;
	}
	let item = visible(snapshot, tab.target.work.as_str())?;
	if item.parent_goal_id.is_some() || snapshot.assistant.agent_id.as_ref() == Some(&item.id) {
		return Some(tab.label.clone());
	}
	let title = snapshot
		.conversation_titles
		.get(tab.target.thread.as_str())
		.filter(|s| !s.trim().is_empty())
		.unwrap_or(&item.title)
		.trim();
	Some(if title.is_empty() || title == item.id || title == tab.target.thread.as_str() {
		"Chat".into()
	} else {
		title.lines().next().unwrap_or_default().to_owned()
	})
}

fn header(strip: Strip) -> impl IntoElement {
	let client = strip.client;
	let compact = signal(false);
	let target = computed(move || {
		let selected = client.selected.get()?;
		let snapshot = client.snapshot.get()?;
		let work = visible(&snapshot, &selected)?;
		Some((Target::of(work)?, snapshot.runtime_source.clone()?))
	});
	let standalone = computed(move || {
		if strip.family.get().is_some() {
			return None;
		}
		let snapshot = client.snapshot.get()?;
		let item = visible(&snapshot, &client.selected.get()?)?;
		Some(recipient(&snapshot, item))
	});
	let adopt = computed(move || {
		let work = client.selected.get()?;
		let snapshot = client.snapshot.get()?;
		can_adopt(&snapshot, &work).then_some(work)
	});
	view()
		.w_full()
		.min_w_0()
		.flex_none()
		.child(when(
			move || target.get().is_some(),
			move || {
				view()
					.test_id("conversation-header")
					.w_full()
					.h(|| px(crate::settings::control_size(35.) + 5.))
					.pt(px(4.))
					.px(px(16.))
					.flex_none()
					.flex_row()
					.items_center()
					.gap(px(8.))
					.border_b(px(1.))
					.border_color(divider)
					.on_layout(move |frame: &Bounds<Points>| {
						compact.set(frame.size.width < px(320.))
					})
					.child(
						view()
							.flex_1()
							.min_w_0()
							.child(when(
								move || strip.tabs.with(|tabs| !tabs.is_empty()),
								move || strip.bar(compact),
							))
							.child(dynamic(move || {
								standalone.get().map(|name| {
									caption(&name, 12., ink())
										.truncate()
										.test_id("conversation-recipient")
								})
							})),
					)
					.child(dynamic(move || adopt.get().map(|id| adoption(client, id))))
					.child(when(
						move || strip.family.get().is_some(),
						move || options::button(strip),
					))
					.child(panel_controls(client))
			},
		))
		.child(find::panel(client, move |cursor| client.older(&cursor)))
}

fn divider() -> Rgba {
	rgba(if crate::dark() { 0xffffff10 } else { 0x252c3910 })
}

fn panel_controls(client: Client) -> View {
	let expanded = computed(crate::workspace::chat_expanded);
	let phase = extent(move || if expanded.get() { 1. } else { 0. }, REVEAL_MS);
	let active = computed(move || find::active(client));
	let button = |title: String| {
		control(title)
			.size(px(24.))
			.flex_none()
			.opacity(0.96_f32)
			.transition_opacity()
			.duration(|| if reduced_motion() { 0. } else { REVEAL_MS })
			.ease_out()
			.hover(|v| v.opacity(1.).bg(hover()))
			.active(|v| v.opacity(0.90))
	};
	view()
		.test_id("conversation-pane-controls")
		.flex_row()
		.flex_none()
		.items_center()
		.h(px(28.))
		.gap(px(6.))
		.child(dynamic(move || {
			button(format!("Find in conversation ({})", shortcut_label("mod+f")))
				.test_id("conversation-find-open")
				.accessibility_state(move || AccessibilityState {
					expanded: Some(active.get()),
					..Default::default()
				})
				.on_press(move || find::open(client))
				.child(icon("activity-search", 16., muted))
		}))
		.child(dynamic(move || {
			let label = if expanded.get() { "Restore layout" } else { "Expand conversation" };
			button(label.into())
				.test_id("chat-expand")
				.accessibility_state(AccessibilityState {
					expanded: Some(expanded.get()),
					..Default::default()
				})
				.on_press(move || crate::workspace::toggle_chat_expansion(client))
				.child(
					view()
						.relative()
						.size(px(16.))
						.child(
							view()
								.absolute()
								.inset_0()
								.opacity(move || 1_f32 - phase.get())
								.child(icon("expand", 16., muted)),
						)
						.child(
							view().absolute().inset_0().opacity(move || phase.get()).child(icon(
								"restore",
								16.,
								muted(),
							)),
						),
				)
		}))
}

fn can_adopt(snapshot: &AgentSnapshotDto, work: &str) -> bool {
	snapshot.assistant.agent_id.as_deref() != Some(work)
		&& !snapshot.archived_work_ids.contains(work)
		&& snapshot.agents.iter().any(|agent| agent.id == work)
}

fn adoption(client: Client, id: String) -> View {
	control("Choose a conversation for this agent to manage")
		.test_id("conversation-thread-relationship")
		.h(|| px(crate::settings::control_size(24.)))
		.px(px(8.))
		.rounded(px(5.))
		.bg(rgba((ink() << 8) | 0x06))
		.border(px(0.5))
		.border_color(divider)
		.on_press(move || crate::sidebar::adopt(client, id.clone()))
		.child(caption("Adopt", 11.5, ink()))
}

impl Strip {
	fn select(self, tab: &Tab) {
		if self.tabs.with_untracked(|current| current.contains(tab)) {
			self.client.open(tab.target.work.as_str().into());
		}
	}

	fn hide(self, tab: &Tab) {
		if tab.kind == Kind::Temporary {
			self.mutate(tab);
		} else if tab.kind == Kind::Saved {
			if tab.active
				&& let Some(family) = self.family.get_untracked()
			{
				self.client.open(family.main.work.as_str().into());
			}
			self.open.update(|set| {
				set.ids.remove(tab.target.work.as_str());
			});
		}
	}

	fn mutate(self, tab: &Tab) {
		if self.ready.get()
			&& self.tabs.with_untracked(|tabs| tabs.contains(tab))
			&& let Some(action) = tab.mutation()
		{
			self.client.action(action);
		}
	}

	fn bar(self, compact: Signal<bool>) -> View {
		let title = computed(move || {
			let snapshot = self.client.snapshot.get()?;
			self.tabs.with(|tabs| single_title(&snapshot, tabs))
		});
		view()
			.flex_row()
			.items_center()
			.min_w_0()
			.h(|| px(crate::settings::control_size(35.)))
			.gap(px(5.))
			.child(
				when(
					move || title.with(Option::is_some),
					move || {
						view()
							.flex_row()
							.flex_1()
							.min_w_0()
							.items_center()
							.gap(px(5.))
							.child(dynamic(move || {
								self.tabs.with(|tabs| tabs.first()?.status.map(indicator))
							}))
							.child(
								text(move || title.get().unwrap_or_default())
									.role(AccessibilityRole::Header)
									.test_id("conversation-title")
									.text_size(px(13.))
									.font_weight(nsh_core::prelude::FontWeight::MEDIUM)
									.text_color(|| rgb(ink()))
									.truncate()
									.min_w_0()
									.flex_shrink(1.),
							)
					},
				)
				.otherwise(move || self.tab_list()),
			)
			.child(dynamic(move || self.actions(compact.get(), title.with(Option::is_some))))
	}

	fn tab_list(self) -> impl IntoElement {
		let selected = element_ref();
		let width = Cell::new(None);
		scroll()
			.test_id("conversation-tabs")
			.horizontal()
			.scrollbar(false)
			.min_w_0()
			.flex_shrink(1.)
			.h(|| px(crate::settings::control_size(35.)))
			.on_layout(move |frame: &Bounds<Points>| {
				let next = frame.size.width;
				if width.replace(Some(next)).is_none_or(|before| next < before) {
					reveal(selected);
				}
			})
			.child(
				view()
					.flex_row()
					.items_center()
					.h(|| px(crate::settings::control_size(35.)))
					.gap(px(2.))
					.role(AccessibilityRole::Tablist)
					.label("Conversation and side chats")
					.child(each(
						move || self.tabs.get(),
						|tab: &Tab| {
							(
								tab.runtime.clone(),
								tab.target.work.clone(),
								tab.target.thread.clone(),
							)
						},
						move |tab, _| self.revealing_tab(tab, selected),
					)),
			)
	}

	fn actions(self, compact: bool, single: bool) -> View {
		let ready = self.ready.get();
		let opening = self.opening.get();
		let tabs = self.tabs.get();
		let label_new = opening && !compact;
		let show_menu = tabs.len() > 1 || self.branches.error().is_some();
		view()
			.flex_row()
			.flex_none()
			.items_center()
			.when(ready || opening, |group| {
				group.child(
					control(format!("New temporary side chat ({})", shortcut_label("mod+alt+s")))
						.test_id("new-side-chat")
						.h(|| px(crate::settings::control_size(24.)))
						.flex_none()
						.when(label_new, |v| v.px(px(6.)))
						.when(!label_new, |v| v.w(px(24.)))
						.gap(px(3.))
						.disabled(!ready)
						.opacity(if ready { 1_f32 } else { 0.35 })
						.on_press(move || {
							if self.ready.get() {
								self.client.ask_in_side_chat("");
								self.opening.set(self.client.busy.get_untracked());
							}
						})
						.child(if single {
							icon("ask-side-chat", 16., muted)
						} else {
							icon("plus", 12., muted)
						})
						.when(label_new, |v| v.child(caption("Opening…", 11.5, muted()))),
				)
			})
			.when(show_menu, |group| group.child(self.menu(tabs, compact || single, ready)))
	}

	// Keep the clip keyed by the attachment. Selection, title and status changes must
	// not restart the reveal, and a reopened saved tab can reverse a pending close.
	fn revealing_tab(self, row: ReadSignal<Tab>, selected: ElementRef) -> impl IntoElement {
		let main = row.with_untracked(|tab| tab.kind == Kind::Main);
		let visible = signal(main);
		let width = extent(move || if visible.get() { MAX_TAB_WIDTH } else { 0. }, REVEAL_MS);
		effect(move || {
			let tab = row.get();
			visible.set(tab.visible);
			if tab.active {
				spawn(async move {
					next_frame().await;
					reveal(selected);
				});
			}
		});
		when(
			move || visible.get() || width.get() > 0.,
			move || {
				view()
					.h(|| px(crate::settings::control_size(35.)))
					.flex_none()
					.flex_row()
					.items_center()
					.overflow_hidden()
					.max_w(move || px(width.get()))
					.on_layout(move |_: &Bounds<Points>| {
						if row.with_untracked(|tab| tab.active) {
							reveal(selected);
						}
					})
					.child(dynamic(move || self.tab(row.get(), selected)))
			},
		)
	}

	fn tab(self, tab: Tab, selected: ElementRef) -> View {
		let id = tab.target.work.as_str().to_owned();
		let temporary = tab.kind == Kind::Temporary;
		let close = tab.kind != Kind::Main;
		let active = tab.active;
		let mut button = control(tab.title())
			.role(AccessibilityRole::Tab)
			.test_id(&format!("conversation-tab-{id}"))
			.accessibility_state(AccessibilityState { selected: active, ..Default::default() })
			.rounded(px(7.))
			.min_w_0()
			.flex_shrink(1.)
			.h(|| px(crate::settings::control_size(27.)))
			.pl(px(8.))
			.pr(px(if close { 7. } else { 8. }))
			.gap(px(7.))
			.on_press(move || self.client.open(id.clone()));
		if temporary {
			button = button.child(caption("Temporary", 10.5, muted()).flex_none());
		}
		let title = view()
			.min_w_0()
			.flex_shrink(1.)
			.flex_row()
			.items_center()
			.gap(px(4.))
			.child(tab.status.map(indicator))
			.child(
				caption(&tab.label, 10.5, if active { ink() } else { muted() })
					.test_id(&format!("tab-title-header-{}", tab.target.work.as_str()))
					.min_w_0()
					.flex_shrink(1.)
					.truncate(),
			);
		if let Some(status) = tab.status {
			button = button.label(format!("{} ({status})", tab.title()));
		}
		let mut result = view()
			.flex_row()
			.items_center()
			.max_w(px(MAX_TAB_WIDTH))
			.flex_none()
			.rounded(px(7.))
			.when(active, |v| v.element_ref(&selected).bg(selected_fill()))
			.child(button.child(title));
		if close {
			let action = if temporary { "Discard temporary side chat" } else { "Hide tab" };
			result = result.child(
				control(format!("{action} ({})", tab.label))
					.test_id(&format!("conversation-close-{}", tab.target.work.as_str()))
					.size(px(16.))
					.mr(px(8.))
					.rounded(px(4.))
					.flex_none()
					.opacity(if active { 0.7_f32 } else { 0.4 })
					.hover(|s| s.opacity(1.).bg(hover()))
					.disabled(move || temporary && !self.ready.get())
					.on_press(move || self.hide(&tab))
					.child(icon("close", 10., if active { ink() } else { muted() })),
			);
		}
		result
	}

	fn menu(self, tabs: Vec<Tab>, compact: bool, ready: bool) -> AnyElement {
		let mut items: Vec<_> = tabs
			.iter()
			.map(|tab| {
				let verb = if tab.visible { "Open" } else { "Reopen" };
				MenuButtonItem::new(
					format!("open:{}", tab.target.work.as_str()),
					format!("{verb} {}", tab.title()),
				)
				.checked(tab.active)
			})
			.collect();
		if self.branches.error().is_some() {
			items.push(MenuButtonItem::new("retry", "Retry loading side chats"));
		}
		let saved: Vec<_> = tabs
			.iter()
			.filter(|tab| tab.kind == Kind::Saved)
			.map(|tab| {
				MenuButtonItem::new(
					format!("archive:{}", tab.target.work.as_str()),
					format!("Archive {}", tab.label),
				)
				.disabled(!ready || tab.running)
			})
			.collect();
		if !saved.is_empty() {
			items.push(MenuButtonItem::section("", saved));
		}
		items.push(MenuButtonItem::section("", [MenuButtonItem::new("browse", "View Archived")]));
		menu_button()
			.items(items)
			.accessibility_label("Side chats")
			.test_id("side-chats-menu")
			.flex_row()
			.items_center()
			.flex_none()
			.h(|| px(crate::settings::control_size(24.)))
			.justify_center()
			.when(!compact, |v| v.px(px(6.)))
			.when(compact, |v| v.w(px(24.)))
			.gap(px(3.))
			.rounded(px(5.))
			.cursor_pointer()
			.hover(|s| s.bg(hover()))
			.focus_visible(|s| s.bg(hover()))
			.when(!compact, |v| v.child(caption("Side chats", 11.5, muted())))
			.child(icon(if compact { "navigation-chats" } else { "chevron-down" }, 12., muted))
			.on_select(move |id: &SharedString| {
				if id == "browse" {
					return crate::sidebar::archive(self.client);
				}
				if id == "retry" {
					return self.branches.refetch();
				}
				let Some((verb, id)) = id.split_once(':') else { return };
				let Some(tab) = tabs.iter().find(|t| t.target.work.as_str() == id) else { return };
				match verb {
					"open" => self.select(tab),
					"archive" if tab.kind == Kind::Saved => self.mutate(tab),
					_ => {},
				}
			})
			.into_element()
	}
}

fn reveal(tab: ElementRef) {
	tab.reveal(RevealOptions::default().horizontal(ScrollAlignment::Nearest));
}

fn selected_fill() -> Rgba {
	rgba(palette().control_selected_fill)
}

fn indicator(status: &'static str) -> View {
	let dot = view().size(px(5.)).rounded_full().flex_none();
	if !matches!(status, "Starting" | "Running") {
		return dot.bg(|| rgb(palette().status_warning));
	}
	let intensity = signal(1_f32);
	effect(move || {
		if reduced_motion() {
			intensity.set(1.);
			return;
		}
		spawn(async move {
			let start = std::time::Instant::now();
			loop {
				let seconds = next_frame().await.saturating_duration_since(start).as_secs_f32();
				intensity.set(0.82 + 0.18 * (seconds * std::f32::consts::TAU / 2.4).cos());
			}
		});
	});
	dot.bg(|| rgb(palette().status_info)).opacity(move || intensity.get())
}

fn control(label: impl Into<String>) -> View {
	let label = label.into();
	control_button(label.clone()).tooltip(crate::overlay::hint(label))
}

fn control_button(label: String) -> View {
	view()
		.role(AccessibilityRole::Button)
		.label(label)
		.focusable(true)
		.cursor_pointer()
		.flex_row()
		.items_center()
		.justify_center()
		.rounded(px(5.))
		.hover(|s| s.bg(hover()))
		.focus_visible(|s| s.bg(hover()))
		.active(|s| s.bg(rgba(0x8090ab33)))
}

fn caption(label: &str, size: f32, color: u32) -> Text {
	text(label.to_owned())
		.text_color(rgb(color))
		.text_size(px(size))
		.line_height(px(17.))
		.number_of_lines(1)
}

fn hover() -> Rgba {
	rgba(if crate::dark() { 0xffffff0c } else { 0x252c390c })
}
#[cfg(test)]
mod tests {
	use super::{Family, Kind, Tab, Target};
	use decodex_protocol::{
		AgentActionDto, AgentDependencyDto, AgentDispatchStateDto, AgentSnapshotDto,
		AgentWorkItemDto, AgentWorkKindDto, AgentWorkStatusDto, AttachedBranchesResult, EntityId,
		PromptForkBoundary, PromptForkPhase, PromptForkStatus, WireText,
	};

	fn snapshot() -> AgentSnapshotDto {
		let item = |name: &str| AgentWorkItemDto {
			id: name.into(),
			title: format!("Agent {name}"),
			codex_thread_id: Some(format!("thread-{name}")),
			parent_goal_id: None,
			active_turn_id: None,
			kind: AgentWorkKindDto::Manager,
			status: AgentWorkStatusDto::Open,
			dispatch_state: AgentDispatchStateDto::Idle,
			next_check_at_micros: None,
			created_at_micros: 1,
			updated_at_micros: 1,
		};
		AgentSnapshotDto {
			assistant: Default::default(),
			agents: Default::default(),
			guardian: Default::default(),
			work_status: Default::default(),
			pending_questions: Default::default(),
			archived_work_ids: Default::default(),
			side_chat_sources: Box::new([("side".into(), "source".into())].into()),
			agent_slots: Default::default(),
			conversation_titles: Box::new([("thread-side".into(), "Venue research".into())].into()),
			assignment_previews: Default::default(),
			unread_threads: Default::default(),
			context_references: Default::default(),
			connection_initializing: false,
			runtime_source: EntityId::new("account-a").ok(),
			model_catalog_revision: None,
			projects: vec![],
			work_items: vec![item("source"), item("side")],
			dependencies: vec![],
			pending_events: vec![],
		}
	}

	#[test]
	fn idle_tabs_reserve_the_status_dot_only_for_attention() {
		let mut snapshot = snapshot();
		let source = Target::of(&snapshot.work_items[0]).unwrap();
		let status = |snapshot: &AgentSnapshotDto| {
			Tab::new(snapshot, &source, Kind::Main, "source", &Default::default()).unwrap().status
		};
		snapshot.work_items[0].active_turn_id = Some("previous".into());
		assert_eq!(status(&snapshot), None);
		snapshot.dependencies.push(AgentDependencyDto {
			work_item_id: "source".into(),
			depends_on_id: "side".into(),
		});
		assert_eq!(status(&snapshot), Some("Blocked"));
		snapshot.work_items[1].status = AgentWorkStatusDto::Resolved;
		assert_eq!(status(&snapshot), None);
		snapshot.work_items[0].status = AgentWorkStatusDto::UserDecision;
		assert_eq!(status(&snapshot), Some("Needs you"));
		snapshot.work_items[0].dispatch_state = AgentDispatchStateDto::Running;
		assert_eq!(status(&snapshot), Some("Running"));
	}

	#[test]
	fn tabs_require_matching_source_target_and_native_attachment() {
		let mut snapshot = snapshot();
		let family = Family::selected(&snapshot, "source").expect("main");
		assert!(Family::selected(&snapshot, "side").as_ref() == Some(&family));
		let side = Target::of(&snapshot.work_items[1]).expect("target");
		let receipt = PromptForkStatus {
			work_id: family.main.work.clone(),
			thread_id: family.main.thread.clone(),
			target_work_id: side.work.clone(),
			target_thread_id: Some(side.thread.clone()),
			boundary: PromptForkBoundary::TemporarySideChat,
			review_token: WireText::new("review").expect("token"),
			model_provider: None,
			phase: PromptForkPhase::Forked,
			edit_receipt_id: None,
		};
		let attached =
			|branch| AttachedBranchesResult::Available { branches: vec![branch], truncated: false };
		let confirmed = family.branches(attached(receipt.clone())).expect("available");

		let tabs =
			[Tab::new(&snapshot, &side, Kind::Temporary, "source", &Default::default()).unwrap()];
		assert_eq!(confirmed.receipts.len(), 1);
		assert!(confirmed.receipts[0].tab(&tabs).is_some());
		assert!(
			confirmed.receipts[0].tab(&[Tab { kind: Kind::Saved, ..tabs[0].clone() }]).is_none()
		);
		for other in [
			PromptForkStatus { boundary: PromptForkBoundary::BeforeInput, ..receipt.clone() },
			PromptForkStatus { work_id: EntityId::new("unrelated").unwrap(), ..receipt.clone() },
			PromptForkStatus { thread_id: WireText::new("other").unwrap(), ..receipt.clone() },
		] {
			assert!(family.branches(attached(other)).unwrap().receipts.is_empty());
		}
		for (phase, expected) in [
			(PromptForkPhase::Uncertain, "may already exist"),
			(PromptForkPhase::Acknowledged, "ready to open"),
			(PromptForkPhase::Rejected, "unchanged"),
			(PromptForkPhase::Forked, "Archived"),
		] {
			let attempt = PromptForkStatus { phase, target_thread_id: None, ..receipt.clone() };
			let history = family.branches(attached(attempt)).unwrap();
			assert_eq!(history.receipts.len(), 1);
			assert!(history.receipts[0].message().contains(expected));
			assert!(history.receipts[0].tab(&tabs).is_none());
		}
		for bad in [
			PromptForkStatus { phase: PromptForkPhase::Uncertain, ..receipt.clone() },
			PromptForkStatus { target_thread_id: WireText::new("other").ok(), ..receipt.clone() },
		] {
			assert!(family.branches(attached(bad)).unwrap().receipts[0].tab(&tabs).is_none());
		}
		snapshot.runtime_source = EntityId::new("account-b").ok();
		assert!(Family::selected(&snapshot, "side").as_ref() != Some(&family));
		snapshot.archived_work_ids.insert("side".into());
		assert!(Family::selected(&snapshot, "side").is_none());
		let main = Family::selected(&snapshot, "source").unwrap();
		assert!(main.children.is_empty());
		let archived = main.branches(attached(receipt)).unwrap();
		assert!(archived.receipts[0].tab(&tabs).is_none());
		assert!(archived.receipts[0].message().contains("Archived"));
	}

	#[test]
	fn a_standalone_task_names_the_recipient_without_creating_side_chats() {
		let mut snapshot = snapshot();
		let item = &mut snapshot.work_items[0];
		item.parent_goal_id = Some("project".into());
		item.kind = AgentWorkKindDto::Task;
		item.title = "Station data".into();
		assert!(Family::selected(&snapshot, "source").is_none());
		let caption = |s: &AgentSnapshotDto| super::recipient(s, &s.work_items[0]);
		assert_eq!(caption(&snapshot), "Station data");
		snapshot.agent_slots.insert("source".into(), 3);
		assert_eq!(caption(&snapshot), "A3 Station data");
	}

	#[test]
	fn saved_chats_reopen_and_only_temporary_tabs_can_be_discarded() {
		let mut snapshot = snapshot();
		let source = Target::of(&snapshot.work_items[0]).expect("main");
		let side = Target::of(&snapshot.work_items[1]).expect("side");
		let none = Default::default();
		let main = Tab::new(&snapshot, &source, Kind::Main, "source", &none).expect("main");
		assert_eq!(main.label, "Main");
		assert!(main.active && main.mutation().is_none());
		let hidden = Tab::new(&snapshot, &side, Kind::Saved, "source", &none).expect("saved");
		assert!(!hidden.visible);
		snapshot.conversation_titles.insert(source.thread.as_str().into(), "行程安排".into());
		assert_eq!(
			super::single_title(&snapshot, &[main.clone(), hidden.clone()]).as_deref(),
			Some("行程安排")
		);
		assert_eq!(hidden.label, "Venue research");
		assert!(
			matches!(hidden.mutation(), Some(AgentActionDto::ArchiveConversation {work_id, thread_id}) if work_id == side.work && thread_id == side.thread)
		);
		let open = ["side".to_owned()].into();
		assert!(
			Tab::new(&snapshot, &side, Kind::Saved, "source", &open).expect("reopened").visible
		);
		let temporary =
			Tab::new(&snapshot, &side, Kind::Temporary, "source", &none).expect("temporary");
		assert!(temporary.visible);
		assert!(super::single_title(&snapshot, &[main, temporary.clone()]).is_none());
		assert!(
			matches!(temporary.mutation(),Some(AgentActionDto::CloseSideChat {work_id, thread_id}) if work_id==side.work && thread_id==side.thread)
		);
		snapshot.assistant.agent_id = Some("source".into());
		assert_eq!(
			Tab::new(&snapshot, &source, Kind::Main, "side", &none).expect("assistant").label,
			"Assistant"
		);
		snapshot.work_items[1].active_turn_id = Some("running".into());
		assert!(
			Tab::new(&snapshot, &side, Kind::Saved, "side", &none)
				.expect("running")
				.mutation()
				.is_none()
		);
		snapshot.work_items[1].codex_thread_id = Some("replacement".into());
		assert!(Tab::new(&snapshot, &side, Kind::Temporary, "side", &none).is_none());
	}
}
