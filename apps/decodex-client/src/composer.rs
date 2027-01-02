//! The conversation input. Native text editing stays mounted across toolbar and history updates.
pub(crate) mod creation_defaults;
pub(crate) mod suggestions;
pub(crate) mod voice;

mod attachments;
mod details;
mod options;
mod typeahead;
mod usage;
mod welcome;

pub(crate) use self::{
	attachments::{can_reference, references},
	options::{
		available_efforts, current_chat_model, default_speed_hint, effort_label, memory_enabled,
		pick_chat_model, speed_label,
	},
	typeahead::after_submit,
	welcome::{blocked, empty, welcome},
};

use std::{
	collections::HashMap,
	time::{Duration, Instant},
};

use nsh_base::{OpenChangeReason, PopoverEvent};
use nsh_core::{
	AccessibilityState, PointerEvents, ScrollbarSetting, element,
	keymap::When,
	prelude::{
		self, AccessibilityRole, Accessible, Align, Bounds, ComponentBuilder, Composition, Element,
		ElementRef, FileDropEvent, FluentBuilder, Hsla, Interactive, IntoElement, KeyEvent,
		KeyOptions, MouseEvent, Owner, ParentElement, PasteEvent, Placement, Points, Selection,
		SharedString, Signal, Size, Stored, Styled, SubmitBehavior, Text, View, text, view,
	},
};
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSStandardKeyBindingResponding, NSTextInputClient, NSTextView};

use crate::{
	Client, Section,
	client::{ChatAlert, Parked},
	islands::status,
	motion,
	option_keys::OptionKeys,
	overlay::{self, Overlay},
	prompt,
	requests::{self, Answer, Question},
	service::{Message, WorkspaceIssue},
	settings::{self, Material},
	sidebar, startup, tabs, timeline,
	work::{self, reply, reply::Field},
	workspace,
};
use decodex_protocol::{
	AgentAttachmentDto, AgentDispatchStateDto, AgentExecutionOverrides, AgentTaskReferenceDto,
	AgentTimelineContent, AgentVoiceDraft, ConversationWorkingDirectory, EntityId,
};
use options::initial_request;
use suggestions::{Hint, QuestionHint};
use typeahead::Handoff;

type Location = (Option<String>, Option<String>);

// TextKit adds a glyph bearing and leading within the 19-point line box.
pub(crate) const TEXT_INSET: f32 = ICON_INSET - 1.;

const TRANSITION: f32 = 200.;
const CONTROL: f32 = 24.;
const PRIMARY: f32 = 28.;
const GAP: f32 = 4.;
// Center the first preview, plus and send controls on the same corner axes.
// The primary target is larger, so its frame needs a smaller inset.
const CORNER_CENTER: f32 = 19.;
const PADDING: f32 = CORNER_CENTER - CONTROL / 2.;
const PRIMARY_INSET: f32 = CORNER_CENTER - PRIMARY / 2.;
const ICON_INSET: f32 = (CONTROL - 10.) / 2.;
const TEXT_TOP: f32 = 3.;
const TEXT_BOTTOM: f32 = 2.;
const LINE_HEIGHT: f32 = 19.;
const EDITOR_INSETS: f32 = TEXT_TOP + TEXT_BOTTOM;
const EDITOR_MIN: f32 = LINE_HEIGHT + EDITOR_INSETS;
const COMPOSER_MIN: f32 = PADDING + EDITOR_MIN + PRIMARY + PRIMARY_INSET;
const TOOLBAR_TEXT: f32 = 11.;
const TOOLBAR_LINE: f32 = 16.;
// Account for the padding already inside the buttons. At the default
// scale this leaves about 12 pt between visible marks and readings.
const MODEL_GAP: f32 = 1.;
const GROUP_GAP: f32 = 6.;
const DICTATE: f32 = 20.;
const ACTION_ICON: f32 = 18.;

#[derive(Clone, Copy, PartialEq)]
enum Menu {
	Project,
	Actions,
	Skills,
	Details,
	Model,
	Permissions,
}
impl Menu {
	fn trigger(self) -> Self {
		match self {
			Self::Skills | Self::Details => Self::Actions,
			other => other,
		}
	}

	fn width(self) -> f32 {
		match self {
			Self::Permissions => 260.,
			Self::Model => 260.,
			Self::Project => 280.,
			Self::Skills | Self::Details => 320.,
			_ => 224.,
		}
	}
}

#[derive(Clone, Copy)]
enum Reply {
	Native(Answer),
	Task(Field),
}
impl Reply {
	fn text(self) -> Signal<String> {
		match self {
			Self::Native(answer) => answer.text,
			Self::Task(answer) => answer.text,
		}
	}

	fn submit(self) {
		match self {
			Self::Native(answer) => answer.submit(),
			Self::Task(answer) => answer.submit(),
		}
	}

	fn change(self, value: &str) {
		match self {
			Self::Native(answer) => answer.change(value),
			Self::Task(answer) => answer.text.set(value.to_owned()),
		}
	}
}

#[derive(Clone, Copy, PartialEq)]
enum Primary {
	Live,
	Send,
	Stop,
	Starting,
}
impl Primary {
	fn label(self) -> &'static str {
		match self {
			Self::Live => "Start voice chat",
			Self::Send => "Send (Enter)",
			Self::Stop => "Stop response (Esc twice)",
			Self::Starting => "Starting response",
		}
	}
}

#[derive(Clone, Default, PartialEq)]
pub(crate) struct Draft {
	pub(crate) attachments: Vec<AgentAttachmentDto>,
	pub(crate) references: Vec<AgentTaskReferenceDto>,
	pub(crate) execution: AgentExecutionOverrides,
	pub(crate) cwd: Option<String>,
}
impl Draft {
	// Input can change while the service is accepting an earlier message.
	fn remove_sent(&mut self, sent: &Self) {
		self.attachments.retain(|file| !sent.attachments.contains(file));
		self.references.retain(|reference| !sent.references.contains(reference));

		if self.execution == sent.execution {
			self.execution = AgentExecutionOverrides::default();
		}
		if self.cwd == sent.cwd {
			self.cwd = None;
		}
	}
}

#[derive(Clone, Copy)]
pub(crate) struct State {
	owner: Owner,
	refocus: Signal<u64>,
	menu: Signal<Option<Menu>>,
	attachments: Signal<Vec<AgentAttachmentDto>>,
	references: Signal<Vec<AgentTaskReferenceDto>>,
	imports: attachments::Imports,
	cwd: Signal<Option<String>>,
	execution: Signal<AgentExecutionOverrides>,
	options: options::State,
	pub(crate) question_hint: Signal<Option<QuestionHint>>,
	voice: voice::State,
	steer: Signal<bool>,
	armed: Signal<Option<(String, Instant)>>,
	composing: Signal<bool>,
	focused: Signal<bool>,
	search_selection: Stored<Option<Selection>>,
	active: Stored<Location>,
	selections: Stored<HashMap<Location, Selection>>,
	drafts: Stored<HashMap<Location, Draft>>,
}
impl State {
	pub(crate) fn new() -> Self {
		Self {
			owner: Owner::current(),
			refocus: prelude::signal(0),
			menu: prelude::signal(None),
			attachments: prelude::signal(vec![]),
			references: prelude::signal(vec![]),
			imports: attachments::Imports::new(),
			cwd: prelude::signal(None),
			execution: prelude::signal(AgentExecutionOverrides::default()),
			options: options::State::new(),
			question_hint: prelude::signal(None),
			voice: voice::State::new(),
			steer: prelude::signal(true),
			armed: prelude::signal(None),
			composing: prelude::signal(false),
			focused: prelude::signal(false),
			search_selection: prelude::stored(None),
			active: prelude::stored((None, None)),
			selections: prelude::stored(HashMap::new()),
			drafts: prelude::stored(HashMap::new()),
		}
	}

	pub(crate) fn refresh_settings(self) {
		self.options.refresh_settings();
	}

	pub(crate) fn focus(self) {
		self.refocus.update(|generation| *generation = generation.wrapping_add(1).max(1));
	}

	pub(crate) fn has_attachments_or_references(self) -> bool {
		self.attachments.with(|items| !items.is_empty())
			|| self.references.with(|items| !items.is_empty())
	}

	pub(crate) fn importing(self) -> bool {
		self.imports.busy()
	}

