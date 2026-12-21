//! A saved tab can be hidden locally. Only a confirmed temporary attachment can be discarded.
pub(crate) mod find;
mod options;
use std::{cell::Cell, collections::HashSet};

use decodex_protocol::{
	AgentActionDto, AgentClient, AgentDispatchStateDto, AgentSnapshotDto, AgentWorkItemDto,
	AgentWorkKindDto, AttachedBranchesResult, EntityId, PromptForkBoundary, PromptForkPhase,
	WireText,
};
use nsh_base::{MenuButtonItem, menu_button};
use nsh_core::{
	RevealOptions, ScrollAlignment,
	prelude::{
		AccessibilityRole, AccessibilityState, Accessible, AnyElement, Bounds, ComponentBuilder,
		Element, ElementRef, FluentBuilder, FontWeight, Interactive, IntoElement, Memo,
		ParentElement, Points, Resource, Rgba, SharedString, Signal, Styled, Text, View, computed,
		dynamic, effect, element_ref, global, px, resource, rgb, rgba, scroll, signal, text, view,
		when,
	},
};

use crate::{
	Client,
	composer::voice,
	icon,
	settings::{ink, muted, shortcut_label},
};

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

	fn branches(&self, result: AttachedBranchesResult) -> Option<Vec<Branch>> {
		let AttachedBranchesResult::Available { branches, .. } = result else { return None };
		// The service returns newest first. Keep tab positions stable when another is created.
		Some(
			branches
				.into_iter()
				.rev()
				.filter_map(|branch| {
					if branch.work_id != self.main.work
						|| branch.thread_id != self.main.thread
						|| branch.phase != PromptForkPhase::Forked
						|| !branch.boundary.is_side_chat()
					{
						return None;
					}
					let target =
						Target { work: branch.target_work_id, thread: branch.target_thread_id? };
					self.children.contains(&target).then_some(Branch {
						target,
						temporary: branch.boundary == PromptForkBoundary::TemporarySideChat,
					})
				})
				.collect(),
		)
	}
}

#[derive(Clone, PartialEq, Eq)]
struct Branch {
	target: Target,
	temporary: bool,
}

#[derive(Clone, PartialEq, Eq)]
struct Tab {
	runtime: EntityId,
	target: Target,
	label: String,
	active: bool,
	running: bool,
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
			Kind::Main => "Main".into(),
			_ => snapshot
				.conversation_titles
				.get(target.thread.as_str())
				.unwrap_or(&item.title)
				.clone(),
		};
		Some(Self {
			runtime: snapshot.runtime_source.clone()?,
			target: target.clone(),
			label,
			active: item.id == selected,
			running: item.active_turn_id.is_some()
				|| item.dispatch_state != AgentDispatchStateDto::Idle,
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

pub(crate) fn can_create(client: Client) -> bool {
	if !client.connected.get() || client.busy.get() || voice::active(client) {
		return false;
	}
	let (Some(snapshot), Some(selected)) = (client.snapshot.get(), client.selected.get()) else {
		return false;
	};
	!snapshot.connection_initializing
		&& snapshot.runtime_source.is_some()
		&& Family::source(&snapshot, &selected).is_some()
}

#[derive(Clone, Copy)]
struct Strip {
	client: Client,
	family: Memo<Option<Family>>,
	tabs: Memo<Vec<Tab>>,
	open: Signal<OpenTabs>,
	ready: Memo<bool>,
	opening: Signal<bool>,
	branches: Resource<(Family, Vec<Branch>), ()>,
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
	let branches = resource(
		move || Some((client.profile.get()?, family.get().filter(|f| !f.children.is_empty())?)),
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
		let tab = |target, kind| {
			open.with(|open| Tab::new(&snapshot, target, kind, &selected, &open.ids))
		};
		let Some(main) = tab(&current.main, Kind::Main) else { return Vec::new() };
		let mut result = vec![main];
		if let Some((loaded, children)) = branches.get()
			&& loaded == current
		{
			result.extend(children.iter().filter_map(|child| {
				let kind = if child.temporary { Kind::Temporary } else { Kind::Saved };
				tab(&child.target, kind)
			}));
		}
		result
	});
	let strip = Strip { client, family, tabs, open, branches, ready, opening };
	header(strip, client, family, tabs)
}

fn header(
	strip: Strip,
	client: Client,
	family: Memo<Option<Family>>,
	tabs: Memo<Vec<Tab>>,
) -> impl IntoElement {
	let compact = signal(false);
	let target = computed(move || {
		let selected = client.selected.get()?;
		let snapshot = client.snapshot.get()?;
		let work = visible(&snapshot, &selected)?;
		Some((Target::of(work)?, snapshot.runtime_source.clone()?))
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
					.h(px(36.))
					.px(px(16.))
					.flex_none()
					.flex_row()
					.items_center()
					.gap(px(8.))
					.border_b(px(0.5))
					.border_color(rgba(if crate::dark() { 0xffffff16 } else { 0x27384c1a }))
					.child(
						view()
							.flex_1()
							.min_w_0()
							.on_layout(move |frame: &Bounds<Points>| {
								compact.set(frame.size.width < px(252.))
							})
							.child(dynamic(move || {
								let tabs = tabs.get();
								(!tabs.is_empty()).then(|| strip.bar(tabs, compact.get()))
							})),
					)
					.child(
						view()
							.flex_row()
							.flex_none()
							.items_center()
							.gap(px(8.))
							.child(dynamic(move || adopt.get().map(|id| adoption(client, id))))
							.child(when(
								move || family.get().is_some(),
								move || options::button(client),
							))
							.child(dynamic(move || {
								let active = find::active(client);
								control(format!(
									"Find in conversation ({})",
									shortcut_label("mod+f")
								))
								.test_id("conversation-find-open")
								.size(px(24.))
								.accessibility_state(AccessibilityState {
									expanded: Some(active),
									..Default::default()
								})
								.when(active, |v| v.bg(hover()))
								.on_press(move || find::open(client))
								.child(icon(
									"activity-search",
									14.,
									muted(),
								))
							}))
							.child(dynamic(move || {
								let expanded = crate::workspace::chat_expanded();
								control(if expanded {
									"Restore layout"
								} else {
									"Expand conversation"
								})
								.test_id("chat-expand")
								.size(px(24.))
								.accessibility_state(AccessibilityState {
									expanded: Some(expanded),
									..Default::default()
								})
								.on_press(move || crate::workspace::toggle_chat_expansion(client))
								.child(icon(
									if expanded { "fit" } else { "expand" },
									14.,
									muted(),
								))
							})),
					)
			},
		))
		.child(find::panel(client))
}

