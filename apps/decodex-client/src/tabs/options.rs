//! Read conversation settings only when the user opens the corresponding section.
#[path = "branches.rs"] mod branches;
#[path = "edits.rs"] mod edits;
#[path = "memory.rs"] mod memory;
#[path = "transcript.rs"] mod transcript;

use crate::overlay::{self, Overlay};
use decodex_protocol::{
	AgentActionDto as Action, AgentClient, AgentHistoryResult, AgentHookSettingsState,
	AgentLiveReviewerState, AgentModelSelectionState, AgentNativeGoalResult, AgentReadStateResult,
	AgentSearchSettingsResult, ClientProfile, EntityId,
};
use nsh_base::PopoverEvent;
use nsh_core::prelude::{
	AccessibilityState, Accessible, Bounds, Element, ElementRef, FluentBuilder, FontWeight,
	Interactive, IntoElement, Memo, Owner, ParentElement, Points, Signal, Stored, Styled, Text,
	View, computed, deg, dynamic, effect, element_ref, px, resource, rgb, rgba, scroll, signal,
	stored, text, view, when, window,
};

use super::{Client, caption, control, icon, ink, muted, visible};
use crate::{composer, settings};

#[derive(Clone, PartialEq)]
struct Source {
	work: EntityId,
	thread: EntityId,
	runtime: EntityId,
}

impl Source {
	fn selected(client: Client) -> Option<Self> {
		let item = client.selected.get()?;
		let state = client.snapshot.get()?;
		if !client.connected.get() || state.connection_initializing {
			return None;
		}
		// The settings popover is anchored to the tab strip for this family.
		super::Family::source(&state, &item)?;
		let work = visible(&state, &item)?;
		Some(Self {
			work: EntityId::new(item).ok()?,
			thread: EntityId::new(work.codex_thread_id.as_deref()?).ok()?,
			runtime: state.runtime_source.clone()?,
		})
	}
}

#[derive(Clone, Copy)]
pub(crate) struct ConversationSettings {
	open: Signal<bool>,
	page: Signal<Page>,
}

impl ConversationSettings {
	pub(crate) fn new() -> Self {
		Self { open: signal(false), page: signal(Page::Main) }
	}
}

pub(crate) fn can_export(client: Client) -> bool {
	Source::selected(client).is_some()
}

pub(crate) fn open_transcript(client: Client) {
	if can_export(client) {
		client.conversation_settings.page.set(Page::Transcript);
		client.conversation_settings.open.set(true);
	}
}

#[derive(Clone, Copy, PartialEq)]
enum Page {
	Main,
	Connections,
	Read,
	Goal,
	Search,
	Models,
	Live,
	Hooks,
	Branches,
	Memory,
	Transcript,
}

impl Page {
	fn title(self) -> &'static str {
		match self {
			Self::Main => "Conversation settings",
			Self::Connections => "Conversation connections",
			Self::Read => "Read status",
			Self::Goal => "Conversation goal",
			Self::Search => "Web search",
			Self::Models => "Model for future turns",
			Self::Live => "Current turn",
			Self::Hooks => "Hooks",
			Self::Branches => "Side chats",
			Self::Memory => "Memory summary (read-only)",
			Self::Transcript => "Export transcript",
		}
	}
}

