//! Model and permission observations are scoped to the selected service, thread and folder.
mod speed;

pub(crate) use speed::default_speed_hint;

use std::{
	cmp::Reverse,
	env,
	rc::Rc,
	time::{Duration, Instant},
};

use nsh_base::{Slider, SliderApi, SliderElement, SliderValue};
use nsh_core::{
	TouchEvent, TouchPhase,
	element::{self, LayoutCurve, LayoutTransition, desktop, desktop::WindowRef},
	keymap::When,
	prelude::{
		self, AccessibilityRole, Accessible, Bounds, ComponentBuilder, Element, ElementRef,
		FluentBuilder, Interactive, IntoElement, KeyOptions, Memo, MouseEvent, ParentElement,
		PointerEvents, Points, Signal, Stored, Styled, View, view,
	},
};

use crate::{
	Section,
	composer::{self, CONTROL, Client, GAP, Menu, creation_defaults, welcome},
	motion::{self, HOVER_DELAY},
	option_keys::OptionKeys,
	overlay,
	settings::{self, CYCLE_REASONING, CYCLE_SPEED},
	work,
};
use decodex_protocol::{
	AgentActionDto, AgentCapabilitiesResult, AgentClient, AgentDispatchStateDto,
	AgentExecutionOverrides, AgentModelDto, AgentModelSettingsResult, AgentPermissionState,
	AgentSnapshotDto, AssistantCommand, AssistantSpeedScope, ConversationModel,
	ConversationReasoningEffort, ConversationWorkingDirectory, EntityId, InitialExecutionDefaults,
	InitialModelCatalogRequest, InitialModelCatalogResult, MAX_HISTORY_INLINE_BYTES,
	ModelCatalogPurpose, PermissionMode, ServiceTier, WireText,
};

const CATALOG_FRESHNESS: Duration = Duration::from_secs(5 * 60);
const LEVEL_GAP: f32 = 6.;
// The lightning artwork already has side bearings inside the 18-point slot.
const BOLT_GAP: f32 = 1.;
const BOLT: f32 = 18.;
const MODEL_MAX: f32 = 180.;
const EFFORT_MAX: f32 = 124.;
// The thumb clears the menu edges and the tick row stays below its shadow.
const SLIDER_INSET: f32 = 10.;

#[derive(Clone, Copy)]
pub(super) struct State {
	catalog: Signal<Rc<Catalog>>,
	permissions: Signal<Option<Rc<AgentPermissionState>>>,
	review: Signal<u64>,
	refresh: Signal<u64>,
	settings_read: Stored<u64>,
}
impl State {
	pub(super) fn new() -> Self {
		Self {
			catalog: prelude::signal(Rc::new(Catalog::default())),
			permissions: prelude::signal(None),
			review: prelude::signal(0),
			refresh: prelude::signal(0),
			settings_read: prelude::stored(0),
		}
	}

	pub(super) fn refresh_settings(self) {
		self.refresh.update(|revision| *revision += 1);
	}

	fn begin_settings_read(self) -> u64 {
		self.settings_read.with(|read| {
			*read += 1;

			*read
		})
	}

	pub(super) fn review(self) {
		self.review.update(|revision| *revision += 1);
	}
}

#[derive(Default)]
struct CatalogRefresh {
	due: Option<Instant>,
	failures: usize,
}
impl CatalogRefresh {
	fn schedule(&mut self, available: bool, now: Instant) -> Duration {
		let delay = if available {
			self.failures = 0;

			CATALOG_FRESHNESS
		} else {
			let retry = [5, 15, 30, 60].get(self.failures).copied();

			self.failures = self.failures.saturating_add(1);

			retry.map_or(CATALOG_FRESHNESS, Duration::from_secs)
		};

		self.due = Some(now + delay);

		delay
	}

	fn take_due(&mut self, now: Instant) -> bool {
		self.due.take_if(|deadline| *deadline <= now).is_some()
	}
}

// Preserve the button geometry while a new account supplies its own choices.
// These are display strings only. No settings or permissions survive the handoff.
#[derive(Clone, PartialEq)]
struct DraftCaption {
	name: String,
	level: Option<String>,
	bolt: Option<&'static str>,
}

#[derive(Clone, Default, PartialEq)]
struct Catalog {
	handoff: Option<DraftCaption>,
	account: Option<EntityId>,
	observed: bool,
	initial: bool,
	provider_refusal: Option<AgentModelSettingsResult>,
	memory_enabled: Option<bool>,
	models: Vec<AgentModelDto>,
	settings: InitialExecutionDefaults,
}
impl Catalog {
	fn apply_settings(&mut self, source: &Source, observation: AgentModelSettingsResult) -> bool {
		let (AgentModelSettingsResult::Available { work_id, thread_id, account_id, .. }
		| AgentModelSettingsResult::ProviderMismatch { work_id, thread_id, account_id, .. }
		| AgentModelSettingsResult::ProviderUnavailable {
			work_id, thread_id, account_id, ..
		}) = &observation
		else {
			return false;
		};

		if source.work.as_deref() != Some(work_id.as_str())
			|| source.thread.as_deref() != Some(thread_id.as_str())
			|| source.account.as_ref().is_some_and(|selected| selected != account_id)
		{
			return false;
		}

		if let AgentModelSettingsResult::Available {
			account_id,
			model,
			reasoning_effort,
			service_tier,
			..
		} = observation
		{
			let Some(model) = model.and_then(|value| ConversationModel::new(value.as_str()).ok())
			else {
				return false;
			};

			self.account = Some(account_id);
			self.settings = InitialExecutionDefaults {
				model: Some(model),
				reasoning_effort: reasoning_effort
					.and_then(|value| ConversationReasoningEffort::new(value.as_str()).ok()),
				service_tier: service_tier
					.and_then(|tier| ServiceTier::new(tier.as_str()).ok())
					.or_else(|| Some(ServiceTier::standard())),
			};
			self.provider_refusal = None;
		} else {
			self.provider_refusal = Some(observation);
		}

		true
	}

	fn needs_initial_retry(&self) -> bool {
		// During handoff the model list can arrive before the new thread's settings.
		// A new draft with no configured default is a valid choice, however.
		self.provider_refusal.is_none()
			&& (self.models.is_empty() || (!self.initial && self.settings.model.is_none()))
	}
}

#[derive(Clone, PartialEq)]
struct Source {
	work: Option<String>,
	thread: Option<String>,
	runtime: Option<EntityId>,
	account: Option<EntityId>,
	initial: Option<InitialModelCatalogRequest>,
}

#[derive(Clone, PartialEq)]
enum Turn {
	Running(String),
	Idle(i64),
}

pub(super) fn initial_request(client: Client) -> Option<InitialModelCatalogRequest> {
	let project_id = client.project.get();
	let snapshot = client.snapshot.get()?;
	let project = snapshot.projects.iter().find(|project| Some(&project.id) == project_id.as_ref());
	let directory = client
		.composer
		.cwd
		.get()
		.or_else(|| project.map(|project| project.directory.clone()))
		.or_else(|| env::var("HOME").ok())?;

	Some(InitialModelCatalogRequest {
		working_directory: ConversationWorkingDirectory::new(directory).ok()?,
		purpose: ModelCatalogPurpose::Agent,
		account_id: None,
	})
}

pub(super) fn observe(client: Client) {
	let state = client.composer.options;
	let context = prelude::computed(move || source(client));
	// A notification carries no choices. Re-read the current source using the same filters.
	// Keep it out of the source identity so an open menu and the draft survive a refresh.
	let revision = prelude::computed(move || catalog_revision(client));
	let window = desktop::current_window();
	let schedule = observe_catalog_source(client, context, &window);

	prelude::effect(move || {
		let selected = context.get();
		let refresh = (state.refresh.get(), revision.get());

		schedule.with(|refresh| refresh.due = None);

		let window = window.clone();
		let wait_for_refresh = async move |available| {
			let delay = schedule.with(|refresh| refresh.schedule(available, Instant::now()));

			prelude::timer(delay).await;

			// A closed picker waits for focus or the next open. Retry an unavailable list
			// while visible so the disabled control can recover.
			window.state().is_none_or(|s| s.focused)
				&& (!available || client.composer.menu.get() == Some(Menu::Model))
				&& schedule.with(|refresh| refresh.take_due(Instant::now()))
		};
		let (Some(profile), Some(selected)) = (client.profile.get(), selected) else { return };

		if selected.thread.is_some() {
			observe_turn_settings(client, selected.clone());
		}

		prelude::spawn(async move {
			let mut retry_initial_read = true;

			loop {
				let source = selected.clone();
				let service = AgentClient::new(profile.clone());
				let remembered = if source.initial.is_some() {
					creation_defaults::recent()
				} else {
					InitialExecutionDefaults::default()
				};
				let refused = state.catalog.with(|v| v.provider_refusal.is_some());
				let read = state.begin_settings_read();
				let result = crate::background(async move {
					read_catalog(service, source, remembered, refused).await
				})
				.await;

				if context.get() != Some(selected.clone())
					|| refresh != (state.refresh.get(), revision.get())
				{
					return;
				}

				let result = result.ok().flatten();

				// A transient read failure on the same account must not re-enable the editor.
				if result.is_none() && refused {
					if !wait_for_refresh(false).await {
						return;
					}

					continue;
				}

				let mut catalog =
					result.unwrap_or_else(|| Catalog { observed: true, ..Default::default() });

				if read != state.settings_read.get() {
					// A newer turn owns the settings, even if the model list arrived later.
					let current = state.catalog.get();

					catalog.account = current.account.clone();
					catalog.settings = current.settings.clone();
					catalog.provider_refusal = current.provider_refusal.clone();
				}
				if retry_initial_read && catalog.needs_initial_retry() {
					retry_initial_read = false;

					prelude::timer(Duration::from_millis(300)).await;

					continue;
				}

				retry_initial_read = false;

				if catalog.settings.model.is_none() {
					catalog.settings = state.catalog.get().settings.clone();
				}

				let refused = catalog.provider_refusal.is_some();
				let available = !catalog.models.is_empty() && !refused;

				state.catalog.set(Rc::new(catalog));

				if !available && refused && client.composer.menu.get() == Some(Menu::Model) {
					client.composer.menu.set(None);
				}
				if !wait_for_refresh(available).await {
					return;
				}
			}
		});
	});

	observe_permissions(client, context);
}

pub(super) fn provider_refusal(client: Client) -> Option<AgentModelSettingsResult> {
	client.composer.options.catalog.with(|catalog| catalog.provider_refusal.clone())
}

pub(super) fn remember(client: Client) {
	let Some(model) = selected_model(client) else { return };
	let tier = personal_speed(client, Some(&model)).unwrap_or_else(ServiceTier::standard);

	creation_defaults::remember(InitialExecutionDefaults {
		model: Some(model.model.clone()),
		reasoning_effort: effort(client),
		service_tier: Some(tier),
	});
}

pub(super) fn execution(client: Client) -> AgentExecutionOverrides {
	let mut choice = client.composer.execution.get();

	if choice.permission_mode.is_none() && uses_creation_defaults(client) {
		choice.permission_mode = Some(creation_defaults::permissions());
	}

	if let Some(model) = selected_model(client) {
		let requested = speed(client);
		let effective = model.effective_service_tier(&requested);
		let initial = client.composer.options.catalog.get().initial;

		if initial || choice.reasoning_effort.is_some() {
			choice.reasoning_effort = effort(client);
		}
		if initial {
			// Carry this draft's resolved settings into native creation, never into a resumed
			// thread.
			choice.model = Some(model.model);
			choice.service_tier = Some(effective);
		} else if effective != requested {
			choice.service_tier = Some(effective);
		}
	}

	choice
}

pub(super) fn model_width(client: Client) -> f32 {
	let width = super::measure_toolbar_labels();
	let name = width(&model_label(client)).min(MODEL_MAX);
	let effort =
		displayed_effort(client).map_or(0., |level| LEVEL_GAP + width(&level).min(EFFORT_MAX));
	let speed = acceleration(client).map_or(0., |_| BOLT_GAP + BOLT);

	(2. * GAP + name + effort + speed).max(CONTROL)
}