fn can_adopt(snapshot: &AgentSnapshotDto, work: &str) -> bool {
	snapshot.assistant.agent_id.as_deref() != Some(work)
		&& !snapshot.archived_work_ids.contains(work)
		&& snapshot.agents.iter().any(|agent| agent.id == work)
}

fn adoption(client: Client, id: String) -> View {
	control("Choose a conversation for this agent to manage")
		.test_id("conversation-thread-relationship")
		.h(px(24.))
		.px(px(8.))
		.rounded(px(5.))
		.bg(rgba(0x8090ab0d))
		.border(px(0.5))
		.border_color(rgba(0x8090ab30))
		.on_press(move || crate::sidebar::adopt(client, id.clone()))
		.child(caption("Adopt", 11.5, ink()).font_weight(FontWeight::MEDIUM))
}

impl Strip {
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

	fn bar(self, tabs: Vec<Tab>, compact: bool) -> View {
		let ready = self.ready.get();
		let selected = element_ref();
		let width = Cell::new(None);
		let visible = tabs.iter().filter(|tab| tab.visible);
		let opening = self.opening.get();
		let label_new = opening || !compact && visible.clone().count() == 1;
		let strip = scroll()
			.horizontal()
			.scrollbar(false)
			.min_w(px(0.))
			.flex_shrink(1.)
			.h(px(27.))
			.on_layout(move |frame: &Bounds<Points>| {
				let next = frame.size.width;
				if width.replace(Some(next)).is_none_or(|before| next < before) {
					selected.reveal(RevealOptions::default().horizontal(ScrollAlignment::Nearest));
				}
			})
			.child(
				view()
					.flex_row()
					.items_center()
					.gap(px(2.))
					.role(AccessibilityRole::Tablist)
					.label("Conversation and side chats")
					.children(visible.cloned().map(|tab| self.tab(tab, selected, ready))),
			);
		let add = format!("New temporary side chat ({})", shortcut_label("mod+alt+s"));
		view()
			.flex_row()
			.items_center()
			.min_w(px(0.))
			.h(px(35.))
			.gap(px(5.))
			.child(strip)
			.child(
				control(add)
					.test_id("new-side-chat")
					.h(px(27.))
					.px(px(6.))
					.gap(px(3.))
					.disabled(!ready)
					.opacity(if ready { 1. } else { 0.4 })
					.on_press(move || {
						if self.ready.get() {
							self.client.ask_in_side_chat(String::new());
							self.opening.set(self.client.busy.get_untracked());
						}
					})
					.child(icon("plus", 12., muted()))
					.when(label_new, |v| {
						v.child(caption(if opening { "Opening…" } else { "New" }, 11.5, muted()))
					}),
			)
			.child(self.menu(tabs, compact, ready))
	}