	pub(crate) fn editing(self, client: Client) -> bool {
		!client.draft.with_untracked(String::is_empty)
			|| self.current() != Draft::default()
			|| self.is_composing()
			|| self.importing()
			|| voice::active(client)
	}

	pub(crate) fn is_composing(self) -> bool {
		self.composing.get()
	}

	pub(crate) fn observed(self) -> Draft {
		Draft {
			attachments: self.attachments.get(),
			references: self.references.get(),
			execution: self.execution.get(),
			cwd: self.cwd.get(),
		}
	}

	pub(crate) fn parked(self, work: Option<String>, project: Option<String>) -> Draft {
		self.drafts.with(|d| d.get(&(work, project)).cloned().unwrap_or_default())
	}

	pub(crate) fn add_parked(self, parked: &mut Parked) {
		self.drafts.with(|drafts| {
			for ((owner, project), draft) in drafts.iter() {
				if !draft.attachments.is_empty() || !draft.references.is_empty() {
					parked.add(owner, project);
				}
			}
		});
	}

	pub(crate) fn restore_parked(
		self,
		work: Option<String>,
		project: Option<String>,
		draft: Draft,
	) {
		self.drafts.with(|d| {
			d.entry((work, project)).or_insert(draft);
		});
	}

	pub(crate) fn current(self) -> Draft {
		Draft {
			attachments: self.attachments.get_untracked(),
			references: self.references.get_untracked(),
			execution: self.execution.get_untracked(),
			cwd: self.cwd.get_untracked(),
		}
	}

	pub(crate) fn restore(self, draft: Draft) {
		prelude::batch(|| {
			self.attachments.set(draft.attachments);
			self.references.set(draft.references);
			self.execution.set(draft.execution);
			self.cwd.set(draft.cwd);
		});
	}

	// The editor stays mounted when its own first message gets a conversation ID.
	pub(crate) fn bind_new_chat(self, work: Option<String>, project: Option<String>) {
		let next = (work, project);
		let before = self.active.replace(next.clone());

		self.selections.with(|saved| {
			if let Some(range) = saved.remove(&before) {
				saved.insert(next, range);
			}
		});
	}

	pub(crate) fn select(self, work: Option<String>, project: Option<String>) {
		let work = (work, project);
		let previous = self.active.replace(work.clone());

		if previous == work {
			return;
		}

		self.imports.reset();
		self.search_selection.replace(None);
		self.menu.set(None);
		self.armed.set(None);
		self.composing.set(false);

		let current = self.current();
		let next = self.drafts.with(|drafts| {
			if current != Draft::default() {
				drafts.insert(previous, current);
			}

			drafts.remove(&work).unwrap_or_default()
		});

		self.restore(next);
	}

	fn remember_selection(self, range: Selection) {
		if !self.composing.get_untracked() && self.search_selection.get().is_none() {
			self.selections.with(|saved| saved.insert(self.active.get(), range));
		}
	}

	fn restore_selection(self, client: Client, editor: ElementRef) {
		// NSH reports native UTF-16 offsets. Apply a saved selection only after
		// the new editor value arrives. Never drive the selection while typing.
		prelude::effect(move || {
			let key = (client.selected.get(), client.project.get());
			let Some(range) = self.selections.with(|saved| saved.get(&key).copied()) else {
				return;
			};
			let value = client.draft.get_untracked();

			if value.is_empty() || range.end as usize > value.encode_utf16().count() {
				self.selections.with(|saved| saved.remove(&key));

				return;
			}

			prelude::spawn(async move {
				prelude::next_frame().await;

				if self.active.get() == key
					&& !self.composing.get_untracked()
					&& self.selections.with(|saved| saved.get(&key) == Some(&range))
					&& client.draft.with_untracked(|text| *text == value)
				{
					editor.set_selection(range.start, range.end);
				}
			});
		});
	}

	pub(crate) fn detach(self, id: &str, keep_draft: bool) {
		if keep_draft {
			return;
		}

		self.selections.with(|d| d.retain(|(owner, _), _| owner.as_deref() != Some(id)));
		self.drafts.with(|d| d.retain(|(owner, _), _| owner.as_deref() != Some(id)));

		if self.active.get().0.as_deref() == Some(id) {
			self.imports.reset();
			self.menu.set(None);
			self.armed.set(None);
			self.composing.set(false);
			self.restore(Draft::default());
		}
	}

	pub(crate) fn forget_references(self, id: &str) {
		let keep = |reference: &AgentTaskReferenceDto| reference.work_id.as_str() != id;

		self.references.update(|items| items.retain(keep));
		self.drafts.with(|edits| {
			for draft in edits.values_mut() {
				draft.references.retain(keep);
			}
		});
	}

	pub(crate) fn consume(self, work: Option<String>, project: Option<String>, sent: &Draft) {
		let work = (work, project);

		if work == self.active.get() {
			// The local draft is saved before delivery. The native turn confirms its settings.
			let mut current = self.current();

			current.remove_sent(sent);
			self.restore(current);
		} else {
			self.drafts.with(|drafts| {
				if let Some(draft) = drafts.get_mut(&work) {
					draft.remove_sent(sent);
				}
			});
		}
	}
}

#[derive(Clone, Copy, PartialEq)]
struct ToolbarFit {
	compact: bool,
	wrapped: bool,
	usage_space: f32,
}

pub(crate) fn button(label: impl Into<String>) -> View {
	view()
		.role(AccessibilityRole::Button)
		.label(label.into())
		.focusable(true)
		.cursor_pointer()
		.flex_row()
		.items_center()
		.justify_center()
		.rounded(prelude::px(8.))
		.opacity(0.96)
		.transition_all()
		.duration(motion_ms)
		.ease_out()
		.hover(|s| s.opacity(1.).bg(prelude::rgba(settings::palette().hover_fill())))
		.active(|s| s.opacity(0.90).bg(prelude::rgba(0x8090ab33)))
		.focus_visible(|s| s.bg(prelude::rgba(0x8090ab33)))
}

pub(crate) fn can_add_context(client: Client) -> bool {
	client.section.get() == Section::Chat
		&& !client.browser.reading()
		&& client.pending.get().is_none()
		&& client.task_reply.get().is_none()
		&& !client.composer.is_composing()
		&& requests::selected_request(client).is_none()
		&& !prompt::editing(client)
		&& !blocked(client)
		&& !voice::active(client)
}

pub(crate) fn open_details(client: Client) {
	if client.selected.get().is_some() && !welcome::blocked(client) && !voice::active(client) {
		client.composer.menu.set(Some(Menu::Details));
	}
}

pub(crate) fn speed_target(client: Client) -> Option<String> {
	(client.connected.get() && !voice::is_live(client) && !welcome::blocked(client))
		.then(|| client.selected.get())
		.flatten()
}

pub(crate) fn speed_panel(client: Client) -> View {
	options::subagent_speed(client)
}

pub(crate) fn execution(client: Client) -> AgentExecutionOverrides {
	options::execution(client)
}

pub(crate) fn close_task_reply(client: Client) -> View {
	let close = if !client.draft.with_untracked(String::is_empty)
		|| client.composer.has_attachments_or_references()
	{
		button("Back to draft (Esc)")
			.h(prelude::px(CONTROL))
			.px(prelude::px(6.))
			.tooltip(overlay::hint("Back to draft (Esc)"))
			.child(
				text("Back to draft")
					.text_size(prelude::px(12.))
					.text_color(|| prelude::rgb(settings::accent())),
			)
	} else {
		symbol_button("close", "Close answer (Esc)", 12.)
	};

	close.on_press(move || reply::close(client))
}