pub(super) fn model_button(
	client: Client,
	compact: Memo<bool>,
	label_width: Memo<f32>,
	diameter: Signal<f32>,
) -> impl IntoElement {
	model_shortcuts(client, None);

	let width =
		motion::extent(move || if compact.get() { CONTROL } else { label_width.get() }, 140.);
	let available = move || !client.composer.options.catalog.get().models.is_empty();
	let speed = prelude::computed(move || acceleration(client));
	let level = prelude::computed(move || displayed_effort(client));
	let trigger = composer::button("Model, reasoning and speed for the next turn")
		.test_id("composer-model")
		.h(move || prelude::px(diameter.get()))
		.min_w(prelude::px(CONTROL))
		.w(move || prelude::px(width.get()))
		.flex_none()
		.justify_start()
		.overflow_hidden()
		.px(prelude::px(GAP))
		.disabled(move || !client.composer.options.catalog.get().observed)
		.opacity(move || if available() { 1.0_f32 } else { 0.72_f32 })
		.label(move || model_button_label(client))
		.child(prelude::dynamic(move || {
			if compact.get() {
				return speed.get().map_or_else(
					|| crate::icon("settings", 16., super::toolbar_ink),
					|symbol| crate::icon(symbol, 16., settings::accent),
				);
			}

			// Only the trailing edge moves. Preserve the text nodes at their natural widths
			// while the button clips or reveals the end of the row.
			view()
				.flex_row()
				.items_center()
				.flex_none()
				.child(
					super::toolbar_text(move || model_label(client))
						.max_w(prelude::px(MODEL_MAX))
						.truncate(),
				)
				.child(
					super::toolbar_text(move || level.get().unwrap_or_default())
						.ml(move || prelude::px(if level.get().is_some() { LEVEL_GAP } else { 0. }))
						.max_w(prelude::px(EFFORT_MAX))
						.truncate(),
				)
				.child(
					view()
						.size(prelude::px(BOLT))
						.ml(prelude::px(BOLT_GAP))
						.flex_none()
						.transition_opacity()
						.duration(super::motion_ms)
						.ease_out()
						.opacity(move || if speed.get().is_some() { 1.0_f32 } else { 0. })
						.child(prelude::dynamic(move || {
							crate::icon(speed.get().unwrap_or("fast"), BOLT, settings::accent)
						})),
				)
				.into_element()
		}));

	composer::popup(client, Menu::Model, trigger)
}

pub(super) fn model_menu(client: Client, initial: ElementRef) -> impl IntoElement {
	settings::retain_controls();

	let status = prelude::computed(move || {
		client.composer.options.catalog.with(|c| (c.observed, c.models.is_empty()))
	});

	prelude::dynamic(move || {
		let (loaded, empty) = status.get();

		if !loaded {
			return view().child(note("Loading models…")).into_element();
		}
		if empty {
			return view()
				.child(note("Could not load models. Check the working folder and account."))
				.child(OptionKeys::new(initial).attach(
					super::choice("Retry", false),
					true,
					move || {
						client
							.composer
							.options
							.catalog
							.update(|c| Rc::make_mut(c).observed = false);

						client.composer.options.refresh_settings();
					},
				))
				.into_element();
		}

		model_choices(client, initial).into_element()
	})
}

pub(super) fn permission_button(client: Client) -> impl IntoElement {
	let label = move || permission_label(client);
	let trigger = composer::button("Permissions")
		.test_id("composer-permissions")
		.size(prelude::px(CONTROL))
		.label(label)
		.tooltip(overlay::trigger_hint(label, move || client.composer.menu.get().is_some()))
		.child(prelude::dynamic(move || {
			crate::icon(
				current_permission(client).map_or("shield", shield),
				16.,
				super::toolbar_ink,
			)
		}));

	composer::popup(client, Menu::Permissions, trigger)
}

pub(super) fn permissions(client: Client, initial: ElementRef) -> impl IntoElement {
	let selection =
		prelude::computed(move || (uses_creation_defaults(client), current_permission(client)));

	prelude::dynamic(move || {
		let keys = OptionKeys::new(initial);
		let (creating, current) = selection.get();
		let review = client.composer.options.permissions.get();
		let deferred = matches!(review.as_deref(), Some(AgentPermissionState::NotConnected));

		// A live thread must wait for Codex to report which profiles can be selected.
		if !creating && review.is_some() {
			element::after_render(move || {
				if client.composer.menu.get() == Some(Menu::Permissions) {
					initial.focus();
				}
			});
		}

		let mut menu = view().gap(prelude::px(2.));
		let allowed_mode = |mode: PermissionMode| {
			creating || deferred || allowed(review.as_deref(), mode.profile())
		};
		let (active, custom) = permission_focus(review.as_deref(), creating || deferred, current);

		for mode in PermissionMode::ALL {
			let enabled = allowed_mode(mode);

			menu = menu.child(
				composer::button(mode.label())
					.px(prelude::px(8.))
					.py(prelude::px(5.))
					.gap(prelude::px(8.))
					.disabled(!enabled)
					.when(enabled, |item| {
						keys.attach(item, active == Some(mode), move || {
							choose_permission(client, mode.profile(), Some(mode))
						})
					})
					.opacity(if enabled { 1. } else { 0.55 })
					.child(crate::icon(shield(mode), 14., settings::muted))
					.child(
						view()
							.flex_1()
							.gap(prelude::px(2.))
							.child(
								prelude::text(mode.label())
									.text_size(prelude::px(12.))
									.text_color(|| prelude::rgb(settings::ink())),
							)
							.child(
								prelude::text(mode.description())
									.text_size(prelude::px(11.))
									.line_height(prelude::px(15.))
									.text_color(|| prelude::rgb(settings::muted())),
							),
					)
					.when(current == Some(mode), |choice| {
						choice.child(crate::icon("confirm", 12., settings::ink))
					}),
			);
		}

		if creating {
			menu = menu.child(note("This choice applies only to this draft."));
		} else {
			match review.as_deref() {
				Some(AgentPermissionState::Available { profiles, profile_id, .. }) => {
					for entry in profiles.iter().filter(|entry| {
						!entry.id.as_str().starts_with(':')
							&& allowed(review.as_deref(), entry.id.as_str())
					}) {
						let id = entry.id.clone();
						let focused = custom == Some(&id);

						menu = menu.child(keys.attach(
							super::choice(id.as_str().to_owned(), profile_id.as_ref() == Some(&id)),
							focused,
							move || choose_permission(client, id.as_str(), None),
						));
					}
				},
				Some(AgentPermissionState::NotConnected) =>
					menu = menu.child(note("Your choice applies to the next message.")),
				Some(AgentPermissionState::Unsupported) =>
					menu = menu.child(note("This version of Codex cannot change permissions.")),
				Some(AgentPermissionState::Pending { .. } | AgentPermissionState::Unavailable) => {
					menu = menu.child(note("Could not confirm permissions.")).child(keys.attach(
						super::choice("Retry", false),
						true,
						move || client.composer.options.review(),
					));
				},
				None => menu = menu.child(note("Checking permissions…")),
			}
		}

		prelude::scroll()
			.max_h(move || prelude::px((prelude::window().height.0 - 90.).clamp(170., 480.)))
			.child(menu)
	})
}

pub(super) fn subagent_speed(client: Client) -> View {
	let work = client.selected.get();
	let supports = move |tier: &ServiceTier| {
		*tier == ServiceTier::standard()
			|| selected_model(client).is_some_and(|model| {
				model.service_tiers.iter().any(|advertised| &advertised.id == tier)
			})
	};

	view()
		.gap(prelude::px(2.))
		.child(note(
			"Add a request to your draft. If the subagent can’t use this speed, it inherits the current speed.",
		))
		.children(
			[
				ServiceTier::standard(),
				ServiceTier::priority(),
				ServiceTier::new("ultrafast").expect("built-in service tier"),
			]
			.into_iter()
			.filter(supports)
			.map(|tier| {
				let work = work.clone();

				composer::row(format!("Add {} instruction", speed_label(tier.as_str())), false, move || {
					if work.is_none() || work != super::speed_target(client) || !supports(&tier) {
						return;
					}
					if !client.composer.composing.get()
						&& let Some(text) = subagent_instruction(&tier, &client.draft.get())
					{
						client.draft.set(text);

						work::reset_inspector();

						client.composer.focus();
					} else {
						client.chat_error(
							"Could not add the speed instruction. Your draft is still here.".into(),
						);
					}
				})
			}),
		)
}

pub(crate) fn memory_enabled(client: Client) -> Option<bool> {
	client.composer.options.catalog.with(|catalog| catalog.memory_enabled)
}

pub(crate) fn available_efforts(client: Client) -> Vec<ConversationReasoningEffort> {
	client.composer.options.catalog.with(|catalog| {
		let mut available = Vec::new();

		for level in catalog.models.iter().flat_map(|model| &model.efforts) {
			if !available.contains(level) {
				available.push(level.clone());
			}
		}

		available
	})
}

pub(crate) fn effort_label(level: &ConversationReasoningEffort) -> String {
	match level {
		ConversationReasoningEffort::XHigh => "Extra High".into(),
		ConversationReasoningEffort::Custom(_) => level.as_str().into(),
		_ => format!("{level:?}"),
	}
}

pub(crate) fn speed_label(id: &str) -> &str {
	match id {
		"default" => "Standard",
		"priority" => "Fast",
		"ultrafast" => "Ultrafast",
		_ => id,
	}
}

pub(crate) fn current_chat_model(
	client: Client,
) -> (Option<ConversationModel>, Vec<AgentModelDto>) {
	(model(client), client.composer.options.catalog.get().models.clone())
}

pub(crate) fn pick_chat_model(client: Client, id: &str) {
	let (_, latest) = current_chat_model(client);

	if let Some(model) = latest.iter().find(|item| item.model.as_str() == id) {
		choose_model(client, model);
	}
}

fn observe_catalog_source(
	client: Client,
	context: Memo<Option<Source>>,
	window: &WindowRef,
) -> Stored<CatalogRefresh> {
	let state = client.composer.options;
	let schedule = prelude::stored(CatalogRefresh::default());
	let refresh_if_due = move || {
		if schedule.with(|refresh| refresh.take_due(Instant::now())) {
			state.refresh_settings();
		}
	};

	window.on_focus_change(move |focused| {
		if focused {
			refresh_if_due();
		}
	});

	prelude::effect(move || {
		if client.composer.menu.get() == Some(Menu::Model) {
			refresh_if_due();
		}
	});

	// A new source cancels its predecessor's task. Unrelated snapshot refreshes retain the
	// existing editor, catalog and native observations.
	let previous = prelude::stored(None::<Source>);

	prelude::effect(move || {
		let next = context.get();
		let old = previous.replace(next.clone());

		schedule.replace(CatalogRefresh::default());

		let pending = prelude::untracked(|| pending_catalog(client, old.as_ref(), next.as_ref()));

		state.catalog.set(Rc::new(pending));
	});

	schedule
}

// A short turn can start and finish between snapshots. Ignore activity within the same turn.
fn turn(client: Client) -> Option<Turn> {
	let id = client.selected.get()?;
	let snapshot = client.snapshot.get()?;
	let work = snapshot.work_items.iter().find(|work| work.id == id)?;

	match work.dispatch_state {
		AgentDispatchStateDto::Running => work.active_turn_id.clone().map(Turn::Running),
		AgentDispatchStateDto::Idle => Some(Turn::Idle(work.updated_at_micros)),
		AgentDispatchStateDto::Dispatching | AgentDispatchStateDto::Unknown => None,
	}
}

fn source(client: Client) -> Option<Source> {
	let snapshot = client.snapshot.get()?;
	let work = client.selected.get();
	let thread = if let Some(id) = &work {
		snapshot.work_items.iter().find(|item| &item.id == id)?.codex_thread_id.clone()
	} else {
		None
	};
	let initial = if thread.is_none() { Some(initial_request(client)?) } else { None };
	let account = thread.as_ref().and_then(|_| client.timeline_mode.get().account().cloned());

	Some(Source { work, thread, runtime: snapshot.runtime_source.clone(), account, initial })
}

fn pending_catalog(client: Client, previous: Option<&Source>, next: Option<&Source>) -> Catalog {
	let same_draft = previous
		.zip(next)
		.is_some_and(|(a, b)| a.initial.is_some() && a.initial == b.initial && a.work == b.work);
	let mut pending = Catalog::default();

	if same_draft {
		let old = client.composer.options.catalog.get();

		pending.handoff = old.handoff.clone().or_else(|| {
			selected_model(client).map(|model| DraftCaption {
				name: model.name,
				level: displayed_effort(client),
				bolt: acceleration(client),
			})
		});
	}

	pending
}

fn on_turn_change(client: Client, changed: impl Fn(Turn) + 'static) {
	let revision = prelude::computed(move || turn(client));
	// The full catalog read already covers this source's first snapshot.
	let previous = prelude::stored(revision.get_untracked());

	prelude::effect(move || {
		let current = revision.get();

		if previous.replace(current.clone()) != current
			&& let Some(current) = current
		{
			changed(current);
		}
	});
}

fn observe_turn_settings(client: Client, selected: Source) {
	let state = client.composer.options;

	on_turn_change(client, move |current| {
		let Some(profile) = client.profile.get() else { return };
		let selected = selected.clone();
		let Some(work) = selected.work.as_deref().and_then(|id| EntityId::new(id).ok()) else {
			return;
		};
		let read = state.begin_settings_read();

		prelude::spawn(async move {
			let Ok(Ok(observation)) =
				crate::background(
					async move { AgentClient::new(profile).model_settings(work).await },
				)
				.await
			else {
				return;
			};

			apply_turn_settings(client, &selected, current, read, observation);
		});
	});
}