#[derive(Clone)]
enum Review {
	Read(AgentReadStateResult),
	Goal(AgentNativeGoalResult),
	Search(AgentSearchSettingsResult),
	Models(Box<AgentModelSelectionState>),
	Live(AgentLiveReviewerState),
	Hooks(AgentHookSettingsState),
	Memory(Result<Option<String>, &'static str>),
	Transcript(String),
}

async fn load(profile: ClientProfile, page: Page, source: Source) -> Result<Review, ()> {
	let client = AgentClient::new(profile);
	let Source { work, thread, .. } = source;
	(match page {
		Page::Read => client.read_state(work, thread).await.map(Review::Read),
		Page::Goal => client.native_goal(work, thread).await.map(Review::Goal),
		Page::Search => client.search_settings(work).await.map(Review::Search),
		Page::Models => client.model_selection(work).await.map(|v| Review::Models(Box::new(v))),
		Page::Live => client.live_settings(work, true).await.map(Review::Live),
		Page::Hooks => client.hook_settings(work).await.map(Review::Hooks),
		Page::Memory => return Ok(Review::Memory(memory::read(&client, work, thread).await)),
		Page::Transcript => client.transcript(work, thread).await.map(Review::Transcript),
		Page::Main | Page::Connections | Page::Branches => return Err(()),
	})
	.map_err(|_| ())
}

#[derive(Clone, Copy)]
struct Panel {
	client: Client,
	strip: super::Strip,
	entry: ElementRef,
	return_to: Stored<Page>,
	back: ElementRef,
	page: Signal<Page>,
	open: Signal<bool>,
	source: Memo<Option<Source>>,
	owner: Owner,
}

pub(super) fn button(strip: super::Strip) -> impl IntoElement {
	let client = strip.client;
	let source = computed(move || Source::selected(client));
	let ConversationSettings { open, page } = client.conversation_settings;
	let entry = element_ref();
	let panel = Panel {
		client,
		strip,
		source,
		entry,
		return_to: stored(Page::Main),
		back: element_ref(),
		page,
		open,
		owner: Owner::current(),
	};
	effect(move || strip.inspecting.set(open.get() && page.get() == Page::Branches));
	nsh_core::prelude::cleanup(move || strip.inspecting.set(false));
	effect(move || {
		source.get();
		open.set(false);
	});
	overlay::controlled_popover(open)
		.open(move || Some(open.get()))
		.on_open(move || {
			if page.get() == Page::Main {
				entry.focus();
			} else {
				panel.back.focus();
			}
		})
		.on_open_change(move |event: &PopoverEvent| {
			if let PopoverEvent::OpenChange(shown, _) = event {
				if *shown {
					panel.return_to.replace(Page::Main);
					page.set(Page::Main);
				}
				open.set(*shown);
			}
		})
		.trigger(
			super::control_button("Conversation settings".into())
				.tooltip(overlay::trigger_hint("Conversation settings", move || open.get()))
				.size(px(24.))
				.flex_none()
				.bg(move || if open.get() { super::hover() } else { rgba(0) })
				.test_id("conversation-settings")
				.accessibility_state(move || AccessibilityState {
					expanded: Some(open.get()),
					..Default::default()
				})
				.disabled(move || source.get().is_none())
				.child(icon("settings", 16., muted)),
		)
		.child(when(move || open.get(), move || panel.contents()))
}

impl Panel {
	fn contents(self) -> View {
		let has_turn = computed(move || self.turn().is_some());
		let request = resource(
			move || {
				let page = self.page.get();
				if matches!(page, Page::Main | Page::Connections | Page::Branches) {
					return None;
				}
				Some((self.client.profile.get()?, page, self.source.get()?))
			},
			|(profile, page, source), _| async move {
				crate::background(load(profile, page, source)).await.map_err(|_| ())?
			},
		);
		Overlay::Panel
			.view()
			.test_id("conversation-settings-popover")
			.w(move || {
				px(if self.page.get() == Page::Connections {
					(window().width.0 - 32.).min(520.)
				} else {
					320.
				})
			})
			.p(px(8.))
			.gap(px(4.))
			.child(
				view()
					.flex_row()
					.items_center()
					.gap(px(6.))
					.h(px(28.))
					.px(px(4.))
					.child(when(
						move || self.page.get() != Page::Main,
						move || {
							control("Back to conversation settings")
								.element_ref(&self.back)
								.size(px(22.))
								.child(icon("chevron-left", 12., muted))
								.on_press(move || self.navigate(Page::Main))
						},
					))
					.child(
						text(move || self.page.get().title())
							.text_size(px(13.))
							.font_weight(FontWeight::MEDIUM)
							.text_color(|| rgb(ink()))
							.flex_1(),
					)
					.child(when(
						move || !matches!(self.page.get(), Page::Main | Page::Connections),
						move || {
							control("Refresh")
								.size(px(22.))
								.child(icon("restore", 12., muted))
								.disabled(move || {
									if self.page.get() == Page::Branches {
										self.strip.branches.loading()
									} else {
										request.loading()
									}
								})
								.on_press(move || {
									if self.page.get() == Page::Branches {
										self.strip.branches.refetch()
									} else {
										request.refetch()
									}
								})
						},
					)),
			)
			.child(
				scroll()
					.max_h(move || {
						// Let the overview include its usage footer at normal window heights.
						let limit = if self.page.get() == Page::Main { 560. } else { 480. };
						px((window().height.0 - 165.).clamp(108., limit))
					})
					.child(dynamic(move || {
						match self.page.get() {
							Page::Main => return self.overview(has_turn.get()),
							Page::Branches => return branches::panel(self),
							Page::Connections =>
								return settings::conversation_connections(self.client),
							_ => {},
						}
						if request.loading() {
							return group().child(note("Loading…"));
						}
						let Some(source) = self.source.get() else { return unavailable() };
						if request.error().is_some() {
							if self.page.get() == Page::Transcript {
								return transcript::excerpt(self, &source);
							}
							return group()
								.child(note("Could not read this setting. Refresh to try again."));
						}
						request.with(|v| {
							v.as_ref()
								.map_or_else(unavailable, |review| self.review(&source, review))
						})
					})),
			)
	}