// Local decisions use the chat editor but have no model, attachments or delivery target.
pub(crate) fn task_reply(client: Client, title: &str, question: &str, field: Field) -> View {
	let continuation = field.continuation();
	let save = continuation.is_none().then(|| {
		settings::primary_action("Save answer", "Save answer", move || field.submit())
			.tooltip(overlay::hint("Save the answer without starting the task (Enter)"))
			.disabled(move || field.blocked())
			.min_h(prelude::px(PRIMARY))
			.rounded(prelude::px(PRIMARY / 2.))
			.px(prelude::px(12.))
	});

	view()
		.gap(prelude::px(6.))
		.child(
			view()
				.flex_row()
				.items_center()
				.gap(prelude::px(6.))
				.pl(prelude::px(TEXT_INSET))
				.child(
					text(title.to_owned())
						.text_size(prelude::px(12.))
						.text_color(|| prelude::rgb(settings::muted()))
						.flex_1()
						.min_w_0()
						.truncate(),
				)
				.child(close_task_reply(client)),
		)
		.child(
			motion::scroll().max_h(prelude::px(140.)).px(prelude::px(TEXT_INSET)).child(
				text(question.to_owned())
					.selectable(true)
					.text_size(prelude::px(13.))
					.line_height(prelude::px(19.))
					.text_color(|| prelude::rgb(settings::ink())),
			),
		)
		.child(prelude::when(
			move || field.over_limit(),
			|| {
				text("Shorten the answer to 4,096 bytes or fewer.")
					.text_color(|| prelude::rgb(settings::muted()))
					.text_size(prelude::px(12.))
			},
		))
		.child(
			view()
				.flex_row()
				.items_end()
				.gap(prelude::px(GAP))
				.child(
					view().flex_1().min_w_0().child(draft_area(client, Some(Reply::Task(field)))),
				)
				.children(save),
		)
		.children(continuation.map(|row| row.pl(prelude::px(TEXT_INSET))))
}

pub(crate) fn input_surface() -> View {
	const RADIUS: f32 = 14.;

	// The native highlight disappears against a pale desktop when a menu takes focus.
	// Keep the edge independent of material opacity and out of the editor's layout.
	view()
		.relative()
		.rounded(prelude::px(RADIUS))
		.overflow_hidden()
		.child(prelude::dynamic(|| {
			let kind = settings::input_material();

			if kind == Material::ClassicGlass {
				return workspace::classic(1).rounded(prelude::px(RADIUS));
			}

			crate::material(view().absolute().inset_0().rounded(prelude::px(RADIUS)), kind, false)
		}))
		.child(
			view()
				.absolute()
				.inset_0()
				.rounded(prelude::px(RADIUS))
				.pointer_events(PointerEvents::None)
				.border(prelude::px(1.))
				.border_color(|| {
					prelude::rgba(if crate::dark() { 0 } else { (settings::ink() << 8) | 0x38 })
				}),
		)
}

pub(crate) fn panel(client: Client) -> impl IntoElement {
	options::observe(client);

	let request = prelude::computed(move || requests::selected_request(client));
	let question =
		prelude::computed(
			move || {
				if voice::active(client) { None } else { requests::question(client) }
			},
		);

	view()
		.w_full()
		.flex_none()
		.items_center()
		.px(prelude::px(16.))
		.pt(prelude::px(8.))
		.pb(prelude::px(20.))
		.child(prelude::when(
			move || voice::in_background(client),
			move || voice::background_controls(client),
		))
		.child(chat_notice(client))
		.child(
			input_surface()
				.test_id("agent-composer")
				.w_full()
				.max_w(prelude::px(880.))
				.min_h(prelude::px(COMPOSER_MIN))
				.pt(prelude::px(PADDING))
				.pl(prelude::px(PADDING))
				.pr(prelude::px(PRIMARY_INSET))
				.pb(prelude::px(PRIMARY_INSET))
				.justify_end()
				.on_file_drop(move |event: &FileDropEvent| {
					if request.get().is_none()
						&& question.get().is_none()
						&& client.task_reply.get().is_none()
					{
						attachments::drop_files(client, event)
					}
				})
				.on_key_down(move |event: &KeyEvent| {
					if request.get().is_none()
						&& client.task_reply.get_untracked().is_none()
						&& !event.repeat
						&& event.key.as_str() == "Escape"
					{
						escape(client);
					}
				})
				.child(
					prelude::when(
						move || request.get().is_some(),
						move || {
							prelude::dynamic(move || {
								let target = request.get()?;

								Some(view().child(requests::interaction(client, target)).child(
									prelude::when(
										move || voice::active(client),
										move || voice::controls(client),
									),
								))
							})
						},
					)
					.otherwise(move || {
						prelude::when(
							move || welcome::blocked(client),
							move || welcome::notice(client),
						)
						.otherwise(move || {
							prelude::dynamic(move || {
								let target = question.get();

								if target.is_none()
									&& !voice::active(client)
									&& let Some(task) = client.task_reply.get()
								{
									return reply::panel(client, task);
								}

								prelude::untracked(|| {
									if let Some(question) = target {
										return question_pages(client, question);
									}

									view()
										.child(reply::prompt(client))
										.child(prelude::when(
											move || !voice::is_live(client),
											move || draft_area(client, None),
										))
										.child(
											prelude::when(
												move || voice::active(client),
												move || voice::controls(client),
											)
											.otherwise(move || toolbar(client)),
										)
								})
							})
						})
					}),
				),
		)
}

fn toolbar_text(label: impl nsh_core::prelude::IntoReactive<SharedString>) -> Text {
	text(label)
		.text_size(prelude::px(TOOLBAR_TEXT))
		.line_height(prelude::px(TOOLBAR_LINE))
		.text_color(|| prelude::rgb(toolbar_ink()))
}

fn measure_toolbar_labels() -> impl Fn(&str) -> f32 {
	let font = format!("{}px {}", TOOLBAR_TEXT * prelude::font_scale(), settings::font_family());

	move |label| prelude::measure_text(&font, label).0.ceil()
}

// Keep live controls legible against the desktop showing through the glass.
fn toolbar_ink() -> u32 {
	settings::palette().text_body
}

fn motion_ms() -> f32 {
	if settings::reduced_motion() { 0. } else { TRANSITION }
}

fn symbol_button(name: &str, label: &str, size: f32) -> View {
	button(label)
		.size(prelude::px(CONTROL))
		.tooltip(overlay::hint(label.to_owned()))
		.child(crate::icon(name, size, toolbar_ink))
}

fn row(label: impl Into<String>, checked: bool, action: impl Fn() + 'static) -> View {
	choice(label, checked).on_press(action)
}

fn choice(label: impl Into<String>, checked: impl nsh_core::element::IntoReactive<bool>) -> View {
	let label = label.into();
	let checked = checked.into_reactive();

	button(label.clone())
		.accessibility_state(
			checked.clone().map(|selected| AccessibilityState { selected, ..Default::default() }),
		)
		.w_full()
		.min_h(prelude::px(28.))
		.px(prelude::px(8.))
		.gap(prelude::px(6.))
		.rounded(prelude::px(6.))
		.child(
			text(label)
				.text_size(prelude::px(12.))
				.line_height(prelude::px(18.))
				.text_color(|| prelude::rgb(settings::ink()))
				.flex_1()
				.truncate(),
		)
		.child(prelude::when(checked, || crate::icon("confirm", 12., settings::ink)))
}

fn separator() -> View {
	view().h(prelude::px(0.5)).mx(prelude::px(6.)).my(prelude::px(4.)).bg(prelude::rgba(0x80879755))
}

fn popup(client: Client, menu: Menu, trigger: View) -> impl IntoElement {
	let state = client.composer;
	let selection = move || state.menu.get().filter(|active| active.trigger() == menu);
	let is_open = move || selection().is_some();
	let project = menu == Menu::Project;
	let panel = prelude::element_ref();
	let initial = prelude::element_ref();
	let width = motion::extent(move || selection().unwrap_or(menu).width(), 160.);

	overlay::controlled_popover(state.menu)
		.placement(if project { Placement::Bottom } else { Placement::Top })
		.align(if project { Align::Center } else { Align::Start })
		.open(move || Some(is_open()))
		.on_open(move || {
			// Searchable lists already focus their own editor.
			if matches!(
				selection(),
				Some(Menu::Actions | Menu::Permissions | Menu::Model | Menu::Details)
			) {
				panel.focus();
				initial.focus();
			}
		})
		.on_open_change(move |event: &PopoverEvent| {
			if let PopoverEvent::OpenChange(open, reason) = event {
				if *open {
					state.armed.set(None);
					state.menu.set(Some(menu));

					if menu == Menu::Permissions {
						state.options.review();
					}
				} else if is_open() {
					if *reason == OpenChangeReason::Cancel {
						dismiss_menu(client);
					} else {
						state.menu.set(None);
					}
				}
			}
		})
		.trigger(trigger.bg(move || prelude::rgba(if is_open() { 0x8090ab33 } else { 0 })))
		.child(
			Overlay::Menu
				.view()
				.element_ref(&panel)
				.focusable(!project)
				.w(move || prelude::px(width.get()))
				.p(prelude::px(6.))
				.child(prelude::dynamic(move || match selection().unwrap_or(menu) {
					Menu::Project => welcome::projects(client).into_element(),
					Menu::Actions => actions(client, panel, initial).into_element(),
					Menu::Skills => attachments::skills(client).into_element(),
					Menu::Details => details::panel(client).into_element(),
					Menu::Model => options::model_menu(client, initial).into_element(),
					Menu::Permissions => options::permissions(client, initial).into_element(),
				})),
		)
}