fn apply_turn_settings(
	client: Client,
	selected: &Source,
	current: Turn,
	read: u64,
	observation: AgentModelSettingsResult,
) {
	let state = client.composer.options;

	if read != state.settings_read.get()
		|| turn(client) != Some(current)
		|| source(client).as_ref() != Some(selected)
	{
		return;
	}

	let mut catalog = state.catalog.get();

	if Rc::make_mut(&mut catalog).apply_settings(selected, observation) {
		if catalog.provider_refusal.is_some() && client.composer.menu.get() == Some(Menu::Model) {
			client.composer.menu.set(None);
		}

		state.catalog.set(catalog);
	}
}

fn catalog_revision(client: Client) -> Option<u32> {
	let snapshot = client.snapshot.get()?;

	snapshot.runtime_source.as_ref()?;

	snapshot.model_catalog_revision.map(|revision| revision.get())
}

fn observe_permissions(client: Client, context: Memo<Option<Source>>) {
	let state = client.composer.options;
	let dispatch = prelude::computed(move || {
		let id = client.selected.get()?;
		let snapshot = client.snapshot.get()?;
		let work = snapshot.work_items.iter().find(|work| work.id == id)?;

		Some((work.dispatch_state, work.active_turn_id.clone()))
	});

	prelude::effect(move || {
		let revision = state.review.get();
		let status = dispatch.get();
		let selected = context.get();

		state.permissions.set(None);

		if client.busy.get() {
			return;
		}

		let Some(Source { work: Some(work), thread, .. }) = selected.as_ref() else { return };
		let Some(thread) = thread.clone() else {
			state.permissions.set(Some(Rc::new(AgentPermissionState::NotConnected)));

			return;
		};
		let (Some(profile), Ok(work_id)) = (client.profile.get(), EntityId::new(work.clone()))
		else {
			return;
		};

		prelude::spawn(async move {
			let result = crate::background(async move {
				AgentClient::new(profile)
					.permission_profiles(work_id.clone())
					.await
					.ok()
					.filter(|state| permission_matches(state, &work_id, &thread))
			})
			.await;

			if context.get() == selected
				&& revision == state.review.get()
				&& dispatch.get() == status
			{
				state.permissions.set(Some(Rc::new(
					result.ok().flatten().unwrap_or(AgentPermissionState::Unavailable),
				)));
			}
		});
	});
}

fn version(model: &str) -> Vec<u32> {
	model
		.strip_prefix("gpt-")
		.unwrap_or_default()
		.split('-')
		.next()
		.unwrap_or_default()
		.split('.')
		.map_while(|number| number.parse().ok())
		.collect()
}

fn model(client: Client) -> Option<ConversationModel> {
	client
		.composer
		.execution
		.get()
		.model
		.or_else(|| client.composer.options.catalog.get().settings.model.clone())
}

fn selected_model(client: Client) -> Option<AgentModelDto> {
	let id = model(client)?;

	client
		.composer
		.options
		.catalog
		.with(|catalog| catalog.models.iter().find(|model| model.model == id).cloned())
}

fn effort(client: Client) -> Option<ConversationReasoningEffort> {
	let requested = client.composer.execution.get().reasoning_effort;
	let model = selected_model(client);

	if let Some(level) = requested {
		return match model {
			Some(model) => crate::settings::reasoning::on_model_switch(Some(level), &model),
			None => Some(level),
		};
	}

	let selected = client.composer.options.catalog.get().settings.reasoning_effort.clone();
	let Some(model) = model else { return selected };

	selected.filter(|level| model.efforts.contains(level)).or(model.default_effort)
}

fn choose_model(client: Client, model: &AgentModelDto) {
	// Like speed, keep the requested stop while browsing. Only send a supported value.
	let level = effort(client).or_else(|| model.default_effort.clone());

	client.composer.execution.update(|choice| {
		choice.model = Some(model.model.clone());

		if choice.reasoning_effort.is_none() {
			choice.reasoning_effort = level;
		}
	});
}

fn speed_target(snapshot: &AgentSnapshotDto, id: &str) -> bool {
	!snapshot.archived_work_ids.contains(id)
		&& !snapshot.assistant.temporary_side_chat_ids.iter().any(|chat| chat == id)
		&& snapshot.agents.iter().any(|agent| agent.id == id)
}

fn manual_speed(client: Client) -> Option<View> {
	let snapshot = client.snapshot.get()?;
	let id = client.selected.get()?;

	if !speed_target(&snapshot, &id) {
		return None;
	}

	let owner = snapshot.assistant.agent_id.clone()?;
	let locked = snapshot.assistant.manual_speed_agents.contains(&id);

	if !locked && !speed_delegated(&snapshot, &id) {
		return None;
	}

	let preview = personal_speed(client, selected_model(client).as_ref());
	let ready = client.connected.get() && !client.busy.get() && (locked || preview.is_some());
	let label = "Choose speed myself";
	let control = settings::switch(label, locked, ready, move |enabled| {
		let Some(current) = client.snapshot.get() else { return };

		if current.assistant.agent_id.as_ref() != Some(&owner)
			|| client.selected.get().as_ref() != Some(&id)
			|| current.assistant.manual_speed_agents.contains(&id) != locked
			|| !speed_target(&current, &id)
			|| !client.connected.get()
			|| client.busy.get()
			|| (enabled && personal_speed(client, selected_model(client).as_ref()).is_none())
		{
			return;
		}

		if let Ok(agent_id) = EntityId::new(&owner) {
			client.action(AgentActionDto::ManageAssistant {
				agent_id,
				command: AssistantCommand::SetManualSpeed { agent_id: id.clone(), enabled },
			});
		}
	});

	Some(
		view()
			.px(prelude::px(8.))
			.child(
				view()
					.flex_row()
					.items_center()
					.justify_between()
					.h(prelude::px(28.))
					.gap(prelude::px(6.))
					.child(
						prelude::text(label)
							.text_size(prelude::px(12.))
							.text_color(|| prelude::rgb(settings::ink())),
					)
					.child(control),
			)
			.when(!locked, |row| {
				let message = preview.as_ref().map_or_else(
					|| "Checking this chat’s speed…".to_owned(),
					|tier| format!("If on, next message: {}", speed_label(tier.as_str())),
				);

				row.child(
					view()
						.role(AccessibilityRole::Status)
						.label(message.clone())
						.test_id("manual-speed-preview")
						.child(
							prelude::text(message)
								.text_size(prelude::px(12.))
								.line_height(prelude::px(17.))
								.text_color(|| prelude::rgb(settings::muted())),
						),
				)
			}),
	)
}

// The manual preview and the next conversation default both exclude delegated speed.
fn personal_speed(client: Client, model: Option<&AgentModelDto>) -> Option<ServiceTier> {
	let tier = client
		.composer
		.execution
		.get()
		.service_tier
		.or_else(|| client.composer.options.catalog.get().settings.service_tier.clone())?;

	Some(match model {
		Some(model) => model.effective_service_tier(&tier),
		None => tier,
	})
}

fn speed_delegated(snapshot: &AgentSnapshotDto, id: &str) -> bool {
	let Some(policy) = &snapshot.assistant.speed_policy else { return false };

	match &policy.grant.scope {
		AssistantSpeedScope::All => true,
		AssistantSpeedScope::Agent { agent_id } => agent_id == id,
		AssistantSpeedScope::Project { project_id } => snapshot.projects.iter().any(|project| {
			&project.id == project_id && project.agent_ids.iter().any(|agent| agent == id)
		}),
	}
}

fn assistant_speed(client: Client, model: &AgentModelDto) -> Option<ServiceTier> {
	let snapshot = client.snapshot.get()?;
	let id = client.selected.get()?;

	if !speed_target(&snapshot, &id)
		|| !speed_delegated(&snapshot, &id)
		|| snapshot.assistant.manual_speed_agents.contains(&id)
	{
		return None;
	}

	let speed =
		ServiceTier::new(snapshot.assistant.speed_policy.as_ref()?.tier?.service_tier()).ok()?;

	(speed == ServiceTier::standard()
		|| model.service_tiers.iter().any(|available| available.id == speed))
	.then_some(speed)
}

fn speed(client: Client) -> ServiceTier {
	client
		.composer
		.execution
		.get()
		.service_tier
		.or_else(|| selected_model(client).and_then(|model| assistant_speed(client, &model)))
		.or_else(|| client.composer.options.catalog.get().settings.service_tier.clone())
		.unwrap_or_else(ServiceTier::standard)
}

fn model_label(client: Client) -> String {
	if let Some(last) = &client.composer.options.catalog.get().handoff {
		return last.name.clone();
	}

	selected_model(client)
		.map(|model| model.name)
		.or_else(|| model(client).map(|model| model.as_str().into()))
		.unwrap_or_else(|| {
			let catalog = client.composer.options.catalog.get();

			if !catalog.observed {
				"Loading models…"
			} else if catalog.models.is_empty() {
				"Models unavailable"
			} else {
				"Choose model"
			}
			.into()
		})
}

fn displayed_effort(client: Client) -> Option<String> {
	if let Some(last) = &client.composer.options.catalog.get().handoff {
		return last.level.clone();
	}

	effort(client)
		.filter(|_| !client.composer.options.catalog.get().models.is_empty())
		.as_ref()
		.map(effort_label)
}

fn effective_speed(client: Client) -> Option<ServiceTier> {
	let model = selected_model(client)?;

	Some(model.effective_service_tier(&speed(client)))
}

fn model_button_label(client: Client) -> String {
	let mut label = format!("Model and reasoning: {}", model_label(client));

	if let Some(level) = displayed_effort(client) {
		label.push_str(&format!(", {level}"));
	}
	if let Some(tier) = effective_speed(client).filter(|_| speed_available(client)) {
		label.push_str(&format!(", {} speed", speed_label(tier.as_str())));
	}

	label
}

fn acceleration(client: Client) -> Option<&'static str> {
	if let Some(last) = &client.composer.options.catalog.get().handoff {
		return last.bolt;
	}

	match effective_speed(client)?.as_str() {
		"priority" => Some("fast"),
		"ultrafast" => Some("ultrafast"),
		_ => None,
	}
}

// Use the same order for keyboard cycling and the segmented control.
fn speed_choices(model: &AgentModelDto) -> Vec<ServiceTier> {
	let mut tiers = vec![ServiceTier::standard()];

	for tier in &model.service_tiers {
		if !tiers.contains(&tier.id) {
			tiers.push(tier.id.clone());
		}
	}

	if tiers.iter().all(|id| matches!(id.as_str(), "default" | "priority" | "ultrafast")) {
		tiers[1..].sort_by_key(|id| id.as_str() == "ultrafast");
	}

	tiers
}

fn visible_efforts(supported: &[ConversationReasoningEffort]) -> Vec<ConversationReasoningEffort> {
	let visible = crate::settings::reasoning::visible(supported.to_vec());

	// A disjoint preference must not hide every native choice or rewrite the saved list.
	if visible.is_empty() { supported.to_vec() } else { visible }
}

// A conversation can use a level hidden on this Mac. Keep its real position until
// the next selection, without adding it to preferences or the keyboard cycle.
fn slider_efforts(
	supported: &[ConversationReasoningEffort],
	preferred: &[ConversationReasoningEffort],
	current: Option<&ConversationReasoningEffort>,
) -> Vec<ConversationReasoningEffort> {
	supported
		.iter()
		.filter(|level| Some(*level) == current || preferred.contains(level))
		.cloned()
		.collect()
}

fn next_choice<T>(choices: &[T], current: Option<&T>) -> Option<T>
where
	T: PartialEq + Clone,
{
	let index = choices
		.iter()
		.position(|item| Some(item) == current)
		.map_or(0, |i| (i + 1) % choices.len());

	choices.get(index).filter(|item| Some(*item) != current).cloned()
}

fn next_speed(model: &AgentModelDto, current: &ServiceTier) -> Option<ServiceTier> {
	next_choice(&speed_choices(model), Some(&model.effective_service_tier(current)))
}

fn speed_available(client: Client) -> bool {
	selected_model(client).is_some_and(|model| {
		model.service_tiers.iter().any(|tier| tier.id != ServiceTier::standard())
	})
}

fn choose_effort(client: Client, level: ConversationReasoningEffort) {
	client.composer.execution.update(|draft| draft.reasoning_effort = Some(level));
}

fn cycle_reasoning(client: Client) {
	let Some(model) = selected_model(client) else { return };

	if model.efforts.len() > 1
		&& let Some(level) = next_choice(&visible_efforts(&model.efforts), effort(client).as_ref())
	{
		choose_effort(client, level);
	}
}

fn cycle_speed(client: Client) {
	if let Some(model) = selected_model(client)
		&& let Some(tier) = next_speed(&model, &speed(client))
	{
		client.composer.execution.update(|draft| draft.service_tier = Some(tier));
	}
}