	fn tab(self, tab: Tab, selected: ElementRef, ready: bool) -> View {
		let id = tab.target.work.as_str().to_owned();
		let temporary = tab.kind == Kind::Temporary;
		let close = tab.kind != Kind::Main;
		let active = tab.active;
		let mut button = control(tab.title())
			.role(AccessibilityRole::Tab)
			.test_id(&format!("conversation-tab-{id}"))
			.accessibility_state(AccessibilityState { selected: active, ..Default::default() })
			.min_w(px(0.))
			.flex_shrink(1.)
			.h(px(27.))
			.pl(px(8.))
			.pr(px(if close { 4. } else { 8. }))
			.gap(px(5.))
			.on_press(move || self.client.open(id.clone()));
		if temporary {
			button = button.child(caption("Temporary", 10.5, muted()).flex_none());
		}
		if tab.running {
			button = button.child(view().size(px(5.)).rounded_full().flex_none().bg(rgb(0x6591c8)));
		}
		let mut result = view()
			.flex_row()
			.items_center()
			.max_w(px(156.))
			.flex_none()
			.rounded(px(7.))
			.when(active, |v| {
				v.element_ref(&selected).bg(rgba(if crate::dark() {
					0xffffff18
				} else {
					0x34466114
				}))
			})
			.child(
				button.child(
					caption(&tab.label, 12., if active { ink() } else { muted() })
						.flex_shrink(1.)
						.truncate(),
				),
			);
		if close {
			let action = if temporary { "Discard temporary side chat" } else { "Hide tab" };
			result = result.child(
				control(format!("{action} ({})", tab.label))
					.test_id(&format!("conversation-close-{}", tab.target.work.as_str()))
					.size(px(16.))
					.mr(px(6.))
					.rounded(px(4.))
					.flex_none()
					.disabled(temporary && !ready)
					.on_press(move || self.hide(&tab))
					.child(icon("close", 10., muted())),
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
			.h(px(27.))
			.px(px(6.))
			.gap(px(3.))
			.rounded(px(7.))
			.cursor_pointer()
			.hover(|s| s.bg(hover()))
			.focus_visible(|s| s.bg(hover()))
			.when(!compact, |v| v.child(caption("Side chats", 11.5, muted())))
			.child(icon(if compact { "navigation-chats" } else { "chevron-down" }, 12., muted()))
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
					"open" if self.tabs.with_untracked(|current| current.contains(tab)) =>
						self.client.open(id.into()),
					"archive" if tab.kind == Kind::Saved => self.mutate(tab),
					_ => {},
				}
			})
			.into_element()
	}
}

fn control(label: impl Into<String>) -> View {
	let label = label.into();
	view()
		.role(AccessibilityRole::Button)
		.label(label.clone())
		.focusable(true)
		.cursor_pointer()
		.flex_row()
		.items_center()
		.justify_center()
		.rounded(px(7.))
		.tooltip(view().px(px(8.)).py(px(5.)).max_w(px(340.)).child(caption(&label, 12., ink())))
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
	rgba(if crate::dark() { 0xffffff10 } else { 0x252c390f })
}
#[cfg(test)]
mod tests {
	use super::{Family, Kind, Tab, Target};
	use decodex_protocol::{
		AgentActionDto, AgentDispatchStateDto, AgentSnapshotDto, AgentWorkItemDto,
		AgentWorkKindDto, AgentWorkStatusDto, AttachedBranchesResult, EntityId, PromptForkBoundary,
		PromptForkPhase, PromptForkStatus, WireText,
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
			portfolio: Default::default(),
			archived_work_ids: Default::default(),
			side_chat_sources: Box::new([("side".into(), "source".into())].into()),
			agent_slots: Default::default(),
			conversation_titles: Box::new([("thread-side".into(), "Venue research".into())].into()),
			assignment_previews: Default::default(),
			context_references: vec![],
			connection_initializing: false,
			runtime_source: EntityId::new("account-a").ok(),
			projects: vec![],
			work_items: vec![item("source"), item("side")],
			dependencies: vec![],
			pending_events: vec![],
		}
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
		assert!(matches!(confirmed.as_slice(),[tab] if tab.target == side && tab.temporary));
		for bad in [
			PromptForkStatus { phase: PromptForkPhase::Uncertain, ..receipt.clone() },
			PromptForkStatus { boundary: PromptForkBoundary::BeforeInput, ..receipt.clone() },
			PromptForkStatus {
				thread_id: WireText::new("other").expect("thread"),
				..receipt.clone()
			},
			PromptForkStatus { target_thread_id: None, ..receipt.clone() },
			PromptForkStatus { target_thread_id: WireText::new("other").ok(), ..receipt },
		] {
			assert!(family.branches(attached(bad)).expect("available").is_empty());
		}
		snapshot.runtime_source = EntityId::new("account-b").ok();
		assert!(Family::selected(&snapshot, "side").as_ref() != Some(&family));
		snapshot.archived_work_ids.insert("side".into());
		assert!(Family::selected(&snapshot, "side").is_none());
		assert!(Family::selected(&snapshot, "source").expect("main").children.is_empty());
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