fn actions(client: Client, panel: ElementRef, initial: ElementRef) -> impl IntoElement {
	// A live conversation updates its snapshot while the user moves through this list.
	// Only replace the buttons when their availability actually changes.
	let availability = prelude::computed(move || {
		let details = client.selected.get().is_some();
		let blocked = details && (welcome::blocked(client) || voice::active(client));
		let personal = client.selected.get().is_some_and(|id| {
			client.snapshot.with(|s| s.as_ref().is_some_and(|s| s.assistant.is_conversation(&id)))
		});

		(
			details,
			blocked,
			tabs::can_export(client),
			speed_target(client).is_some(),
			personal,
			running_turn(client).is_some(),
			attachments::can_reference(client),
		)
	});

	prelude::dynamic(move || {
		let (details, blocked, export, speed, personal, running, references) = availability.get();
		let keys = OptionKeys::new(initial);
		let state = client.composer;

		view()
			.gap(prelude::px(2.))
			.child(keys.attach(action_item("plus", "Add attachments…"), true, move || {
				attachments::pick(client)
			}))
			.when(references, |v| {
				v.child(keys.attach(action_item("link", "Reference chat…"), false, move || {
					state.menu.set(None);

					sidebar::reference_chat(client);
				}))
			})
			.when(!details, |v| {
				v.child(keys.attach(
					action_item("navigation-folder", "Choose working folder…"),
					false,
					move || {
						welcome::choose_draft_folder(client);
					},
				))
			})
			.child(separator())
			.child(keys.attach(action_item("activity-command", "Use Skill…"), false, move || {
				state.menu.set(Some(Menu::Skills))
			}))
			.when(details, |v| {
				let button = action_item("bell-info", "Conversation details");

				v.child(if blocked {
					button.disabled(true)
				} else {
					keys.attach(button, false, move || {
						open_details(client);

						panel.focus();
					})
				})
			})
			.when(export, |v| {
				v.child(keys.attach(
					action_item("document", "Export transcript"),
					false,
					move || {
						state.menu.set(None);

						tabs::open_transcript(client);
					},
				))
			})
			.when(personal, |v| {
				v.child(keys.attach(
					action_item("navigation-assistant", "Manage Assistant speed…"),
					false,
					move || {
						state.menu.set(None);

						settings::open_assistant_speed(client);
					},
				))
			})
			.when(speed, |v| {
				v.child(keys.attach(
					action_item("activity-performance", "Subagent speed…"),
					false,
					move || {
						state.menu.set(None);

						work::open_speed(client)
					},
				))
			})
			.when(running && !personal, |v| {
				v.child(separator()).child(
					keys.attach(
						action_item("activity-handoff", "Send mode")
							.tooltip(overlay::hint(move || {
								if state.steer.get() {
									"Add to the current turn"
								} else {
									"Send after the current turn"
								}
							}))
							.child(
								text(move || if state.steer.get() { "Steer" } else { "Queue" })
									.text_size(prelude::px(12.))
									.text_color(|| prelude::rgb(settings::ink())),
							),
						false,
						move || state.steer.update(|value| *value = !*value),
					),
				)
			})
	})
}

fn action_item(name: &str, label: &str) -> View {
	button(label)
		.h(|| prelude::px(settings::control_size(28.)))
		.px(prelude::px(8.))
		.gap(prelude::px(10.))
		.child(crate::icon(name, 14., settings::ink))
		.child(
			text(label.to_owned())
				.flex_1()
				.text_size(prelude::px(12.))
				.text_color(|| prelude::rgb(settings::ink())),
		)
}

fn draft(client: Client) -> AgentVoiceDraft {
	AgentVoiceDraft {
		project_id: client.project.get().and_then(|id| EntityId::new(id).ok()),
		cwd: client.composer.cwd.get().and_then(|cwd| ConversationWorkingDirectory::new(cwd).ok()),
	}
}

fn running_turn(client: Client) -> Option<String> {
	let selected = client.selected.get()?;
	let snapshot = client.snapshot.get()?;
	let work = snapshot.work_items.iter().find(|item| item.id == selected)?;
	let turn = work.active_turn_id.as_ref()?;

	if work.dispatch_state != AgentDispatchStateDto::Running {
		return None;
	}

	let completed = client.timeline.with(|pages| {
		pages.iter().rev().any(|page| {
			Some(&page.thread_id) == work.codex_thread_id.as_ref()
				&& timeline::turn_ended(page, turn)
		})
	});

	(!completed).then(|| turn.clone())
}

// Native completions can wake the Assistant between user messages. Steering
// that delivery with an unrelated question can replace the result. Use the
// existing next-turn input path until a user-authored turn is visible.
fn steer_input(client: Client, turn: &str) -> bool {
	let Some(selected) = client.selected.get() else { return false };
	let Some(snapshot) = client.snapshot.get() else { return false };

	if !snapshot.assistant.is_conversation(&selected) {
		return client.composer.steer.get();
	}

	let Some(thread) = snapshot
		.work_items
		.iter()
		.find(|w| w.id == selected)
		.and_then(|w| w.codex_thread_id.as_deref())
	else {
		return false;
	};

	client.timeline.with(|pages| {
		timeline::own_entries(pages, thread).rev().any(|entry| {
			matches!(entry, AgentTimelineContent::Item{ turn_id, kind, .. }
				if turn_id == turn && kind == "userMessage")
		})
	})
}

fn submit(client: Client, text: &str) {
	let state = client.composer;

	if client.search.get()
		|| client.browser.is_browsing()
		|| state.search_selection.get().is_some()
		|| client.task_reply.get_untracked().is_some()
		|| state.composing.get()
		|| client.pending.get().is_some()
		|| welcome::blocked(client)
	{
		return;
	}
	if state.imports.busy() {
		client.chat_error("Wait for attachments to finish loading.".into());

		return;
	}

	let work = client.selected.get();
	let current = state.current();

	if text.trim().is_empty() && current.attachments.is_empty() && current.references.is_empty() {
		return;
	}

	let steer_turn = running_turn(client).filter(|turn| steer_input(client, turn));

	if steer_turn.is_none() {
		options::remember(client);
	}

	state.menu.set(None);
	state.armed.set(None);
	client.send(Message {
		project: client.project.get(),
		cwd: current.cwd,
		text: text.to_owned(),
		steer_turn,
		execution: execution(client),
		attachments: current.attachments,
		task_references: current.references,
		work,
	});
}

fn dismiss_menu(client: Client) {
	client.composer.menu.set(None);

	restore_editor_focus(client);
}

fn restore_editor_focus(client: Client) {
	// Let the popover or file panel finish returning keyboard focus.
	prelude::set_timeout(Duration::ZERO, move || {
		if client.composer.menu.get().is_none()
			&& !client.search.get()
			&& client.section.get() == Section::Chat
		{
			client.composer.focus();
		}
	});
}

fn escape(client: Client) {
	let state = client.composer;

	if state.composing.get() {
		return;
	}
	if state.menu.get().is_some() {
		dismiss_menu(client);
	} else if voice::active(client) {
		voice::dismiss(client);
	} else if let Some(turn) = running_turn(client) {
		if state.armed.with(|armed| {
			armed
				.as_ref()
				.is_some_and(|(id, at)| *id == turn && at.elapsed() < Duration::from_secs(2))
		}) {
			state.armed.set(None);
			client.stop();

			return;
		}

		let at = Instant::now();

		state.armed.set(Some((turn, at)));

		prelude::set_timeout(Duration::from_secs(2), move || {
			if state.armed.with(|armed| armed.as_ref().is_some_and(|(_, start)| *start == at)) {
				state.armed.set(None);
			}
		});
	}
}

// AppKit has an editing action for forward deletion to the visual end of the
// line but no default Command + Forward Delete binding. Let the first responder
// own wrapping, selections, marked text and its undo stack.
fn delete_to_end_of_line() {
	drop(prelude::run_on_main_thread(|| {
		let Some(mtm) = MainThreadMarker::new() else { return };
		let Some(responder) =
			NSApplication::sharedApplication(mtm).keyWindow().and_then(|w| w.firstResponder())
		else {
			return;
		};
		let Some(view) = responder.downcast_ref::<NSTextView>() else { return };

		if view.isEditable() && !view.isFieldEditor() && !view.hasMarkedText() {
			// SAFETY: The command is sent on the main thread to the live, focused
			// NSTextView. A keyboard command has no sender.
			unsafe { view.deleteToEndOfLine(None) };
		}
	}));
}