fn model_shortcuts(client: Client, menu: Option<Menu>) {
	let state = client.composer;

	prelude::effect(move || {
		if client.section.get() != Section::Chat
			|| client.search.get()
			|| client.browser.is_browsing()
			|| client.browser.reading()
			|| state.composing.get()
			|| state.menu.get() != menu
		{
			return;
		}

		// Option also produces text on macOS. Only override text input in the composer.
		let when = if state.focused.get() { When::Always } else { When::NotEditing };
		let options = KeyOptions { when, ..Default::default() };

		prelude::on_key_with(&settings::shortcut(CYCLE_REASONING), options, move |_| {
			cycle_reasoning(client)
		});
		prelude::on_key_with(&settings::shortcut(CYCLE_SPEED), options, move |_| {
			cycle_speed(client)
		});
	});
}

fn model_choices(client: Client, initial: ElementRef) -> impl IntoElement {
	// NSH can host the menu in a separate key window.
	model_shortcuts(client, Some(Menu::Model));

	let levels = prelude::computed(move || {
		selected_model(client).map(|model| model.efforts).unwrap_or_default()
	});
	let models = prelude::computed(move || client.composer.options.catalog.get().models.clone());
	let selected = prelude::computed(move || {
		let current = model(client)?;

		models.with(|items| items.iter().position(|item| item.model == current))
	});
	let speed_model = prelude::computed(move || selected_model(client));
	let named = prelude::computed(move || {
		speed_model.with(|model| {
			model.as_ref().is_some_and(|model| {
				let other = |tier: &ServiceTier| {
					!matches!(tier.as_str(), "default" | "priority" | "ultrafast")
				};

				model.service_tiers.iter().any(|entry| other(&entry.id))
					|| other(&model.effective_service_tier(&speed(client)))
			})
		})
	});
	let model_list = model_rows(client, initial, models, selected);

	prelude::scroll()
		.max_h(move || prelude::px((prelude::window().height.0 - 128.).max(140.)))
		.child(
			view()
				.test_id("model-options")
				.gap(prelude::px(2.))
				// The picker grows up from the composer. Keep the rows under the pointer
				// when a model starts or stops advertising the requested effort or tier.
				.child(prelude::dynamic(move || fallback_notice(client)))
				.child(model_list)
				.child(prelude::dynamic(move || {
					let supported = levels.get();

					if supported.len() < 2 {
						return None;
					}

					let preferred = visible_efforts(&supported);

					Some(reasoning(client, supported, preferred))
				}))
				.child(prelude::dynamic(move || {
					if named.get() {
						return None;
					}

					speed::choices(client, &speed_model.get()?)
				}))
				.child(prelude::dynamic(move || {
					let model = speed_model.get()?;
					let manual = manual_speed(client);
					let named = named.get();

					if manual.is_none() && !named {
						return None;
					}

					Some(
						view()
							.child(composer::separator())
							.when(named, |group| {
								let effective = model.effective_service_tier(&speed(client));
								let option = |label: String, tier: ServiceTier| {
									composer::row(label, tier == effective, move || {
										client.composer.execution.update(|choice| {
											choice.service_tier = Some(tier.clone())
										})
									})
								};

								group
									.child(option("Standard".into(), ServiceTier::standard()))
									.children(
										model
											.service_tiers
											.into_iter()
											.filter(|entry| entry.id != ServiceTier::standard())
											.map(|entry| option(entry.name, entry.id)),
									)
							})
							.children(manual),
					)
				})),
		)
}

fn model_rows(
	client: Client,
	initial: ElementRef,
	models: Memo<Vec<AgentModelDto>>,
	selected: Memo<Option<usize>>,
) -> impl IntoElement {
	prelude::scroll()
		// Keep the reasoning control within reach on short windows.
		.max_h(move || {
			prelude::px(
				(prelude::window().height.0 - if speed_available(client) { 277. } else { 218. })
					.clamp(88., 296.),
			)
		})
		.child(prelude::dynamic(move || {
			let models = models.get();
			// Keep the focused row mounted when its checkmark moves.
			let keys = OptionKeys::new(initial);
			// One Tab stop for the model list. Arrow keys can still inspect a different row.
			let stop =
				prelude::computed(move || keys.focused().or_else(|| selected.get()).unwrap_or(0));
			let active = stop.get_untracked();

			view().gap(prelude::px(2.)).children(models.into_iter().enumerate().map(
				|(index, entry)| {
					let name = match entry.specialty.as_deref() {
						Some("cyber") => format!("{} (Cybersecurity)", entry.name),
						Some(specialty) => format!("{} ({specialty})", entry.name),
						None => entry.name.clone(),
					};
					let row = super::choice(name, move || selected.get() == Some(index))
						.focusable(move || stop.get() == index);

					keys.attach(row, index == active, move || {
						keys.focus_at(index);

						choose_model(client, &entry);
					})
				},
			))
		}))
}

fn fallback_notice(client: Client) -> Option<View> {
	let model = selected_model(client)?;
	let level = client
		.composer
		.execution
		.get()
		.reasoning_effort
		.filter(|requested| !model.efforts.contains(requested));
	let tier = speed(client);
	let effective = model.effective_service_tier(&tier);

	if level.is_none() && tier == effective {
		return None;
	}

	Some(
		view()
			.when_some(level, |menu, level| {
				let name = effort_label(&level);

				menu.child(note(match effort(client) {
					Some(fallback) =>
						format!("{name} unavailable. Using {}.", effort_label(&fallback)),
					None => format!("{name} unavailable for this model."),
				}))
			})
			.when(tier != effective, |menu| {
				menu.child(note(format!(
					"{} unavailable. Using {}.",
					speed_label(tier.as_str()),
					speed_label(effective.as_str())
				)))
			})
			.child(composer::separator()),
	)
}

fn option_group(title: &'static str, value: impl Fn() -> String + 'static) -> View {
	view().child(composer::separator()).child(
		view()
			.flex_row()
			.items_center()
			.justify_between()
			.px(prelude::px(8.))
			.h(prelude::px(22.))
			.child(
				prelude::text(title)
					.text_size(prelude::px(12.))
					.text_color(|| prelude::rgb(settings::muted()))
					.flex_none(),
			)
			.child(
				prelude::text(value)
					.text_size(prelude::px(12.))
					.text_color(|| prelude::rgb(settings::ink()))
					.truncate(),
			),
	)
}

fn stop_preview(hovered: Signal<Option<usize>>) -> Memo<Option<usize>> {
	// Wait once on entry. Keep the preview inside the heading so it cannot cover a model
	// or the composer. The slider's accessible value always describes the actual selection.
	let inside = prelude::computed(move || hovered.get().is_some());
	let ready = prelude::signal(false);

	prelude::effect(move || {
		if inside.get() {
			prelude::set_timeout(HOVER_DELAY, move || ready.set(true));
		} else {
			ready.set(false);
		}
	});

	prelude::computed(move || if ready.get() { hovered.get() } else { None })
}

fn reasoning_choices(client: Client, levels: &[ConversationReasoningEffort]) -> View {
	view().flex_row().flex_wrap().gap(prelude::px(4.)).px(prelude::px(4.)).children(
		levels.iter().cloned().map(|level| {
			let name = effort_label(&level);

			composer::button(format!("Use {name} reasoning"))
				.px(prelude::px(6.))
				.h(prelude::px(26.))
				.child(
					prelude::text(name)
						.text_size(prelude::px(12.))
						.text_color(|| prelude::rgb(settings::accent())),
				)
				.on_press(move || choose_effort(client, level.clone()))
		}),
	)
}

fn reasoning(
	client: Client,
	supported: Vec<ConversationReasoningEffort>,
	preferred: Vec<ConversationReasoningEffort>,
) -> View {
	let current = prelude::computed(move || effort(client));
	let choices =
		prelude::computed(move || slider_efforts(&supported, &preferred, current.get().as_ref()));
	let count = prelude::computed(move || choices.with(Vec::len));
	let index = prelude::computed(move || {
		let level = current.get()?;

		choices.with(|levels| levels.iter().position(|item| item == &level))
	});
	let adjustable = prelude::computed(move || index.get().is_some() && count.get() > 1);
	let label =
		move || current.get().as_ref().map(effort_label).unwrap_or_else(|| "Default".into());
	let hovered = prelude::signal(None::<usize>);
	let preview = stop_preview(hovered);
	let drag_stop = prelude::signal(None::<usize>);
	let caption = move || reasoning_caption(choices, drag_stop, preview, label);
	let group = option_group("Reasoning", caption);

	// Keep the native thumb mounted when the temporary stop disappears. Only offer
	// unselected choices when Codex provided no position for the thumb.
	group.child(prelude::dynamic(move || {
		if !adjustable.get() {
			return if index.get().is_some() { view() } else { reasoning_choices(client, &choices.get()) };
		}

		let position = prelude::computed(move || index.get().unwrap_or_default());
		let slider = prelude::component_ref::<Slider>();
		let track = prelude::element_ref();
		let phase = prelude::signal(TouchPhase::End);
		let glide = move |ms| {
			if !settings::reduced_motion() {
				track.animate_layout(LayoutTransition::new(LayoutCurve::EaseOut, ms));
			}
		};
		// A shortcut can move the controlled value without sending a slider event.
		let previous = prelude::stored((position.get_untracked(), count.get_untracked()));

		prelude::effect(move || {
			let state = (position.get(), count.get());

			if previous.replace(state) != state && drag_stop.get_untracked().is_none() {
				hovered.set(None);

				glide(160.);
			}
		});

		let select = move |index| select_reasoning_stop(client, choices, position, index);
let control = nsh_base::slider()
			.track_class(format!("h-[34px] px-[{SLIDER_INSET}px] pt-[10px] cursor-pointer"))
			.indicator_class("h-[6px] rounded-full")
			.indicator_style(|s| s.bg(|| prelude::rgb(settings::ink()).alpha(0.18)))
			.range_class("rounded-full")
			.range_style(|s| s.bg(|| prelude::rgb(settings::accent())))
			.thumb_class("size-[18px] rounded-full bg-white shadow-sm focus-visible:ring-2 hover:scale-105 data-dragging:scale-110")
			.thumb_style(|s| {
				s.transition_transform().duration(super::motion_ms).ease_out().ring_color(|| prelude::rgb(settings::accent()))
					.inset_ring(prelude::px(0.5))
					.inset_ring_color(prelude::rgba(0x00000022))
			})
			.component_ref(&slider)
			.accessibility_label(move || Some(format!("Reasoning: {}", label()).into()))
			.min(0.)
			.max(move || count.get().saturating_sub(1) as f64)
			// NSH moves the thumb and fill together at pointer resolution during a drag.
			// A track press, an arrow key and an accessibility step still move by whole levels.
			.step(move || if matches!(phase.get(), TouchPhase::Start | TouchPhase::Move) { 0. } else { 1. })
			.value(move || SliderValue::Single(position.get() as f64))
			.on_change(move |next: &SliderValue| {
				hovered.set(None);

				let stop = next.start().round() as usize;

				match phase.get_untracked() {
					TouchPhase::Start => {
						glide(160.);

						drag_stop.set(Some(stop));
					}

					TouchPhase::Move => drag_stop.set(Some(stop)),
					_ => select(stop),
				}
			})
			.on_change_end(move |next: &SliderValue| {
				if drag_stop.get_untracked().is_some() {
					// NSH releases its pending thumb after processing the controlled value.
					// Animate the same commit rather than an earlier, stationary frame.
					if next.start().fract() != 0. {
						element::after_answer(move || glide(120.));
					}

					let stop = next.start().round() as usize;

					previous.replace((stop, count.get_untracked()));

					select(stop);

					drag_stop.set(None);

					if let Some(api) = slider.api::<SliderApi>() {
						api.focus(None);
					}
				}
			});
		let marked = prelude::computed(move || drag_stop.get().or(preview.get()).unwrap_or_else(|| position.get()));

		view().px(prelude::px(5.)).pb(prelude::px(4.)).child(
			reasoning_track(control, track, count, marked, hovered)
				.on_touch(move |event: &TouchEvent| {
					phase.set(event.phase);
				})
		)
	}))
}

fn select_reasoning_stop(
	client: Client,
	choices: Memo<Vec<ConversationReasoningEffort>>,
	position: Memo<usize>,
	index: usize,
) {
	if index != position.get_untracked()
		&& let Some(level) = choices.with_untracked(|levels| levels.get(index).cloned())
	{
		choose_effort(client, level);
	}
}

fn reasoning_caption(
	choices: Memo<Vec<ConversationReasoningEffort>>,
	drag_stop: Signal<Option<usize>>,
	preview: Memo<Option<usize>>,
	label: impl Fn() -> String,
) -> String {
	let name = |i| choices.with(|levels| levels.get(i).map(effort_label));

	if let Some(name) = drag_stop.get().and_then(name) {
		return name;
	}

	let selected = label();

	match preview.get().and_then(name) {
		Some(next) if next != selected => format!("{selected} → {next}"),
		_ => selected,
	}
}