	fn navigate(self, page: Page) {
		self.return_to.replace(self.page.get_untracked());
		self.page.set(page);
		if page != Page::Main {
			nsh_core::element::after_render(move || self.back.focus());
		}
	}

	fn entry_row(self, row: View) -> View {
		row.element_ref(&self.entry).on_layout(move |_: &Bounds<Points>| {
			// A returning row inside the resized scroll view can take focus
			// once AppKit has its frame. Later resizes must not move focus.
			if self.return_to.replace(Page::Main) != Page::Main {
				self.entry.focus();
			}
		})
	}

	fn overview(self, has_turn: bool) -> View {
		let client = self.client;
		let link = move |title: &'static str, go: fn(Client)| {
			row(title, move || {
				self.open.set(false);
				go(client);
			})
		};
		let active = composer::voice::active(client);
		// Returning from a setting keeps the keyboard on the row that opened it.
		// The current turn may have ended while its page was visible.
		let target = match self.return_to.get() {
			Page::Live if !has_turn => Page::Main,
			page => page,
		};
		let target = if target == Page::Main && active { Page::Connections } else { target };
		let section = move |page: Page| {
			row(page.title(), move || self.navigate(page))
				.when(page == target, |item| self.entry_row(item))
				.child(view().rotate(deg(180.)).child(icon("chevron-left", 10., muted)))
		};
		let mut menu = group().child(
			link("Conversation details…", composer::open_details)
				.when(target == Page::Main, |item| self.entry_row(item))
				.disabled(move || composer::voice::active(client)),
		);
		for page in [
			Page::Connections,
			Page::Read,
			Page::Goal,
			Page::Models,
			Page::Live,
			Page::Hooks,
			Page::Branches,
			Page::Memory,
			Page::Transcript,
		] {
			if page == Page::Live && !has_turn {
				continue;
			}
			menu = menu.child(section(page));
		}
		menu.child(dynamic(move || {
			let source = self.source.get()?;
			let snapshot = client.snapshot.get()?;
			crate::sidebar::can_adopt(&snapshot, source.work.as_str()).then(|| {
				row("Assign a Codex chat to this agent…", move || {
					if self.source.get_untracked().as_ref() == Some(&source) {
						self.open.set(false);
						crate::sidebar::adopt(client, source.work.as_str().to_owned());
					}
				})
				.test_id("conversation-thread-relationship")
			})
		}))
		.child(view().h(px(0.5)).bg(rgba(0x80879744)).my(px(6.)))
		.child(caption("Defaults", 11., muted()).px(px(6.)))
		.child(dynamic(move || {
			let enabled = composer::memory_enabled(client)?;
			Some(note(if enabled { "Codex memory (On)" } else { "Codex memory (Off)" }))
		}))
		.child(section(Page::Search))
		.child(link("Agent and context settings…", settings::open_assistant_speed))
		.child(link("Voice and microphone…", settings::open_general))
		.child(link("Assistant memory…", settings::open_components))
		.child(dynamic(move || {
			let history = client.history.get()?;
			let AgentHistoryResult::Available { usage: Some(usage), .. } = history.as_ref() else {
				return None;
			};
			Some(note(format!(
				"Input tokens ({})\nOutput tokens ({})\nContext tokens ({})",
				usage.input_tokens, usage.output_tokens, usage.context_tokens
			)))
		}))
	}