fn editor_shortcuts(client: Client, editor: ElementRef, send: impl Fn(&str) + Copy + 'static) {
	let state = client.composer;
	let focused = state.focused;

	prelude::effect(move || {
		if !focused.get()
			|| state.composing.get()
			|| client.section.get() != Section::Chat
			|| client.search.get()
			|| client.browser.is_browsing()
			|| client.browser.reading()
			|| state.menu.get().is_some()
		{
			return;
		}

		let keys = || KeyOptions { when: When::Always, for_focus: true, ..Default::default() };

		for shortcut in ["mod+shift+v", "mod+alt+shift+v"] {
			prelude::on_key_with(shortcut, keys(), move |_| {
				let location = state.active.get();

				prelude::spawn(async move {
					let text = prelude::clipboard_text().await;

					if !text.is_empty()
						&& focused.get_untracked()
						&& !state.composing.get_untracked()
						&& state.active.get() == location
					{
						editor.insert_text(text);
					}
				});
			});
		}

		let mut forward = keys();

		forward.repeat = true;

		prelude::on_key_with("mod+delete", forward, move |_| delete_to_end_of_line());

		for shortcut in ["ctrl+enter", "alt+enter"] {
			prelude::on_key_with(shortcut, keys(), move |_| editor.insert_text("\n"));
		}

		prelude::on_key_with("mod+enter", keys(), move |_| {
			send(&client.draft.get_untracked());
		});
	});
}

fn editor(client: Client, answer: Option<Reply>) -> View {
	let state = client.composer;
	let focused = state.focused;
	let editor = prelude::element_ref();
	let handoff = Handoff::new(client, editor);
	let hint = answer.is_none().then(|| {
		state.restore_selection(client, editor);

		Hint::new(client, focused, editor)
	});

	prelude::cleanup(move || {
		state.composing.try_set(false);
	});

	let send = move |value: &str| {
		if let Some(answer) = answer {
			answer.submit();
		} else if voice::active(client) {
			voice::submit(client);
		} else {
			submit(client, value);
		}
	};

	prelude::effect(move || {
		if state.refocus.get() != 0 {
			editor.focus();
		}
	});

	editor_shortcuts(client, editor, send);

	// Let NSH measure the full text width. A native scroller can otherwise
	// keep the sixth line wrapped even after the window widens.
	let text_limit = || 6. * LINE_HEIGHT * prelude::font_scale();
	let overflow = prelude::signal(false);
	let input = settings::composer_input(
		focused,
		move |range| {
			if answer.is_none() {
				state.remember_selection(range)
			}
		},
		element::input()
			.element_ref(&editor)
			.font_family(crate::settings::font_family)
			.test_id("composer-editor-area")
			.label(if answer.is_some() { "Question answer" } else { "Message" })
			.w_full()
			.flex_grow(1.)
			.min_h(move || prelude::px(LINE_HEIGHT * prelude::font_scale().max(1.) + EDITOR_INSETS))
			.max_h(move || prelude::px(text_limit() + EDITOR_INSETS))
			.on_content_size_change(move |size: &Size<Points>| {
				overflow.set(size.height.0 > text_limit() + 0.5)
			})
			.scrollbar(move || ScrollbarSetting::from(overflow.get()))
			.px(prelude::px(TEXT_INSET))
			.pt(prelude::px(TEXT_TOP))
			.pb(prelude::px(TEXT_BOTTOM))
			.text_size(prelude::px(12.5))
			.line_height(prelude::px(LINE_HEIGHT))
			.text_color(|| prelude::rgb(settings::ink()))
			.multiline(true)
			.auto_focus(true)
			.auto_correct(false)
			.placeholder(move || match hint {
				None if matches!(answer, Some(Reply::Task(_))) => "Your answer".to_owned(),
				None => "Type your own answer…".to_owned(),
				Some(hint) if hint.visible() => String::new(),
				Some(_) if suggestions::awaiting_grok(client) =>
					"Message while Grok works".to_owned(),
				Some(_) => "Message".to_owned(),
			})
			.placeholder_color(|| Hsla::from(prelude::rgb(settings::muted())))
			.value(move || answer.map_or_else(|| handoff.displayed(), |a| a.text().get()))
			.on_change(move |value: &str| {
				status::writing();

				match answer {
					Some(answer) => answer.change(value),
					None => handoff.change(value),
				}
			})
			.on_composition_change(move |event: &Composition| state.composing.set(event.composing))
			// Answer fields accept native text only. Leave AppKit in full control
			// of the paste instead of forwarding a duplicate attachment event.
			.when(answer.is_none(), |input| {
				input.on_paste(move |event: &PasteEvent| attachments::paste(client, event))
			})
			.submit_behavior(SubmitBehavior::Submit)
			.on_submit(send),
	);

	match hint {
		Some(hint) => hint.overlay(input),
		None => input,
	}
}

// Keep the native text view at its measured height. Anchor the last line to the
// toolbar so the attachment row can open and close above the cursor.
fn draft_area(client: Client, answer: Option<Reply>) -> View {
	let height = prelude::signal(EDITOR_MIN);
	let visible = motion::extent(move || height.get(), TRANSITION);

	view()
		.w_full()
		.flex_none()
		.h(move || prelude::px(visible.get()))
		.justify_end()
		.overflow_hidden()
		.child(
			view()
				.flex_none()
				.w_full()
				.pr(prelude::px(PADDING - PRIMARY_INSET))
				.on_layout(move |bounds: &Bounds<Points>| {
					height.set(bounds.size.height.0.max(EDITOR_MIN))
				})
				.when(answer.is_none(), |v| v.child(attachments::chips(client)))
				.child(editor(client, answer)),
		)
}

// Recreate the native editor only when the page changes. A new page gets its
// own selection and undo history, while the other pages keep their drafts.
fn question_pages(client: Client, question: Question) -> View {
	let page = prelude::signal(0_usize);

	view().child(prelude::dynamic(move || {
		let index = page.get();

		prelude::untracked(|| {
			question_panel(client, Answer::new(client, question.clone(), page, index))
		})
	}))
}

// A question answers the current turn. Its controls should not change the
// model, permissions or draft of the next message.
fn question_panel(client: Client, answer: Answer) -> View {
	view()
		.child(view().pr(prelude::px(PADDING - PRIMARY_INSET)).child(answer.card()))
		.child(prelude::when(
			move || !voice::is_live(client),
			move || {
				view().child(separator()).child(
					view()
						.flex_row()
						.items_end()
						.child(
							view()
								.min_w_0()
								.flex_1()
								.pb(prelude::px((PRIMARY - EDITOR_MIN) / 2.))
								.child(draft_area(client, Some(Reply::Native(answer)))),
						)
						.child(prelude::when(
							move || !voice::active(client),
							move || primary(client, prelude::signal(PRIMARY), Some(answer)),
						)),
				)
			},
		))
		.child(prelude::when(move || voice::active(client), move || voice::controls(client)))
}