// Match the native slider's linear, unit-step track, including its padded ends.
fn reasoning_stop(x: f32, width: f32, count: usize, rtl: bool) -> Option<usize> {
	let span = width - 2. * SLIDER_INSET;

	if span <= 0. || count < 2 {
		return None;
	}

	let x = if rtl { width - x } else { x };
	let fraction = f64::from(x - SLIDER_INSET) / f64::from(span);

	Some((fraction.clamp(0., 1.) * (count - 1) as f64).round() as usize)
}

fn reasoning_track(
	control: SliderElement,
	track: ElementRef,
	count: Memo<usize>,
	marked: Memo<usize>,
	hovered: Signal<Option<usize>>,
) -> View {
	let rtl = track.layout_rtl();
	let width = prelude::stored(0.);
	let pointer = move |event: &MouseEvent| {
		let rtl = rtl.get_untracked().unwrap_or_else(nsh_core::element::layout_rtl);

		hovered.set(if event.pressed_button.is_some() {
			None
		} else {
			reasoning_stop(event.position.x.0, width.get(), count.get_untracked(), rtl)
		});
	};
	let marks = prelude::dynamic(move || {
		view()
			.absolute()
			.flex_row()
			.pointer_events(PointerEvents::None)
			.left(prelude::px(SLIDER_INSET - 1.))
			.right(prelude::px(SLIDER_INSET - 1.))
			.top(prelude::px(26.))
			.justify_between()
			.children((0..count.get()).map(|index| {
				let active = move || index == marked.get();

				view()
					.w(prelude::px(2.))
					.h(prelude::px(4.))
					.rounded(prelude::px(1.))
					.transition_all()
					.duration(super::motion_ms)
					.ease_out()
					.scale_y(move || if active() { 1.4_f32 } else { 1. })
					.bg(move || {
						if active() {
							prelude::rgb(settings::accent())
						} else {
							prelude::rgb(settings::ink()).alpha(0.32)
						}
					})
			}))
	});

	view()
		.element_ref(&track)
		.relative()
		.on_layout(move |frame: &Bounds<Points>| {
			width.replace(frame.size.width.0);
		})
		.on_mouse_enter(pointer)
		.on_mouse_move(pointer)
		.on_mouse_leave(move |_: &MouseEvent| hovered.set(None))
		.child(control)
		.child(marks)
}

fn note(message: impl Into<String>) -> impl IntoElement {
	prelude::text(message.into())
		.px(prelude::px(8.))
		.py(prelude::px(4.))
		.text_size(prelude::px(11.))
		.line_height(prelude::px(16.))
		.text_color(|| prelude::rgb(settings::muted()))
}

fn permission_matches(review: &AgentPermissionState, work: &EntityId, thread: &str) -> bool {
	!matches!(review, AgentPermissionState::Available { work_id, thread_id, .. } if work_id != work || thread_id.as_str() != thread)
}

// An idle personal Assistant already has a local identity before its first native
// conversation. Existing threads and delegated Agents own their own permission choices.
fn uses_creation_defaults(client: Client) -> bool {
	let Some(id) = client.selected.get() else { return true };

	client.snapshot.with(|snapshot| {
		snapshot.as_ref().is_some_and(|snapshot| {
			!snapshot.connection_initializing
				&& snapshot.assistant.is_conversation(&id)
				&& welcome::idle_unbound(snapshot, &id)
		})
	})
}

fn current_permission(client: Client) -> Option<PermissionMode> {
	client.composer.execution.get().permission_mode.or_else(|| {
		if uses_creation_defaults(client) {
			Some(creation_defaults::permissions())
		} else if let Some(AgentPermissionState::Available { mode, .. }) =
			client.composer.options.permissions.get().as_deref()
		{
			*mode
		} else {
			None
		}
	})
}

fn shield(mode: PermissionMode) -> &'static str {
	match mode {
		PermissionMode::AskForApproval => "shield",
		PermissionMode::ApproveForMe => "shield-check",
		PermissionMode::FullAccess => "shield-slash",
		PermissionMode::ReadOnly => "shield-lock",
	}
}

fn permission_label(client: Client) -> String {
	if let Some(mode) = client.composer.execution.get().permission_mode {
		return format!("Draft permissions: {}", mode.label());
	}

	current_permission(client).map_or_else(
		|| "Permissions for this Agent".into(),
		|mode| format!("Permissions: {}", mode.label()),
	)
}

fn allowed(review: Option<&AgentPermissionState>, profile: &str) -> bool {
	matches!(review,
		Some(AgentPermissionState::Available { profiles, can_update: true, .. })
		if profiles.iter().any(|entry| entry.id.as_str() == profile && entry.allowed && entry.can_select))
}

fn choose_permission(client: Client, profile: &str, mode: Option<PermissionMode>) {
	let state = client.composer;
	let review = state.options.permissions.get();

	if uses_creation_defaults(client)
		|| matches!(review.as_deref(), Some(AgentPermissionState::NotConnected))
	{
		state.execution.update(|choice| choice.permission_mode = mode);
	} else if let Some(AgentPermissionState::Available { work_id, thread_id, review_token, .. }) =
		review.as_deref()
		&& allowed(review.as_deref(), profile)
		&& client.selected.get().as_deref() == Some(work_id.as_str())
		&& source(client).and_then(|s| s.thread).as_deref() == Some(thread_id.as_str())
		&& let Ok(profile_id) = WireText::new(profile)
	{
		state.execution.update(|choice| choice.permission_mode = None);

		state.options.permissions.set(None);
		client.action(AgentActionDto::SelectPermissions {
			work_id: work_id.clone(),
			thread_id: thread_id.clone(),
			review_token: review_token.clone(),
			profile_id,
			mode,
		});
		// Acceptance of the queue request does not establish the new effective mode.
		state.options.review();
	}

	state.menu.set(None);
}

fn permission_focus(
	review: Option<&AgentPermissionState>,
	draft: bool,
	current: Option<PermissionMode>,
) -> (Option<PermissionMode>, Option<&WireText>) {
	if draft {
		return (current.or_else(|| PermissionMode::ALL.first().copied()), None);
	}

	let Some(AgentPermissionState::Available { profiles, profile_id, .. }) = review else {
		return (None, None);
	};
	let mut custom = profiles
		.iter()
		.filter(|p| !p.id.as_str().starts_with(':') && allowed(review, p.id.as_str()));

	if let Some(selected) = custom.clone().find(|p| Some(&p.id) == profile_id.as_ref()) {
		return (None, Some(&selected.id));
	}

	let builtin =
		current.into_iter().chain(PermissionMode::ALL).find(|mode| allowed(review, mode.profile()));

	match builtin {
		Some(mode) => (Some(mode), None),
		None => (None, custom.next().map(|p| &p.id)),
	}
}

fn subagent_instruction(tier: &ServiceTier, draft: &str) -> Option<String> {
	let id = tier.as_str();
	let label = speed_label(id);
	let separator = if draft.is_empty() { "" } else { "\n\n" };
	let result = format!(
		"{draft}{separator}For one new subagent on this task, use {label} speed (`service_tier` = `{id}`) if `spawn_agent` supports it. Otherwise omit `service_tier` to inherit the current speed."
	);

	(result.len() <= MAX_HISTORY_INLINE_BYTES).then_some(result)
}

async fn read_catalog(
	service: AgentClient,
	source: Source,
	remembered: InitialExecutionDefaults,
	refused: bool,
) -> Option<Catalog> {
	let mut catalog =
		Catalog { observed: true, initial: source.initial.is_some(), ..Default::default() };

	if let Some(request) = source.initial {
		let directory = request.working_directory.clone();
		let InitialModelCatalogResult::Available {
			account_id,
			defaults,
			models,
			account_revision,
			working_directory,
			..
		} = service.initial_model_catalog(request).await.ok()?
		else {
			return None;
		};

		if working_directory != directory || account_revision <= 0 {
			return None;
		}

		catalog.account = Some(account_id);
		catalog.settings = defaults.map_or_else(InitialExecutionDefaults::default, |defaults| {
			creation_defaults::resolve(
				&defaults,
				&Default::default(),
				InitialExecutionDefaults::default(),
				&models,
				&remembered,
			)
		});
		catalog.models = models;
	} else {
		let id = EntityId::new(source.work.as_deref()?).ok()?;
		let observation =
			service.model_settings(id).await.unwrap_or(AgentModelSettingsResult::Unavailable);

		if !catalog.apply_settings(&source, observation) && refused {
			return None;
		}

		if let Ok(AgentCapabilitiesResult::Available { models, memory_enabled }) =
			service.capabilities().await
		{
			catalog.models = models;
			catalog.memory_enabled = memory_enabled;
		}
	}

	catalog.models.sort_by_key(|entry| Reverse(version(entry.model.as_str())));

	Some(catalog)
}

#[cfg(test)]
mod tests {
	use std::num::NonZeroU32;

	use nsh_core::{
		ApproxTextEngine, Core, MountItem, PayloadValue, PointerType, ROOT_ID, TouchEvent,
		TouchPhase, TouchPoint,
		element::Root,
		prelude::{
			self, AccessibilityRole, Accessible as _, Component, EventKind, EventPayload,
			Interactive as _, IntoElement, MouseEvent, NoEvent, ParentElement as _, Scope,
			Styled as _, view,
		},
		time::Clock,
	};
	use objc2_app_kit::NSBitmapImageRep;
	use objc2_foundation::NSData;

	use crate::{
		client::{self, tests},
		composer::options::{self, creation_defaults},
		settings,
	};
	use decodex_protocol::{
		AgentDispatchStateDto, AgentModelSettingsResult, AgentPermissionProfile,
		AgentPermissionState, AssistantSpeedGrant, AssistantSpeedPolicy, AssistantSpeedScope,
		AssistantSpeedTier, ConversationReasoningEffort, EntityId, MAX_HISTORY_INLINE_BYTES,
		PermissionMode, ServiceTier, WireText, work::Agent,
	};

	struct PickerFixture;
	impl Component for PickerFixture {
		type Event = NoEvent;
		type Props = ();

		fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
			let client = crate::Client::new();
			let mut models = vec![
				crate::composer::creation_defaults::tests::catalog_model("first"),
				crate::composer::creation_defaults::tests::catalog_model("second"),
			];

			models[0].efforts = vec![
				ConversationReasoningEffort::Medium,
				ConversationReasoningEffort::XHigh,
				ConversationReasoningEffort::Persistent,
			];

			let mut catalog = super::Catalog { models, ..Default::default() };

			catalog.settings.model = Some(catalog.models[0].model.clone());

			client.composer.options.catalog.set(catalog.into());