	fn turn(self) -> Option<String> {
		let snapshot = self.client.snapshot.get()?;
		visible(&snapshot, &self.client.selected.get()?)?.active_turn_id.clone()
	}

	fn submit(self, source: &Source, action: Action) {
		if self.client.busy.get_untracked() || self.source.get_untracked().as_ref() != Some(source)
		{
			return;
		}
		self.open.set(false);
		self.client.action(action);
	}

	fn command(self, source: &Source, label: impl Into<String>, action: Action) -> View {
		let source = source.clone();
		row(label, move || self.submit(&source, action.clone())).disabled(self.client.busy)
	}

	fn review(self, source: &Source, value: &Review) -> View {
		match value {
			Review::Read(AgentReadStateResult::Available {
				work_id,
				thread_id,
				first_unread,
				revision,
				review_token,
			}) if work_id == &source.work && thread_id == &source.thread => {
				let read = first_unread.is_some();
				group()
					.child(note(if read {
						"This conversation is unread."
					} else {
						"This conversation is marked as read."
					}))
					.child(self.command(
						source,
						if read { "Mark as read" } else { "Mark as unread" },
						Action::SetThreadReadState {
							work_id: work_id.clone(),
							thread_id: thread_id.clone(),
							read,
							revision: revision.clone(),
							review_token: review_token.clone(),
						},
					))
			},
			Review::Search(AgentSearchSettingsResult::Available {
				work_id,
				modes,
				effective,
				preference,
				review_token,
			}) if work_id == &source.work => group()
				.child(note(
					"This default applies to new conversations. Project settings can override it.",
				))
				.child(note(format!(
					"Effective mode ({})",
					effective.as_ref().map_or("Unknown", |v| v.as_str())
				)))
				.children(modes.iter().map(|mode| {
					self.command(
						source,
						format!("Set default to {}", mode.as_str()),
						Action::SetSearchPreference {
							work_id: work_id.clone(),
							review_token: review_token.clone(),
							mode: mode.clone(),
						},
					)
					.when(preference.as_ref() == Some(mode), |v| v.child(icon("confirm", 12., ink)))
				})),
			Review::Goal(state) => edits::goal(self, source, state),
			Review::Models(state) => edits::models(self, source, state),
			Review::Live(state) => edits::live(self, source, state),
			Review::Hooks(state) => edits::hooks(self, source, state),
			Review::Memory(summary) => memory::panel(self, source, summary),
			Review::Transcript(body) => transcript::export(self, source, body, false),
			_ => unavailable(),
		}
	}
}

fn group() -> View {
	view().w_full().gap(px(3.))
}
fn unavailable() -> View {
	group().child(note("This setting is unavailable for the current conversation."))
}
fn note(value: impl Into<String>) -> Text {
	text(value.into())
		.text_size(px(11.5))
		.line_height(px(16.))
		.text_color(|| rgb(muted()))
		.px(px(6.))
		.py(px(3.))
}
fn row(label: impl Into<String>, press: impl Fn() + 'static) -> View {
	let label = label.into();
	control(label.clone())
		.focus_visible(overlay::focus_choice)
		.min_h(px(27.))
		.w_full()
		.px(px(6.))
		.gap(px(6.))
		.child(caption(&label, 12., ink()).truncate().flex_1())
		.on_press(press)
}