fn chat_notice(client: Client) -> impl IntoElement {
	prelude::dynamic(move || {
		let action = |label: &'static str| {
			button(label).flex_none().px(prelude::px(6.)).min_h(prelude::px(24.)).child(
				text(label)
					.text_size(prelude::px(12.))
					.text_color(|| prelude::rgb(settings::accent())),
			)
		};
		let row = |message: String, confirmed: bool| {
			view()
				.role(AccessibilityRole::Status)
				.w_full()
				.max_w(prelude::px(880.))
				.min_w_0()
				.flex_none()
				.flex_row()
				.items_center()
				.gap(prelude::px(6.))
				.pl(prelude::px(10.))
				.pr(prelude::px(4.))
				.py(prelude::px(4.))
				.mb(prelude::px(6.))
				.rounded(prelude::px(10.))
				.bg(|| prelude::rgba(settings::palette().hover_fill()))
				.child(if confirmed {
					crate::icon("confirm", 14., || settings::palette().status_success)
				} else {
					crate::icon("account-warning-amber", 14., || settings::palette().status_warning)
				})
				.child(
					text(message)
						.selectable(true)
						.flex_1()
						.min_w_0()
						.text_size(prelude::px(12.))
						.line_height(prelude::px(17.))
						.text_color(|| prelude::rgb(settings::ink())),
				)
		};

		if let Some(alert) = client.chat_alert.get() {
			let warning = match alert {
				ChatAlert::Confirmed { message, .. } => {
					prelude::set_timeout(Duration::from_secs(3), move || {
						client.chat_alert.set(None)
					});

					return Some(row(message.into(), true));
				},
				ChatAlert::Error(message) => row(message, false),
				ChatAlert::SendPaused => {
					let warning = row("Message not sent. Your draft is still here.".into(), false);

					if matches!(client.workspace_issue.get(), Some(WorkspaceIssue::Quota(_))) {
						warning.child(
							action("Accounts")
								.on_press(move || client.section.set(Section::Accounts)),
						)
					} else if let Some(message) = client.connection_error.get() {
						let recovery = startup::recovery(&message);

						warning.child(
							action(recovery.label)
								.on_press(move || client.connect(recovery.install)),
						)
					} else {
						warning.child(action("Retry connection").on_press(move || client.refresh()))
					}
				},
			};

			return Some(warning.child(workspace::tile(
				"close",
				"Dismiss error",
				|| false,
				move || client.chat_alert.set(None),
			)));
		}

		let notice = client.confirmed_input.get()?;

		// The effect owns the timeout. Changing chats or dismissing the notice cancels it.
		prelude::set_timeout(Duration::from_secs(8), move || client.confirmed_input.set(None));

		let mut confirmation = row("Delivery confirmed.".into(), true);

		if client.selected.get().is_none() {
			confirmation = confirmation.child(
				action("Open conversation").on_press(move || client.open(notice.work.clone())),
			);
		}

		Some(confirmation.child(workspace::tile(
			"close",
			"Dismiss confirmation",
			|| false,
			move || client.confirmed_input.set(None),
		)))
	})
}

fn toolbar_fit(width: f32, label_width: f32) -> ToolbarFit {
	let controls = 2. * (CONTROL + MODEL_GAP) + DICTATE + PRIMARY;
	let available = width - controls - 2. * GROUP_GAP;

	ToolbarFit {
		compact: available < label_width,
		// When no readings fit, only the gap between the action groups remains.
		wrapped: width < controls + CONTROL + GROUP_GAP,
		usage_space: available - label_width,
	}
}

fn toolbar(client: Client) -> impl IntoElement {
	let width = prelude::signal(880.);
	let label_width = prelude::computed(move || options::model_width(client));
	let fit = prelude::computed(move || toolbar_fit(width.get(), label_width.get()));
	let compact = prelude::computed(move || fit.get().compact);
	let wrapped = prelude::computed(move || fit.get().wrapped);
	let room = prelude::computed(move || fit.get().usage_space);
	let diameter =
		motion::extent(move || if compact.get() { CONTROL } else { PRIMARY }, TRANSITION);
	let attach = move || {
		// Keep the editor still even when an import finishes in the next frame.
		let control = button("Conversation actions")
			.test_id("composer-attach")
			.size(prelude::px(CONTROL))
			.tooltip(overlay::trigger_hint("Conversation actions", move || {
				client.composer.menu.get().is_some()
			}))
			.child(
				prelude::when(
					move || client.composer.imports.busy(),
					|| motion::loading("Loading attachments…", toolbar_ink()),
				)
				.otherwise(|| crate::icon("plus", 16., toolbar_ink)),
			);

		popup(client, Menu::Actions, control)
	};
	let dictate = move || {
		symbol_button("microphone", "Dictate into the draft", ACTION_ICON)
			.w(prelude::px(DICTATE))
			.test_id("composer-dictation")
			.on_press(move || voice::dictate(client))
	};
	let model = move || options::model_button(client, compact, label_width, diameter);
	let send = move || {
		view()
			.size(prelude::px(PRIMARY))
			.flex_none()
			.items_center()
			.justify_center()
			.child(primary(client, diameter, None))
	};

	view()
		.on_layout(move |bounds: &Bounds<Points>| width.set(bounds.size.width.0))
		.test_id("composer-action-row")
		.w_full()
		.min_h(prelude::px(PRIMARY))
		.justify_end()
		.child(
			prelude::when(
				move || wrapped.get(),
				move || {
					let row = || view().flex_row().flex_wrap().gap(prelude::px(GAP)).items_center();

					view()
						.gap(prelude::px(GAP))
						.child(
							row()
								.justify_center()
								.child(model())
								.child(options::permission_button(client))
								.child(dictate()),
						)
						.child(row().justify_between().child(attach()).child(send()))
				},
			)
			.otherwise(move || {
				view()
					.flex_row()
					.items_center()
					.justify_between()
					.gap(prelude::px(GROUP_GAP))
					.h(prelude::px(PRIMARY))
					.child(
						view()
							.flex_row()
							.items_center()
							.gap(prelude::px(MODEL_GAP))
							.child(attach())
							.child(model())
							.child(options::permission_button(client)),
					)
					.child(
						view()
							.flex_row()
							.flex_none()
							.items_center()
							.gap(prelude::px(GROUP_GAP))
							.child(usage::line(client, room))
							.child(view().flex_row().items_center().child(dictate()).child(send())),
					)
			}),
		)
}

fn mode(client: Client) -> Primary {
	let state = client.composer;
	let empty = client.draft_is_empty();
	let turn = running_turn(client);

	if turn.is_some()
		&& (empty
			|| state.armed.with(|a| a.as_ref().is_some_and(|(id, _)| Some(id) == turn.as_ref())))
	{
		return Primary::Stop;
	}
	// The command receipt often precedes the native turn. Keep the square
	// while the submitted bubble is still standing in for that turn, without
	// preventing the user from composing and sending their next message.
	if client.pending.get().is_some()
		|| (empty && client.connected.get() && client.input_preview().is_some())
		|| client.snapshot.with(|snapshot| {
			let selected = client.selected.get();

			snapshot.as_ref().is_some_and(|snapshot| {
				snapshot.work_items.iter().any(|work| {
					Some(&work.id) == selected.as_ref()
						&& work.dispatch_state == AgentDispatchStateDto::Dispatching
				})
			})
		}) {
		Primary::Starting
	} else if empty {
		Primary::Live
	} else {
		Primary::Send
	}
}

fn send_mark(advance: bool) -> impl IntoElement {
	crate::icon(if advance { "forward" } else { "send" }, 17., settings::accent)
}

fn primary(client: Client, diameter: Signal<f32>, answer: Option<Answer>) -> impl IntoElement {
	let current =
		prelude::computed(move || if answer.is_some() { Primary::Send } else { mode(client) });
	let label = move || {
		if let Some(answer) = answer {
			answer.label()
		} else if current.get() == Primary::Send
			&& let Some(turn) = running_turn(client)
		{
			if steer_input(client, &turn) {
				"Add to the current response (Enter)"
			} else {
				"Send after the current response (Enter)"
			}
		} else {
			current.get().label()
		}
	};
	// All three marks share one hit area. Reversals start from their current opacity.
	let layer = move |mode| {
		let opacity = motion::extent(
			move || match (mode, current.get()) {
				(Primary::Stop, Primary::Starting) => 0.55,
				(target, current) if target == current => 1.,
				_ => 0.,
			},
			TRANSITION,
		);

		view().absolute().inset_0().items_center().justify_center().opacity(opacity)
	};
	// A pointer parked on Send must not announce voice chat when the reply ends.
	let hovered = prelude::signal(None);

	button("Send")
		.test_id("composer-send")
		.label(label)
		.on_mouse_enter(move |_: &MouseEvent| hovered.set(Some(current.get_untracked())))
		.on_mouse_leave(move |_: &MouseEvent| hovered.set(None))
		.tooltip(overlay::trigger_hint(label, move || {
			hovered.get().is_some_and(|at_entry| at_entry != current.get())
		}))
		.size(move || prelude::px(diameter.get()))
		.when_some(answer, |button, answer| {
			button.opacity(move || if answer.ready() { 1. } else { 0.45_f32 })
		})
		.disabled(move || {
			current.get() == Primary::Starting
				|| answer.is_some_and(|a| client.busy.get() || !a.ready())
		})
		.on_press(move || match current.get() {
			Primary::Live => voice::start(client),
			Primary::Send => match answer {
				Some(answer) => answer.submit(),
				None => submit(client, &client.draft.get()),
			},
			Primary::Stop => {
				client.composer.armed.set(None);
				client.stop();
			},
			Primary::Starting => {},
		})
		.child(layer(Primary::Live).child(crate::icon("waveform", 19., settings::accent)))
		.child(layer(Primary::Send).child(send_mark(answer.is_some_and(Answer::advances))))
		.child(layer(Primary::Stop).child(crate::icon("stop-response", ACTION_ICON, move || {
			if client.composer.armed.get().is_some() {
				settings::palette().status_warning
			} else {
				settings::accent()
			}
		})))
}