			super::model_choices(client, prelude::element_ref())
		}
	}

	struct FilteredFixture;
	impl Component for FilteredFixture {
		type Event = NoEvent;
		type Props = ();

		fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
			let client = crate::Client::new();
			let mut model = crate::composer::creation_defaults::tests::catalog_model("astra");

			model.efforts = vec![
				ConversationReasoningEffort::Low,
				ConversationReasoningEffort::Medium,
				ConversationReasoningEffort::High,
				ConversationReasoningEffort::XHigh,
				ConversationReasoningEffort::Max,
				ConversationReasoningEffort::Ultra,
			];

			let supported = model.efforts.clone();
			let mut catalog = super::Catalog::default();

			catalog.settings.model = Some(model.model.clone());
			catalog.settings.reasoning_effort = Some(ConversationReasoningEffort::Max);

			catalog.models.push(model);
			client.composer.options.catalog.set(catalog.into());

			let preferred = vec![
				ConversationReasoningEffort::Low,
				ConversationReasoningEffort::Medium,
				ConversationReasoningEffort::XHigh,
			];
			let control = super::reasoning(client, supported, preferred);

			control.child(prelude::text(move || {
				client
					.composer
					.execution
					.get()
					.reasoning_effort
					.as_ref()
					.map(super::effort_label)
					.unwrap_or_else(|| "No override".into())
			}))
		}
	}

	struct UnsetFixture;
	impl Component for UnsetFixture {
		type Event = NoEvent;
		type Props = ();

		fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
			let client = crate::Client::new();
			let mut model = crate::composer::creation_defaults::tests::catalog_model("astra");

			model.default_effort = None;

			let supported = model.efforts.clone();
			let mut catalog = super::Catalog::default();

			catalog.settings.model = Some(model.model.clone());

			catalog.models.push(model);
			client.composer.options.catalog.set(catalog.into());

			super::reasoning(client, supported, vec![ConversationReasoningEffort::Medium])
		}
	}

	struct ComposerFixture;
	impl Component for ComposerFixture {
		type Event = NoEvent;
		type Props = ();

		fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
			let client = crate::Client::new();
			let mut model = crate::composer::creation_defaults::tests::catalog_model("Astra");

			model.efforts = vec![
				ConversationReasoningEffort::Low,
				ConversationReasoningEffort::Medium,
				ConversationReasoningEffort::XHigh,
				ConversationReasoningEffort::Persistent,
			];

			let mut catalog =
				super::Catalog { models: vec![model], observed: true, ..Default::default() };

			catalog.settings.model = Some(catalog.models[0].model.clone());

			client.composer.options.catalog.set(catalog.into());

			let width = prelude::computed(move || super::model_width(client));

			view()
				.flex_row()
				.child(super::model_button(
					client,
					prelude::computed(|| false),
					width,
					prelude::signal(28.),
				))
				.child(view().size(prelude::px(24.)).label("Next").on_press(move || {
					super::cycle_reasoning(client);

					let before = super::model_width(client);

					super::cycle_speed(client);

					assert_eq!((super::model_width(client) - before).abs(), 19.);
				}))
				.child(prelude::text(move || format!("width {}", width.get())))
		}
	}

	#[test]
	fn the_temporary_stop_follows_native_order_without_entering_the_keyboard_cycle() {
		let supported = [
			ConversationReasoningEffort::Low,
			ConversationReasoningEffort::Medium,
			ConversationReasoningEffort::High,
			ConversationReasoningEffort::XHigh,
			ConversationReasoningEffort::Max,
			ConversationReasoningEffort::Ultra,
		];
		let preferred = [
			ConversationReasoningEffort::Low,
			ConversationReasoningEffort::Medium,
			ConversationReasoningEffort::XHigh,
		];
		let stops = |current| super::slider_efforts(&supported, &preferred, current);

		assert_eq!(
			stops(Some(&ConversationReasoningEffort::High)),
			[
				ConversationReasoningEffort::Low,
				ConversationReasoningEffort::Medium,
				ConversationReasoningEffort::High,
				ConversationReasoningEffort::XHigh
			]
		);
		assert_eq!(stops(Some(&ConversationReasoningEffort::Persistent)), preferred);
		assert_eq!(stops(Some(&ConversationReasoningEffort::Medium)), preferred);
		assert_eq!(stops(None), preferred);
		assert_eq!(
			super::next_choice(&preferred, Some(&ConversationReasoningEffort::Max)),
			Some(ConversationReasoningEffort::Low)
		);
		assert_eq!(
			super::next_choice(&preferred, Some(&ConversationReasoningEffort::XHigh)),
			Some(ConversationReasoningEffort::Low)
		);
	}

	#[test]
	fn reasoning_previews_match_slider_stops_and_snap_midpoints_toward_the_higher_value() {
		// 240 points between the end stops, plus the native track padding.
		let width = 240. + 2. * super::SLIDER_INSET;

		for count in [2, 3, 6, 7] {
			let step = 240. / (count - 1) as f32;

			for index in 0..count {
				let x = super::SLIDER_INSET + step * index as f32;

				assert_eq!(options::reasoning_stop(x, width, count, false), Some(index));
				assert_eq!(options::reasoning_stop(width - x, width, count, true), Some(index));

				if index > 0 {
					let midpoint = x - step / 2.;

					assert_eq!(options::reasoning_stop(midpoint, width, count, false), Some(index));
					assert_eq!(
						options::reasoning_stop(midpoint - 0.1, width, count, false),
						Some(index - 1)
					);
				}
			}

			assert_eq!(options::reasoning_stop(0., width, count, false), Some(0));
			assert_eq!(options::reasoning_stop(width, width, count, false), Some(count - 1));
		}

		assert_eq!(options::reasoning_stop(0., 0., 3, false), None);
		assert_eq!(options::reasoning_stop(0., width, 1, false), None);
	}

	fn picker() -> nsh_core::Core<nsh_core::ApproxTextEngine> {
		let mut core =
			Core::new(ApproxTextEngine, prelude::size(prelude::px(280.), prelude::px(400.)));

		core.mount_root(&Root::new::<PickerFixture>(|| ()));

		core
	}

	#[test]
	fn the_slider_catalog_keeps_native_model_order_and_merges_shared_levels_once() {
		tests::run(|client| {
			let mut first = crate::composer::creation_defaults::tests::catalog_model("first");
			let mut second = crate::composer::creation_defaults::tests::catalog_model("second");
			let custom = ConversationReasoningEffort::new("focused").unwrap();

			first.efforts = vec![
				ConversationReasoningEffort::Medium,
				ConversationReasoningEffort::XHigh,
				ConversationReasoningEffort::Persistent,
			];
			second.efforts = vec![
				ConversationReasoningEffort::Low,
				ConversationReasoningEffort::Medium,
				custom.clone(),
			];

			let catalog = super::Catalog { models: vec![first, second], ..Default::default() };

			client.composer.options.catalog.set(catalog.into());

			assert_eq!(
				super::available_efforts(client),
				vec![
					ConversationReasoningEffort::Medium,
					ConversationReasoningEffort::XHigh,
					ConversationReasoningEffort::Persistent,
					ConversationReasoningEffort::Low,
					custom
				]
			);
		});
	}

	#[test]
	fn the_second_bolt_preserves_the_gap_after_the_reasoning_label() {
		let bounds = |name| {
			let data = NSData::with_bytes(crate::symbol(name).unwrap());
			let mask = NSBitmapImageRep::imageRepWithData(&data).unwrap();
			let (width, height) = (mask.pixelsWide(), mask.pixelsHigh());
			let mut ink = (0..width).filter(|&x| {
				(0..height).any(|y| mask.colorAtX_y(x, y).unwrap().alphaComponent() > 0.5)
			});

			(width, ink.next().unwrap(), ink.next_back().unwrap())
		};
		let (width, start, end) = bounds("fast");
		let (stack_width, stack_start, stack_end) = bounds("ultrafast");

		assert_eq!((stack_width, stack_start), (width, start));
		assert!(stack_end > end && stack_end < width - 1);
	}

	#[test]
	fn speed_steps_follow_capabilities_even_when_the_catalog_is_reversed() {
		let mut model = crate::composer::creation_defaults::tests::catalog_model("example");
		let standard = ServiceTier::standard();
		let fast = ServiceTier::priority();
		let ultra = ServiceTier::new("ultrafast").unwrap();

		assert_eq!(options::next_speed(&model, &standard), Some(fast.clone()));
		assert_eq!(options::next_speed(&model, &fast), Some(standard.clone()));

		model.service_tiers.insert(
			0,
			decodex_protocol::AgentServiceTierDto {
				published: None,
				id: ultra.clone(),
				name: "Ultrafast".into(),
				description: String::new(),
			},
		);

		assert_eq!(options::next_speed(&model, &standard), Some(fast.clone()));
		assert_eq!(options::next_speed(&model, &fast), Some(ultra.clone()));
		assert_eq!(options::next_speed(&model, &ultra), Some(standard.clone()));

		model.service_tiers.pop();

		assert_eq!(options::next_speed(&model, &standard), Some(ultra));

		model.service_tiers.clear();

		assert_eq!(options::next_speed(&model, &standard), None);
	}

	#[test]
	fn cycling_updates_only_the_draft_and_wraps_within_the_selected_model() {
		tests::run(|client| {
			let mut model =
				crate::composer::creation_defaults::tests::catalog_model("gpt-6.3-astra");

			model.efforts = vec![
				ConversationReasoningEffort::Medium,
				ConversationReasoningEffort::XHigh,
				ConversationReasoningEffort::Persistent,
			];

			let mut catalog = super::Catalog { initial: true, ..Default::default() };

			catalog.settings.model = Some(model.model.clone());
			catalog.models = vec![model.clone()];

			client.composer.options.catalog.set(catalog.into());

			assert_eq!(super::acceleration(client), None);

			super::cycle_speed(client);

			assert_eq!(super::speed(client), ServiceTier::priority());
			assert_eq!(super::acceleration(client), Some("fast"));

			for expected in [
				ConversationReasoningEffort::XHigh,
				ConversationReasoningEffort::Persistent,
				ConversationReasoningEffort::Medium,
			] {
				super::cycle_reasoning(client);

				assert_eq!(super::effort(client), Some(expected));
				assert_eq!(super::speed(client), ServiceTier::priority());
			}

			super::cycle_speed(client);

			assert_eq!(super::speed(client), ServiceTier::standard());
			assert_eq!(super::acceleration(client), None);

			let catalog = client.composer.options.catalog.get();

			assert_eq!(catalog.settings.reasoning_effort, None);
			assert_eq!(catalog.settings.service_tier, None);
			assert_eq!(
				super::next_choice(&model.efforts, Some(&ConversationReasoningEffort::High)),
				Some(ConversationReasoningEffort::Medium)
			);
			assert_eq!(
				super::next_choice(
					&[ConversationReasoningEffort::Medium],
					Some(&ConversationReasoningEffort::Medium)
				),
				None
			);
			assert_eq!(super::next_choice(&[], Some(&ConversationReasoningEffort::Medium)), None);
		});
	}

	#[test]
	fn persistent_is_a_catalog_choice_and_cannot_carry_to_an_unsupported_model() {
		tests::run(|client| {
			let mut supported =
				crate::composer::creation_defaults::tests::catalog_model("supports-persistent");

			supported.efforts.push(ConversationReasoningEffort::Persistent);

			let ordinary = crate::composer::creation_defaults::tests::catalog_model("ordinary");
			let mut catalog = super::Catalog { initial: true, ..Default::default() };

			catalog.settings.model = Some(supported.model.clone());
			catalog.models = vec![supported.clone(), ordinary.clone()];

			client.composer.options.catalog.set(catalog.into());

			client.composer.execution.update(|draft| {
				draft.reasoning_effort = Some(ConversationReasoningEffort::Persistent)
			});

			assert_eq!(super::effort(client), Some(ConversationReasoningEffort::Persistent));
			assert_eq!(
				super::model_button_label(client),
				"Model and reasoning: supports-persistent, Persistent, Standard speed"
			);
			assert_eq!(super::execution(client).reasoning_effort.unwrap().as_str(), "persistent");

			super::choose_model(client, &ordinary);

			assert_eq!(
				super::model_button_label(client),
				"Model and reasoning: ordinary, Medium, Standard speed"
			);
			assert_eq!(super::execution(client).reasoning_effort, ordinary.default_effort);
			assert_eq!(super::effort(client), ordinary.default_effort);

			super::choose_model(client, &supported);

			assert_eq!(
				super::execution(client).reasoning_effort,
				Some(ConversationReasoningEffort::Persistent)
			);

			super::choose_model(client, &ordinary);

			client.composer.execution.update(|draft| {
				draft.reasoning_effort.clone_from(&ordinary.default_effort);
			});

			super::choose_model(client, &supported);

			assert_eq!(super::execution(client).reasoning_effort, ordinary.default_effort);
		});
	}

	#[test]
	fn inspecting_the_picker_does_not_override_native_speed_or_reasoning() {
		tests::run(|client| {
			let mut catalog = super::Catalog::default();
			let first = crate::composer::creation_defaults::tests::catalog_model("first");
			let mut second = crate::composer::creation_defaults::tests::catalog_model("second");

			second.service_tiers.clear();

			second.supports_fast = false;
			second.efforts = vec![ConversationReasoningEffort::Low];
			second.default_effort = Some(ConversationReasoningEffort::Low);
			catalog.settings.model = Some(first.model.clone());
			catalog.settings.service_tier = Some(ServiceTier::priority());
			catalog.settings.reasoning_effort = Some(ConversationReasoningEffort::High);
			catalog.models = vec![first, second.clone()];

			client.composer.options.catalog.set(catalog.into());

			assert!(super::speed_available(client));
			assert_eq!(super::effort(client), Some(ConversationReasoningEffort::High));
			assert_eq!(super::speed(client), ServiceTier::priority());
			assert!(super::execution(client).service_tier.is_none());
			assert!(super::execution(client).reasoning_effort.is_none());

			super::choose_model(client, &second);

			assert!(!super::speed_available(client));
			assert_eq!(
				super::execution(client).reasoning_effort,
				Some(ConversationReasoningEffort::Low)
			);
			assert_eq!(super::execution(client).service_tier, Some(ServiceTier::standard()));
		});
	}

	#[test]
	fn configured_turns_refresh_native_settings_without_reloading_choices_or_changing_a_draft() {
		client::tests::run(|client| {
			let mut snapshot = client::tests::snapshot(&["forecast", "other"]);

			client.selected.set(Some("forecast".into()));
			client.composer.select(client.selected.get(), None);
			client.snapshot.set(Some(snapshot.clone().into()));

			let state = client.composer.options;

			install_turn_catalog(client);

			let selected = super::source(client).unwrap();
			let reads = client.composer.owner.run(|| {
				let reads = prelude::stored(Vec::new());

				super::on_turn_change(client, move |current| {
					reads.with(|reads| reads.push((current, state.begin_settings_read())));
				});

				reads
			});

			client.composer.execution.update(|draft| {
				draft.reasoning_effort = Some(ConversationReasoningEffort::Persistent)
			});

			client.composer.consume(client.selected.get(), None, &client.composer.current());

			assert_eq!(state.refresh.get(), 0);

			snapshot.work_items[1].updated_at_micros += 1;

			client.snapshot.set(Some(snapshot.clone().into()));

			snapshot.work_items[0].dispatch_state = AgentDispatchStateDto::Dispatching;

			client.snapshot.set(Some(snapshot.clone().into()));

			assert!(reads.get().is_empty());

			snapshot.work_items[0].dispatch_state = AgentDispatchStateDto::Running;
			snapshot.work_items[0].active_turn_id = Some("report".into());

			client.snapshot.set(Some(snapshot.clone().into()));

			snapshot.work_items[0].updated_at_micros += 1;

			client.snapshot.set(Some(snapshot.clone().into()));

			assert_eq!(reads.get().len(), 1);

			let apply = |index: usize, level: &str| {
				let (turn, read) = reads.get()[index].clone();

				super::apply_turn_settings(
					client,
					&selected,
					turn,
					read,
					AgentModelSettingsResult::Available {
						work_id: EntityId::new("forecast").unwrap(),
						thread_id: EntityId::new("thread-forecast").unwrap(),
						account_id: EntityId::new("account").unwrap(),
						model_provider: None,
						model: WireText::new("astra").ok(),
						reasoning_effort: WireText::new(level).ok(),
						service_tier: WireText::new("priority").ok(),
					},
				);
			};

			apply(0, "persistent");

			assert_eq!(super::effort(client), Some(ConversationReasoningEffort::Persistent));
			assert_eq!(super::speed(client), ServiceTier::priority());
			assert_eq!(super::memory_enabled(client), Some(true));
			assert!(super::execution(client).is_empty());

			client
				.composer
				.execution
				.update(|draft| draft.reasoning_effort = Some(ConversationReasoningEffort::High));
			snapshot.work_items[0].dispatch_state = AgentDispatchStateDto::Idle;
			snapshot.work_items[0].active_turn_id = None;

			client.snapshot.set(Some(snapshot.clone().into()));

			apply(1, "medium");
			apply(0, "low");

			assert_eq!(super::effort(client), Some(ConversationReasoningEffort::High));
			assert_eq!(
				state.catalog.get().settings.reasoning_effort,
				Some(ConversationReasoningEffort::Medium)
			);

			// The entire next turn fits between two idle snapshots.
			snapshot.work_items[0].updated_at_micros += 1;

			client.snapshot.set(Some(snapshot.clone().into()));

			assert_eq!(reads.get().len(), 3);

			snapshot.work_items[0].codex_thread_id = Some("replacement".into());

			client.snapshot.set(Some(snapshot.into()));

			apply(2, "low");

			assert_eq!(
				state.catalog.get().settings.reasoning_effort,
				Some(ConversationReasoningEffort::Medium)
			);
			assert_eq!(state.refresh.get(), 0);
		});
	}

	fn install_turn_catalog(client: crate::Client) {
		let state = client.composer.options;
		let mut model = crate::composer::creation_defaults::tests::catalog_model("astra");

		model
			.efforts
			.extend([ConversationReasoningEffort::Low, ConversationReasoningEffort::Persistent]);

		let mut catalog =
			super::Catalog { observed: true, memory_enabled: Some(true), ..Default::default() };

		catalog.settings.model = Some(model.model.clone());
		catalog.settings.reasoning_effort = Some(ConversationReasoningEffort::Low);

		catalog.models.push(model);
		state.catalog.set(catalog.into());
	}

	#[test]
	fn the_model_list_can_arrive_before_native_thread_settings() {
		let model = crate::composer::creation_defaults::tests::catalog_model("example");
		let mut catalog = super::Catalog { initial: true, ..Default::default() };

		assert!(catalog.needs_initial_retry());

		catalog.models.push(model.clone());

		assert!(!catalog.needs_initial_retry());

		catalog.initial = false;

		assert!(catalog.needs_initial_retry());

		catalog.settings.model = Some(model.model);

		assert!(!catalog.needs_initial_retry());
	}

	#[test]
	fn draft_handoff_keeps_only_the_caption_until_the_new_catalog_arrives() {
		tests::run(|client| {
			client.snapshot.set(Some(client::tests::snapshot(&[]).into()));

			let mut source = super::source(client).unwrap();

			assert!(source.initial.is_some());

			let model = crate::composer::creation_defaults::tests::catalog_model("Astra");
			let mut catalog =
				super::Catalog { observed: true, initial: true, ..Default::default() };

			catalog.settings.model = Some(model.model.clone());
			catalog.settings.reasoning_effort = model.default_effort.clone();
			catalog.settings.service_tier = Some(ServiceTier::priority());

			catalog.models.push(model);

			let state = client.composer.options;

			state.catalog.set(catalog.into());

			let old = source.clone();

			source.runtime = EntityId::new("replacement").ok();

			let pending = super::pending_catalog(client, Some(&old), Some(&source));

			assert!(!pending.observed && pending.models.is_empty() && pending.account.is_none());

			state.catalog.set(pending.into());

			assert_eq!(super::model_label(client), "Astra");
			assert_eq!(super::displayed_effort(client).as_deref(), Some("Medium"));
			assert_eq!(super::acceleration(client), Some("fast"));
			assert!(super::selected_model(client).is_none());
			assert!(super::effective_speed(client).is_none());

			source.work = Some("another".into());

			assert!(super::pending_catalog(client, Some(&old), Some(&source)).handoff.is_none());
		});
	}

	#[test]
	fn model_label_distinguishes_loading_failure_and_a_choice() {
		tests::run(|client| {
			let state = client.composer.options;

			assert_eq!(super::model_label(client), "Loading models…");

			let mut catalog = super::Catalog { observed: true, ..Default::default() };

			state.catalog.set(catalog.clone().into());

			assert_eq!(super::model_label(client), "Models unavailable");
			assert_eq!(
				super::model_button_label(client),
				"Model and reasoning: Models unavailable"
			);

			catalog
				.models
				.push(crate::composer::creation_defaults::tests::catalog_model("example"));
			state.catalog.set(catalog.into());

			assert_eq!(super::model_label(client), "Choose model");
		});
	}

	#[test]
	fn manual_speed_previews_the_users_supported_choice_without_the_delegated_tier() {
		tests::run(|client| {
			let mut state = tests::snapshot(&["personal"]);

			state.assistant.agent_id = Some("personal".into());

			state.agents.push(Agent {
				id: "personal".into(),
				name: "Assistant".into(),
				assistant: true,
				native_thread_id: Some("thread-personal".into()),
				managed_conversation_ids: vec![],
				scheduled_wakes: vec![],
			});

			state.assistant.speed_policy = Some(AssistantSpeedPolicy {
				grant: AssistantSpeedGrant {
					scope: AssistantSpeedScope::All,
					maximum: AssistantSpeedTier::Fast,
				},
				grant_revision: "confirmed".into(),
				tier: Some(AssistantSpeedTier::Fast),
				previous_tier: None,
			});

			client.snapshot.set(Some(state.into()));
			client.selected.set(Some("personal".into()));

			let model = crate::composer::creation_defaults::tests::catalog_model("example");
			let preview = || super::personal_speed(client, Some(&model));

			assert!(preview().is_none());

			let mut catalog = super::Catalog::default();

			catalog.models.push(model.clone());

			catalog.settings.model = Some(model.model.clone());
			catalog.settings.service_tier = Some(ServiceTier::standard());

			client.composer.options.catalog.set(catalog.into());

			assert_eq!(super::speed(client), ServiceTier::priority());
			assert_eq!(preview(), Some(ServiceTier::standard()));

			client
				.composer
				.execution
				.update(|option| option.service_tier = Some(ServiceTier::standard()));

			assert_eq!(preview(), Some(ServiceTier::standard()));
			assert_eq!(super::speed(client), ServiceTier::standard());

			client.composer.execution.update(|option| {
				option.service_tier = Some(ServiceTier::new("ultrafast").unwrap())
			});

			assert_eq!(preview(), Some(ServiceTier::standard()));
		});
	}

	#[test]
	fn creation_permissions_follow_the_new_chat_or_unbound_assistant_only() {
		tests::run(|client| {
			let key = "DecodexSessionDefaults";
			let previous = settings::preference(key, None).unwrap_or_else(|| "{}".into());

			settings::preference(key, Some(r#"{"permissions":"read_only"}"#));

			let check = |mode| {
				assert_eq!(super::current_permission(client), mode);
				assert_eq!(super::execution(client).permission_mode, mode);
			};
			let mut state = tests::snapshot(&["personal", "assigned"]);

			state.assistant.agent_id = Some("personal".into());
			state.work_items[0].codex_thread_id = None;
			state.work_items[1].codex_thread_id = None;

			client.snapshot.set(Some(state.clone().into()));

			check(Some(PermissionMode::ReadOnly));

			client.selected.set(Some("personal".into()));

			check(Some(PermissionMode::ReadOnly));

			let custom = PermissionMode::AskForApproval;

			super::choose_permission(client, custom.profile(), Some(custom));

			check(Some(custom));

			creation_defaults::save_permission(PermissionMode::ApproveForMe);

			check(Some(custom));

			assert_eq!(super::permission_label(client), "Draft permissions: Ask for approval");

			client.composer.execution.set(Default::default());

			check(Some(PermissionMode::ApproveForMe));

			assert_eq!(super::permission_label(client), "Permissions: Approve for me");

			client.selected.set(Some("assigned".into()));

			check(None);

			client.selected.set(Some("personal".into()));

			state.connection_initializing = true;

			client.snapshot.set(Some(state.clone().into()));

			check(None);

			state.connection_initializing = false;
			state.work_items[0].dispatch_state = AgentDispatchStateDto::Dispatching;

			client.snapshot.set(Some(state.clone().into()));

			check(None);

			state.work_items[0].dispatch_state = AgentDispatchStateDto::Idle;
			state.work_items[0].codex_thread_id = Some("current".into());

			client.snapshot.set(Some(state.into()));

			check(None);

			settings::preference(key, Some(&previous));
		});
	}

	#[test]
	fn permission_choices_require_fresh_identity_and_native_policy() {
		let id = EntityId::new("forecast").expect("work");
		let wire = |value: &str| WireText::new(value).expect("fixture");
		let review = AgentPermissionState::Available {
			work_id: id.clone(),
			thread_id: EntityId::new("original").expect("thread"),
			review_token: wire("source"),
			cwd: wire("/reports"),
			profile_id: None,
			approvals_reviewer: wire("user"),
			mode: None,
			profiles: [("ok", true, true), ("prohibited", false, true), ("busy", true, false)]
				.into_iter()
				.map(|(id, allowed, can_select)| AgentPermissionProfile {
					id: wire(id),
					allowed,
					can_select,
					description: None,
				})
				.collect(),
			can_update: true,
			last_outcome: None,
		};

		assert!(options::permission_matches(&review, &id, "original"));
		assert!(!options::permission_matches(&review, &id, "replaced"));
		assert!(options::allowed(Some(&review), "ok"));
		assert!(!options::allowed(Some(&review), "prohibited"));
		assert!(!options::allowed(Some(&review), "busy"));
		assert!(!options::allowed(None, "ok"));
		assert_eq!(super::permission_focus(Some(&review), false, None), (None, Some(&wire("ok"))));

		let mut choices = review;

		if let AgentPermissionState::Available { profiles, profile_id, .. } = &mut choices {
			*profile_id = Some(wire("custom"));

			let mut profile = profiles[0].clone();

			profile.id = wire(":workspace");

			profiles.push(profile.clone());

			profile.id = wire("custom");

			profiles.push(profile);
		}

		assert_eq!(
			super::permission_focus(
				Some(&choices),
				false,
				Some(super::PermissionMode::AskForApproval)
			),
			(None, Some(&wire("custom")))
		);
	}

	#[test]
	fn subagent_speed_appends_a_reviewable_instruction_within_the_wire_limit() {
		let tier = ServiceTier::priority();
		let text = options::subagent_instruction(&tier, "Review sources").expect("fits");

		assert_eq!(
			text,
			"Review sources\n\nFor one new subagent on this task, use Fast speed (`service_tier` = `priority`) if `spawn_agent` supports it. Otherwise omit `service_tier` to inherit the current speed."
		);
		assert!(
			options::subagent_instruction(&tier, &"x".repeat(MAX_HISTORY_INLINE_BYTES)).is_none()
		);
	}

	#[test]
	fn catalog_waits_for_expiry_and_coalesces_focus_with_the_timer() {
		let now = super::Instant::now();
		let mut refresh = super::CatalogRefresh::default();
		let secs = super::Duration::from_secs;

		assert!(!refresh.take_due(now));

		for delay in [5, 15, 30, 60, 300, 300] {
			assert_eq!(refresh.schedule(false, now), secs(delay));
		}

		assert_eq!(refresh.schedule(true, now), secs(300));
		assert!(!refresh.take_due(now + secs(299)));
		assert!(refresh.take_due(now + secs(300)));
		assert!(!refresh.take_due(now + secs(301)));
		assert_eq!(refresh.schedule(false, now), secs(5));
	}

	#[test]
	fn model_change_refreshes_only_the_catalog_and_reconnect_replaces_its_source() {
		client::tests::run(|client| {
			client.selected.set(Some("work".into()));

			let mut data = client::tests::snapshot(&["work"]);

			client.snapshot.set(Some(data.clone().into()));

			let original = super::source(client).unwrap();

			assert_eq!(super::catalog_revision(client), None);

			data.model_catalog_revision = NonZeroU32::new(2);

			client.snapshot.set(Some(data.clone().into()));

			assert_eq!(super::catalog_revision(client), Some(2));
			assert!(super::source(client) == Some(original.clone()));

			data.runtime_source = None;

			client.snapshot.set(Some(data.clone().into()));

			assert_eq!(super::catalog_revision(client), None);

			data.runtime_source = EntityId::new("another-account").ok();
			data.model_catalog_revision = None;

			client.snapshot.set(Some(data.into()));

			assert!(super::source(client) != Some(original));
			assert_eq!(super::catalog_revision(client), None);
		})
	}

	#[test]
	fn catalog_uses_numeric_model_versions() {
		assert!(options::version("gpt-5.10") > options::version("gpt-5.9"));
		assert_eq!(options::version("gpt-5.9-codex"), options::version("gpt-5.9"));
	}

	#[tokio::test]
	async fn a_hidden_current_level_uses_the_same_native_thumb_after_the_first_selection() {
		let mut core =
			Core::new(ApproxTextEngine, prelude::size(prelude::px(260.), prelude::px(140.)));

		core.mount_root(&Root::new::<FilteredFixture>(|| ()));

		let mut thumb = None;

		for (step, label, now, max) in [
			(None, "Max", 3., 3.),
			(Some("decrement"), "Extra High", 2., 2.),
			(Some("decrement"), "Medium", 1., 2.),
			(Some("increment"), "Extra High", 2., 2.),
		] {
			if let Some(step) = step {
				let action =
					EventPayload::Map(vec![("actionName", PayloadValue::Str(step.into()))]);

				assert!(core.component_event(
					thumb.unwrap(),
					EventKind::AccessibilityAction,
					&action
				));

				core.run_component_tasks();
			}

			let items = core.commit().unwrap().items;
			let expected = format!("Reasoning: {label}");
			let (id, props) = items
				.iter()
				.find_map(|item| match item {
					MountItem::ViewProps { id, props }
						if props.accessibility.label.as_deref() == Some(expected.as_str()) =>
						Some((*id, props)),
					_ => None,
				})
				.expect("native reasoning slider");

			assert_eq!(*thumb.get_or_insert(id), id);
			assert!(props.focus_stop(true));

			let value = props.accessibility.value.as_ref().unwrap();

			assert_eq!((value.now, value.max), (Some(now), Some(max)));

			if step.is_none() {
				assert!(items.iter().any(
					|item| matches!(item, MountItem::Text { text, .. } if text.text == "No override")
				));
			}
		}
	}

	#[tokio::test]
	async fn a_single_preference_with_no_current_value_is_an_explicit_choice() {
		let mut core =
			Core::new(ApproxTextEngine, prelude::size(prelude::px(260.), prelude::px(140.)));

		core.mount_root(&Root::new::<UnsetFixture>(|| ()));

		for label in ["Default", "Medium"] {
			let items = core.commit().unwrap().items;

			assert!(
				items
					.iter()
					.any(|item| matches!(item, MountItem::Text {text, ..} if text.text == label))
			);
			assert!(!items.iter().any(|item| matches!(item, MountItem::ViewProps {props, ..}
				if props.accessibility.role == AccessibilityRole::Adjustable)));

			if label == "Default" {
				let button = items
					.iter()
					.find_map(|item| match item {
						MountItem::ViewProps { id, props }
							if props.accessibility.label.as_deref()
								== Some("Use Medium reasoning") =>
							Some(*id),
						_ => None,
					})
					.expect("choice with no assumed default");

				assert!(core.component_event(button, EventKind::Press, &EventPayload::None));
			}
		}
	}

	#[tokio::test]
	async fn drag_follows_the_pointer_between_levels_and_only_snaps_on_release() {
		let mut core = picker();
		let items = core.commit().unwrap().items;
		let parent = |node| {
			items
				.iter()
				.find_map(|item| match item {
					MountItem::Insert { parent, child, .. } if *child == node => Some(*parent),
					_ => None,
				})
				.unwrap()
		};
		let thumb = items
			.iter()
			.find_map(|item| match item {
				MountItem::ViewProps { id, props }
					if props.accessibility.label.as_deref() == Some("Reasoning: Medium") =>
					Some(*id),
				_ => None,
			})
			.expect("native slider thumb");
		let rail = parent(thumb);
		let track = parent(rail);
		let outer = items
			.iter()
			.find_map(|item| match item {
				MountItem::Frame { id, .. } if core.listens(*id, EventKind::MouseMove) => Some(*id),
				_ => None,
			})
			.expect("slider wrapper");
		let mut span = 0.;

		for item in items {
			if let MountItem::Frame { id, frame } = item {
				if id == rail {
					span = frame.size.width.0;
				}

				core.component_event(id, EventKind::Layout, &EventPayload::Layout(frame));
			}
		}

		assert!(span > 0.);

		let mut pointer = |phase, fraction, timestamp| {
			let location = prelude::point(
				prelude::px(super::SLIDER_INSET + span * fraction),
				prelude::px(13.),
			);
			let event = TouchEvent {
				phase,
				timestamp,
				activated: None,
				modifiers: Default::default(),
				points: vec![TouchPoint {
					id: 1,
					target: track,
					path: if phase == TouchPhase::Start { vec![track, outer] } else { vec![] },
					page: location,
					location,
					changed: true,
					pointer_type: PointerType::Touch,
					pressure: 0.5,
					tilt_x: 0.,
					tilt_y: 0.,
					coalesced: vec![],
					eraser: false,
					barrel: false,
				}],
			};

			core.component_event(ROOT_ID, EventKind::Touch, &EventPayload::Touch(Box::new(event)));

			let mut frames = Vec::new();
			let mut animated = false;

			for _ in 0..3 {
				core.run_component_tasks();
				core.take_events(&mut Vec::new());

				let Some(batch) = core.commit() else { break };

				for item in batch.items {
					match item {
						MountItem::Frame { id, frame } if id == thumb =>
							frames.push(frame.origin.x.0 / span),
						MountItem::LayoutAnimation(_) => animated = true,
						_ => {},
					}
				}
			}

			(frames, animated)
		};

		pointer(TouchPhase::Start, 0., 0.);

		let (motion, _) = pointer(TouchPhase::Move, 0.33, 16.);

		assert!(motion.iter().any(|x| (x - 0.33).abs() < 0.01), "motion: {motion:?}");

		let (snap, animated) = pointer(TouchPhase::End, 0.33, 32.);

		assert!(snap.iter().any(|x| (x - 0.5).abs() < 0.01), "snap: {snap:?}");
		assert!(animated, "snap should animate");

		let (tap, animated) = pointer(TouchPhase::Start, 1., 64.);

		assert!(tap.iter().any(|x| (x - 1.).abs() < 0.01) && animated, "tap: {tap:?}");

		pointer(TouchPhase::End, 1., 80.);
	}

	#[tokio::test]
	async fn reasoning_hover_cancels_on_leave_and_moves_without_selecting_a_level() {
		let clock = Clock::manual(std::time::SystemTime::UNIX_EPOCH);
		let _scope = clock.enter();
		let mut core = picker();
		let items = core.commit().unwrap().items;
		let (track, frame) = items
			.into_iter()
			.find_map(|item| match item {
				MountItem::Frame { id, frame } if core.listens(id, EventKind::MouseMove) =>
					Some((id, frame)),
				_ => None,
			})
			.expect("reasoning track");

		assert!(core.component_event(track, EventKind::Layout, &EventPayload::Layout(frame)));

		let mut preview = |kind, fraction: f32, wait| {
			let mut mouse = MouseEvent::default();

			mouse.position = prelude::point(frame.size.width * fraction, frame.size.height / 2.);

			assert!(core.component_event(track, kind, &EventPayload::Mouse(mouse)));

			core.run_component_tasks();

			if wait {
				clock.advance_to(clock.now() + crate::motion::HOVER_DELAY);
				core.run_component_tasks();
			}

			core.commit()
				.into_iter()
				.flat_map(|batch| batch.items)
				.filter_map(|item| match item {
					MountItem::Text { text, .. } => Some(text.text.to_string()),
					_ => None,
				})
				.collect::<Vec<_>>()
		};

		assert!(preview(EventKind::MouseEnter, 0.5, false).is_empty());
		assert!(preview(EventKind::MouseLeave, 0.5, true).is_empty());
		assert_eq!(preview(EventKind::MouseEnter, 0.5, true), ["Medium → Extra High"]);
		assert_eq!(preview(EventKind::MouseMove, 1., false), ["Medium → Persistent"]);
		assert_eq!(preview(EventKind::MouseLeave, 1., true), ["Medium"]);
	}

	#[tokio::test]
	async fn the_selected_model_follows_the_checkmark_independently_of_keyboard_focus() {
		let mut core = picker();
		let mut rows = std::collections::HashMap::new();

		for (event, selected, stop) in [
			(None, "first", "first"),
			(Some(EventKind::Focus), "first", "second"),
			(Some(EventKind::Blur), "first", "first"),
			(Some(EventKind::Press), "second", "second"),
			(Some(EventKind::Blur), "second", "second"),
		] {
			if let Some(event) = event {
				let (id, _, _) = rows["second"];

				assert!(core.component_event(id, event, &EventPayload::None));
			}
			if let Some(batch) = core.commit() {
				for item in batch.items {
					if let MountItem::ViewProps { id, props } = item
						&& let Some(label @ ("first" | "second")) =
							props.accessibility.label.as_deref()
					{
						rows.insert(
							label.to_string(),
							(id, props.accessibility.state.selected, props.focus_stop(true)),
						);
					}
				}
			}

			for label in ["first", "second"] {
				assert_eq!(rows[label].1, selected == label);
				assert_eq!(rows[label].2, stop == label);
			}
		}
	}

	#[tokio::test]
	async fn cycling_resizes_only_the_trailing_edge_of_the_model_button() {
		let mut core =
			Core::new(ApproxTextEngine, prelude::size(prelude::px(500.), prelude::px(56.)));

		core.mount_root(&Root::new::<ComposerFixture>(|| ()));

		let items = core.commit().unwrap().items;
		let button = items
			.iter()
			.find_map(|item| match item {
				MountItem::ViewProps { id, props }
					if props.accessibility.label.as_deref() == Some("Next") =>
					Some(*id),
				_ => None,
			})
			.unwrap();
		let label = |name| {
			items
				.iter()
				.find_map(|item| match item {
					MountItem::Text { id, text, .. } if text.text.as_str() == name => {
						assert_eq!(text.spans[0].style.font_size, prelude::px(11.));
						assert_eq!(text.spans[0].style.line_height, prelude::px(16.));

						Some(*id)
					},
					_ => None,
				})
				.unwrap()
		};
		let name = label("Astra");
		let level = label("Medium");

		for next in ["Extra High", "Persistent", "Low", "Medium"] {
			assert!(core.component_event(button, EventKind::Press, &EventPayload::None));

			let changes = core.commit().unwrap().items;

			assert!(changes.iter().any(|item| match item {
				MountItem::Text { id, text, .. } => *id == level && text.text == next,
				_ => false,
			}));
			assert!(changes.iter().any(
				|item| matches!(item, MountItem::Text {text,..} if text.text.starts_with("width "))
			));

			for item in changes {
				match item {
					MountItem::Frame { id, .. } | MountItem::Text { id, .. } =>
						assert_ne!(id, name),
					_ => {},
				}
			}
		}
	}

	#[tokio::test]
	async fn pressing_a_speed_moves_the_single_radio_tab_stop() {
		let mut core = picker();
		let mut rows = std::collections::HashMap::new();

		for choice in ["Standard", "Fast", "Standard"] {
			if !rows.is_empty() {
				let (id, _, _) = rows[choice];

				assert!(core.component_event(id, EventKind::Press, &EventPayload::None));
			}

			core.run_component_tasks();

			let items = core.commit().unwrap().items;

			for item in items {
				if let MountItem::ViewProps { id, props } = item
					&& let Some(label) = props.accessibility.label.as_deref()
					&& let Some(name) =
						["Standard", "Fast"].into_iter().find(|name| label.starts_with(name))
				{
					rows.insert(
						name,
						(id, props.accessibility.state.selected, props.focus_stop(true)),
					);
				}
			}
			for name in ["Standard", "Fast"] {
				assert_eq!(rows[name].1, name == choice, "selected {name} after {choice}");
				assert_eq!(rows[name].2, name == choice, "focus stop {name} after {choice}");
			}
		}
	}
}