#[cfg(test)]
mod tests {
	mod layout_fixture {
		use crate::composer::{panel, tests::file};
		use nsh_core::prelude::{
			Bounds, Component, IntoElement, NoEvent, ParentElement, Points, Scope, Styled, px,
			size, view,
		};

		#[derive(Clone, PartialEq, nsh_core::prelude::Props)]
		pub(super) struct DraftProps {
			pub(super) count: usize,
			pub(super) short: bool,
		}

		pub(super) struct Composer;
		impl Component for Composer {
			type Event = NoEvent;
			type Props = DraftProps;

			fn view(
				DraftProps { count, short }: DraftProps,
				_: Scope<NoEvent>,
			) -> impl IntoElement {
				let client = crate::Client::new();

				client.draft.set("Walk".to_owned());
				client.composer.attachments.set(
					(0..count)
						.map(|i| {
							if short && i == 0 {
								return file("/tmp/Notes");
							}

							file(&format!("/tmp/Long attachment name that must truncate {i}.txt"))
						})
						.collect(),
				);

				view().size_full().child(panel(client))
			}
		}

		pub(super) fn check_actions(
			width: f32,
			bounds: impl Fn(&str) -> Bounds<Points>,
			flat: impl Fn(&str) -> bool,
		) -> Bounds<Points> {
			let send = bounds("composer-send");
			let mic = bounds("composer-dictation");

			assert!(send.size.width >= px(24.) && send.size.height >= px(24.));

			for key in ["composer-dictation", "composer-send"] {
				assert!(flat(key), "{key} should have no resting fill");
			}

			if width >= 352. {
				assert_eq!(send.size, size(px(28.), px(28.)));
				assert_eq!(mic.center().y, send.center().y);
				assert_eq!(mic.size, size(px(20.), px(24.)));
				assert_eq!(send.center().x - mic.center().x, px(24.));
			}

			send
		}
	}

	use nsh_core::{
		ApproxTextEngine, Core, MountItem,
		element::{self, JsEvent, Root, Runtime},
		prelude::{
			self, Bounds, Component, Environment, EventKind, EventPayload, IntoElement, NoEvent,
			ParentElement as _, Points, Scope, Styled as _, view,
		},
	};

	use crate::{
		client::tests::{self},
		composer::{
			self, AgentAttachmentDto, AgentTaskReferenceDto, ConversationWorkingDirectory,
			EntityId, Menu, Primary, State,
		},
	};
	use decodex_protocol::{
		AgentDispatchStateDto, AgentTimelineContent, AgentTimelinePage, PermissionMode, WireText,
	};
	use layout_fixture::{Composer, DraftProps};

	// Feed the native layout events back to the editor, clip and toolbar.
	struct DraftEditorFixture;
	impl Component for DraftEditorFixture {
		type Event = NoEvent;
		type Props = ();

		fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
			let client = crate::Client::new();

			// Exactly six lines fit at full width. A scroller would force more wraps.
			client.draft.set(["Walk along the river to the viewpoint."; 6].join("\n"));

			view().size_full().child(super::editor(client, None))
		}
	}

	pub(super) fn layout_draft(
		core: &mut nsh_core::Core<nsh_core::ApproxTextEngine>,
		mut inspect: impl FnMut(nsh_core::MountItem),
	) {
		for _ in 0..5 {
			core.run_component_tasks();

			let Some(batch) = core.commit() else { return };

			for item in batch.items {
				if let MountItem::Frame { id, frame } = item {
					core.component_event(id, EventKind::Layout, &EventPayload::Layout(frame));
				} else {
					inspect(item);
				}
			}

			let mut events = Vec::new();

			core.take_events(&mut events);

			for event in events {
				if let JsEvent::Event(id, EventKind::ContentSizeChange, payload) = event {
					core.component_event(id, EventKind::ContentSizeChange, &payload);
				}
			}
		}
	}

	#[test]
	fn accepted_input_does_not_flash_voice_before_dispatch_or_block_a_new_draft() {
		tests::run(|client| {
			let mut state = tests::snapshot(&["personal"]);

			client.connected.set(true);
			client.snapshot.set(Some(state.clone().into()));
			client.selected.set(Some("personal".into()));

			assert!(composer::mode(client) == Primary::Live);

			tests::stage_preview(client);

			assert!(composer::mode(client) == Primary::Starting);

			tests::accept_input(client, "personal");

			assert!(composer::mode(client) == Primary::Starting);

			client.draft.set("And the wind?".into());

			assert!(composer::mode(client) == Primary::Send);

			client.draft.set(String::new());

			state.work_items[0].dispatch_state = AgentDispatchStateDto::Running;
			state.work_items[0].active_turn_id = Some("turn".into());

			client.snapshot.set(Some(state.into()));

			assert!(composer::mode(client) == Primary::Stop);
		});
	}

	#[test]
	fn steering_ignores_inherited_boundaries_with_the_same_turn_id() {
		tests::run(|client| {
			let mut state = tests::snapshot(&["personal"]);

			state.work_items[0].dispatch_state = AgentDispatchStateDto::Running;
			state.work_items[0].active_turn_id = Some("turn".into());

			client.snapshot.set(Some(state.into()));
			client.selected.set(Some("personal".into()));

			let mut page: AgentTimelinePage = serde_json::from_value(serde_json::json!({
				"thread_id":"thread-personal", "weather":{}, "entries":[{"position":5,"content":{
					"type":"turn_boundary","turn_id":"turn","completed":true,"status":"completed"
				}}]
			}))
			.unwrap();

			page.source_threads.insert(5, "past".into());
			client.timeline.set(std::rc::Rc::new(vec![page.clone()]));

			assert_eq!(super::running_turn(client).as_deref(), Some("turn"));

			page.source_threads.clear();
			client.timeline.set(std::rc::Rc::new(vec![page]));

			assert!(super::running_turn(client).is_none());
		});
	}

	#[test]
	fn personal_input_steers_only_the_current_user_turn_and_ignores_a_prior_chat_mode() {
		tests::run(|client| {
			let mut state = tests::snapshot(&["personal", "ordinary"]);

			state.assistant.agent_id = Some("personal".into());

			client.snapshot.set(Some(state.into()));
			client.selected.set(Some("personal".into()));

			assert!(!super::steer_input(client, "delivery"));

			let mut page: AgentTimelinePage = serde_json::from_value(serde_json::json!({
				"thread_id":"thread-personal","weather":{},"entries":[{"position":1,"content":{
					"type":"turn_boundary","turn_id":"direct","completed":false
				}}]
			}))
			.unwrap();

			page.entries[0].content = AgentTimelineContent::Item {
				turn_id: "direct".into(),
				item_id: "question".into(),
				kind: "userMessage".into(),
				text: "How much time do we have?".into(),
				phase: None,
				truncated: false,
				answers: Vec::new(),
				attachments: Vec::new(),
				activity: None,
				collaboration: None,
			};

			client.composer.steer.set(false);
			client.timeline.set(std::rc::Rc::new(vec![page.clone()]));

			assert!(super::steer_input(client, "direct"));
			assert!(!super::steer_input(client, "delivery"));

			page.source_threads.insert(1, "prior".into());
			client.timeline.set(std::rc::Rc::new(vec![page]));

			assert!(!super::steer_input(client, "direct"));

			client.selected.set(Some("ordinary".into()));

			assert!(!super::steer_input(client, "regular"));

			client.composer.steer.set(true);

			assert!(super::steer_input(client, "regular"));
		});
	}

	#[test]
	fn toolbar_keeps_the_primary_action_visible_as_the_column_narrows() {
		for (width, compact, wrapped) in [
			(500., false, false),
			(300., false, false),
			(170., true, false),
			(128., true, false),
			(127., true, true),
			(95., true, true),
		] {
			let fit = super::toolbar_fit(width, 106.);

			assert_eq!((fit.compact, fit.wrapped), (compact, wrapped));
			assert_eq!(fit.usage_space >= 140., width == 500.);

			let accelerated = super::toolbar_fit(width, 144.);

			assert_eq!(accelerated.wrapped, fit.wrapped);
			assert_eq!(accelerated.usage_space, fit.usage_space - 38.);
		}
	}

	fn file(path: &str) -> AgentAttachmentDto {
		AgentAttachmentDto {
			path: ConversationWorkingDirectory::new(path).expect("fixture path"),
			image: false,
			skill_name: None,
		}
	}

	#[test]
	fn drafts_and_late_acceptance_are_scoped_to_the_originating_project() {
		let runtime = Runtime::default();
		let _entered = runtime.enter();
		let (owner, state) = element::create_root(State::new);
		let project = Some("forecast".to_owned());

		state.select(None, project.clone());
		state.cwd.set(Some("/reports".into()));
		state.menu.set(Some(Menu::Actions));
		state.attachments.set(vec![file("/quarter-1.csv")]);
		state.references.set(vec![AgentTaskReferenceDto {
			work_id: EntityId::new("review").expect("work"),
			thread_id: WireText::new("review-1").expect("thread"),
			title: WireText::new("Source review").expect("reference title"),
		}]);

		assert!(state.has_attachments_or_references());

		let sent = state.current();

		state.attachments.update(|items| items.push(file("/quarter-2.csv")));

		state.execution.update(|choice| choice.permission_mode = Some(PermissionMode::ReadOnly));

		state.select(None, None);

		assert!(!state.has_attachments_or_references());
		assert!(state.menu.get().is_none());
		assert_eq!(state.cwd.get(), None);

		state.cwd.set(Some("/chats".into()));
		state.consume(None, project.clone(), &sent);

		assert_eq!(state.cwd.get().as_deref(), Some("/chats"));

		state.select(None, project);

		assert_eq!(state.cwd.get(), None);
		assert_eq!(state.attachments.get(), [file("/quarter-2.csv")]);
		assert!(state.references.get().is_empty());
		assert_eq!(state.execution.get().permission_mode, Some(PermissionMode::ReadOnly));

		owner.dispose();
	}

	fn mount_draft(width: f32, count: usize, short: bool) -> Core<ApproxTextEngine> {
		let window = prelude::size(prelude::px(width), prelude::px(480.));
		let mut core = Core::new(ApproxTextEngine, window);

		core.set_environment(Environment {
			window,
			reduce_motion: true,
			pixel_ratio: 2.,
			os: nsh_core::platform::Os::MacOs,
			..Default::default()
		});
		core.mount_root(&Root::new::<Composer>(move || DraftProps { count, short }));

		core
	}

	fn check_attachment_layout(
		label: &str,
		bounds: impl Fn(&str) -> Bounds<Points>,
	) -> Bounds<Points> {
		let surface = bounds("agent-composer");
		let attach = bounds("composer-attach");
		let editor = bounds("composer-editor-area");
		let first = bounds("draft-attachment");
		let remove_bounds = bounds(&format!("Remove {label}"));
		let filename = bounds(label);
		let divider = bounds("composer-attachment-divider");

		assert_eq!(divider.left() - surface.left(), prelude::px(13.));
		assert_eq!(surface.right() - divider.right(), prelude::px(13.));
		assert_eq!(divider.size.height, prelude::px(0.5));
		assert_eq!(editor.top() - divider.bottom(), prelude::px(2.));
		assert_eq!(first.size.height, attach.size.height);
		assert_eq!(first.left(), attach.left());
		assert_eq!(first.center().y - surface.top(), prelude::px(19.));
		assert!(first.bottom() < divider.top());
		assert!(filename.left() >= first.left());
		assert_eq!(remove_bounds.size, prelude::size(prelude::px(20.), prelude::px(24.)));
		assert_eq!(remove_bounds.right(), first.right());
		assert!(filename.right() <= remove_bounds.left());

		first
	}

	#[tokio::test]
	async fn the_editor_reclaims_the_scroller_width_when_a_draft_fits_again() {
		let window = |width| prelude::size(prelude::px(width), prelude::px(480.));
		let mut core = Core::new(ApproxTextEngine, window(558.));

		core.mount_root(&Root::new::<DraftEditorFixture>(|| ()));

		let mut scroller = None;

		for (width, expected) in [(558., false), (151., true), (558., false)] {
			core.set_viewport(window(width));

			layout_draft(&mut core, |item| {
				if let MountItem::Input { config, .. } = item {
					scroller = Some(config.scrollbar_visible);
				}
			});

			assert_eq!(scroller, Some(expected), "editor width {width}");
		}
	}

	#[tokio::test]
	async fn the_composer_keeps_its_visible_gutters_when_content_wraps() {
		const LONG: &str = "Long attachment name that must truncate 0.txt";

		for (width, count, short) in [
			(912., 0, false),
			(912., 1, false),
			(912., 1, true),
			(590., 1, true),
			(590., 2, true),
			(352., 6, false),
			(224., 1, true),
			(208., 4, false),
			(184., 1, false),
			(183., 1, true),
		] {
			let label = if short { "Notes" } else { LONG };
			let mut core = mount_draft(width, count, short);
			let mut nodes = std::collections::HashMap::new();
			let mut fills = std::collections::HashMap::new();
			let mut chips = vec![];

			layout_draft(&mut core, |item| match item {
				MountItem::ViewStyle { id, style } => {
					fills.insert(id, style.background_color);
				},
				MountItem::ViewProps { id, props } => {
					if let Some(key) = props.test_id.or(props.accessibility.label) {
						if key.as_ref() == "draft-attachment" {
							chips.push(id);
						}

						nodes.insert(key.to_string(), id);
					}
				},
				MountItem::Text { id, text, .. } if text.text == label => {
					nodes.insert(label.to_owned(), id);
				},
				_ => {},
			});

			if let Some(id) = chips.into_iter().find(|&id| core.measure(id).is_some()) {
				nodes.insert("draft-attachment".into(), id);
			}

			let bounds = |name: &str| {
				let item = core
					.measure(nodes[name])
					.unwrap_or_else(|| panic!("unmounted {name} at {width}"));

				Bounds::new(item.page, item.frame.size)
			};
			let surface = bounds("agent-composer");
			let attach = bounds("composer-attach");
			let send = layout_fixture::check_actions(width, bounds, |key| {
				fills.get(&nodes[key]).is_none_or(|color| color.0 == 0)
			});
			let editor = bounds("composer-editor-area");

			assert_eq!(attach.size, prelude::size(prelude::px(24.), prelude::px(24.)));
			assert_eq!(attach.center().x - surface.left(), prelude::px(19.));
			assert_eq!(surface.right() - send.center().x, prelude::px(19.));
			assert_eq!(surface.bottom() - send.center().y, prelude::px(19.));
			assert_eq!(attach.center().y, send.center().y);
			assert_eq!(editor.bottom(), bounds("composer-action-row").top());

			if count == 0 {
				assert_eq!(surface.size.height, prelude::px(64.));
			}
			if count > 0 {
				let first = check_attachment_layout(label, bounds);

				core.component_event(
					nodes["draft-attachment"],
					EventKind::Press,
					&EventPayload::None,
				);

				let _ = core.commit();
				let remove = nodes[&format!("Remove {label}")];

				assert!(core.measure(remove).is_some(), "pressing a label must keep the file");
				assert!(
					first.right() <= surface.right() - prelude::px(7.),
					"At {width} pt, {first:?} extends past {surface:?}"
				);

				// The clip still has its old height on the first frame after removal.
				// Keep the last line by the toolbar and return focus from the deleted button.
				core.component_event(remove, EventKind::Focus, &EventPayload::None);

				assert!(core.component_event(remove, EventKind::Press, &EventPayload::None));

				let batch = core.commit().expect("remove the attachment");

				assert!(core.measure(remove).is_none());

				let id = nodes["composer-editor-area"];

				assert!(
					batch.items.iter().any(|item| matches!(item,
						MountItem::Command { id: target, command: nsh_core::Command::Focus }
							if *target == id
					)),
					"removing the focused button must return focus to the draft"
				);

				let input = core.measure(id).unwrap();
				let actions = core.measure(nodes["composer-action-row"]).unwrap();

				assert_eq!(input.page.y + input.frame.size.height, actions.page.y);
			}
		}
	}
}
