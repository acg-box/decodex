//! Preview external Codex conversations and confirm their permanent home.
#[path = "agent_desktop_projects.rs"] mod desktop_projects;
#[path = "agent_catalog_management.rs"] mod management;

use std::{
	cmp::Reverse,
	collections::{HashMap, HashSet},
	iter,
	time::Duration,
};

use catalog_browser::{
	LIST_FRACTION, Section, Sections,
	selection::{self, LeadingCheck},
};
use gpui::{
	AnyElement, ClickEvent, Context, Div, Entity, Focusable as _, IntoElement as _, KeyDownEvent,
	Pixels, Role, ScrollHandle, Stateful, Task, Toggled,
	prelude::{
		FluentBuilder, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled,
	},
};
use tokio::runtime::Builder;

use crate::{
	shell::{
		Destination,
		agent_surface::{
			AgentClient, AgentSurface, Catalog, CatalogEvent, ComposerInput, catalog_browser,
			markdown,
		},
		workspace_symbols::{self, Symbol},
	},
	ui_empty,
	ui_feedback::{self, Feedback},
	ui_loading,
	ui_motion::{self, Choice, HoverHint as _, Segmented},
	ui_scroll::SmoothScrollArea as _,
	ui_theme::{
		self, BODY_SIZE, CONTROL_GROUP_HEIGHT, CONTROL_SIZE, HOVER_FILL, SETTINGS_CONTROL_HEIGHT,
	},
	ui_time,
};
use decodex_protocol::{
	AccountClient, AccountsResult, AgentActionDto, AgentCommandResponse, AgentSnapshotDto,
	ClientFailure, ClientProfile, EntityId, IdempotencyKey, NativeThreadCandidate,
	NativeThreadPage, work::ThreadRegistration,
};
use management::Batch;

#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub(super) enum Grouping {
	#[default]
	Time,
	Project,
}
impl Grouping {
	fn order(self, rows: &mut [NativeThreadCandidate]) {
		rows.sort_by_key(|row| Reverse(row.updated_at_micros));

		if self == Self::Project {
			// Stable sorting keeps the newest thread first within each project.
			let mut ranks = HashMap::new();

			for project in rows.iter().filter_map(|row| row.project.as_ref()) {
				let next = ranks.len();

				ranks.entry(project.id.clone()).or_insert(next);
			}

			rows.sort_by_key(|row| row.project.as_ref().map_or(usize::MAX, |p| ranks[&p.id]));
		}
	}
}

enum Source {
	Codex,
	Agent(String),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CatalogProblem {
	NoAccounts,
	Unavailable,
	ClientStart,
	Service(ClientFailure),
}
impl CatalogProblem {
	fn message(self) -> &'static str {
		match self {
			Self::NoAccounts =>
				"Add a subscription account in Settings > Accounts to see its conversations.",
			Self::Unavailable => "Codex could not load the conversation list. Try again.",
			Self::ClientStart => "Could not connect to Codex. Try again.",
			Self::Service(ClientFailure::ProtocolDisconnected) =>
				"Could not reach the Decodex service. Check Diagnostics and try again.",
			Self::Service(ClientFailure::ProtocolTimeout) =>
				"The service took too long to respond. Try again.",
			Self::Service(ClientFailure::ServiceVersionMismatch) =>
				"The app and service use different protocol versions. Update Decodex.",
			Self::Service(ClientFailure::RemoteMutationUnsupported) =>
				"Connect to a local Decodex service to view conversations.",
			Self::Service(failure) => super::super::startup_failure(failure),
		}
	}

	fn destination(self) -> Option<Destination> {
		match self {
			Self::NoAccounts => Some(Destination::Accounts),
			Self::Service(_) => Some(Destination::Health),
			Self::Unavailable | Self::ClientStart => None,
		}
	}
}

enum Mutation {
	Idle,
	Confirming(ThreadRegistration),
	Saving(IdempotencyKey),
	Saved(String),
	Failed(String),
}

impl AgentSurface {
	pub(super) fn open_thread_registration(
		&mut self,
		context: Option<&str>,
		cx: &mut Context<Self>,
	) {
		let source = match context {
			None => Source::Codex,
			Some(id) if self.can_adopt_for_agent(id) => Source::Agent(id.to_owned()),
			Some(_) => return,
		};

		self.cancel_dictation(cx);
		self.clear_archive_selection();
		self.start_registration(source, None, cx);
		cx.emit(CatalogEvent::Open(Catalog::Codex));
	}

	pub(super) fn open_pinned_conversation(
		&mut self,
		candidate: &NativeThreadCandidate,
		cx: &mut Context<Self>,
	) {
		if let Some(work) = self.snapshot.as_ref().and_then(|s| {
			s.work_items.iter().find(|w| w.codex_thread_id.as_ref() == Some(&candidate.thread_id))
		}) {
			self.open_navigation_conversation(&work.id.clone(), cx);

			return;
		}

		self.open_thread_registration(None, cx);
		self.select_registration(Some(candidate.clone()), cx);
	}

	fn start_registration(
		&mut self,
		source: Source,
		selected: Option<NativeThreadCandidate>,
		cx: &mut Context<Self>,
	) {
		let search = super::resource_field("Search conversations", "Search conversations", cx);

		cx.subscribe(&search, |s, input, event, cx| {
			if !matches!(event, crate::composer_input::ComposerEvent::Changed) {
				return;
			}

			let Some(panel) = s.workspace.registration.as_mut() else { return };
			let term = input.read(cx).content().trim();

			if panel.search != input || term == panel.term {
				return;
			}
			if !matches!(panel.mutation, Mutation::Saving(_) | Mutation::Saved(_)) {
				panel.selected = None;
				panel.mutation = Mutation::Idle;
			}

			panel.batch.reset_selection();

			panel.term = term.to_owned();
			panel.list_scroll = Default::default();

			panel.search_hits.clear();

			panel.cursor = None;
			panel.read = None;

			s.read_registration_page(cx);
		})
		.detach();
		self.workspace.registration = Some(Panel {
			source,
			search,
			selected,
			threads: Vec::new(),
			search_hits: Vec::new(),
			term: String::new(),
			list_scroll: Default::default(),
			cursor: None,
			read: None,
			read_error: None,
			batch: Default::default(),
			mutation: Mutation::Idle,
		});

		self.read_registration_page(cx);
		cx.notify();
	}

	fn select_registration(
		&mut self,
		candidate: Option<NativeThreadCandidate>,
		cx: &mut Context<Self>,
	) {
		if let Some(panel) = self.workspace.registration.as_mut()
			&& !matches!(panel.mutation, Mutation::Saving(_) | Mutation::Saved(_))
		{
			panel.selected = candidate;
			panel.mutation = Mutation::Idle;

			cx.notify();
		}
	}

	fn hover_registration(&mut self, candidate: &NativeThreadCandidate, cx: &mut Context<Self>) {
		let Some(panel) = self.workspace.registration.as_ref() else { return };

		if !matches!(panel.mutation, Mutation::Idle)
			|| panel.selected.as_ref().is_some_and(|row| row.thread_id == candidate.thread_id)
		{
			return;
		}

		ui_motion::begin_interaction();

		self.select_registration(Some(candidate.clone()), cx);
	}

	fn read_registration_page(&mut self, cx: &mut Context<Self>) {
		let Some(panel) = self.workspace.registration.as_mut() else { return };

		if panel.read.is_some() {
			return;
		}

		let Some(profile) = self.profile.clone() else {
			panel.read_error = Some(CatalogProblem::Service(ClientFailure::ProtocolDisconnected));

			cx.notify();

			return;
		};

		panel.read_error = None;

		let cursor = panel.cursor.clone();
		let term = panel.term.clone();
		let input = panel.search.clone();

		panel.read = Some(cx.spawn(async move |surface, cx| {
			let executor = cx.background_executor().clone();
			let search = (!term.is_empty()).then(|| term.clone());

			if search.is_some() && cursor.is_none() {
				executor.timer(Duration::from_millis(180)).await;
			}

			let result = executor
				.spawn(async move {
					let runtime = Builder::new_current_thread()
						.enable_all()
						.build()
						.map_err(|_| CatalogProblem::ClientStart)?;

					runtime.block_on(load_catalog(profile, cursor, search))
				})
				.await;
			let _ = surface.update(cx, |s, cx| {
				let Some(panel) = s.workspace.registration.as_mut() else { return };

				if panel.search != input || panel.term != term {
					return;
				}

				panel.read = None;

				match result {
					Ok(page) if page.next_cursor.is_some() && page.next_cursor == panel.cursor => {
						panel.read_error = Some(CatalogProblem::Unavailable);
					},
					Ok(page) => {
						if term.is_empty() {
							if panel.cursor.is_none() {
								panel.threads.clear();
							}

							panel.threads.extend(page.threads);
						} else {
							panel.search_hits.extend(page.threads);
						}

						panel.cursor = page.next_cursor;
					},
					Err(message) => panel.read_error = Some(message),
				}

				s.finish_select_all_pages(cx);
				cx.notify();
			});
		}));

		cx.notify();
	}

	fn finish_thread_registration(
		&mut self,
		key: &IdempotencyKey,
		result: &Result<AgentCommandResponse, String>,
	) {
		let Some(panel) = self.workspace.registration.as_mut() else { return };

		if !matches!(&panel.mutation, Mutation::Saving(pending) if pending == key) {
			return;
		}

		panel.mutation = match result {
			Ok(AgentCommandResponse::Accepted { work_id }) =>
				Mutation::Saved(work_id.as_str().to_owned()),
			Ok(AgentCommandResponse::Rejected { error }) =>
				Mutation::Failed(super::command_rejection_message(error)),
			Ok(AgentCommandResponse::PotentiallyDispatched { .. }) => Mutation::Failed(
				"Could not confirm adoption. Refresh the conversation list to check.".into(),
			),
			Err(message) => Mutation::Failed(message.clone()),
		};
	}

	pub(super) fn open_registered_thread(&mut self, cx: &mut Context<Self>) {
		let Some(panel) = self.workspace.registration.as_ref() else { return };
		let Mutation::Saved(thread) = &panel.mutation else { return };
		let open = matches!(panel.source, Source::Codex);
		let Some(work) = self.snapshot.as_ref().and_then(|s| {
			s.work_items.iter().find(|w| w.codex_thread_id.as_deref() == Some(thread))
		}) else {
			return;
		};
		let id = work.id.clone();

		self.workspace.registration = None;

		cx.emit(CatalogEvent::Close);

		if open {
			self.workspace.graph_expanded = false;

			self.open_navigation_conversation(&id, cx);
		}

		cx.notify();
	}

	pub(crate) fn cancel_adoption_choice(&mut self, cx: &mut Context<Self>) -> bool {
		let Some(panel) = self.workspace.registration.as_mut() else { return false };

		if !matches!(panel.mutation, Mutation::Confirming(_)) {
			return false;
		}

		panel.mutation = Mutation::Idle;

		cx.notify();

		true
	}

	fn review_adoption(
		&mut self,
		thread: &str,
		relation: ThreadRegistration,
		cx: &mut Context<Self>,
	) {
		let Some(panel) = self.workspace.registration.as_mut() else { return };

		if !panel.batch.active()
			&& panel.selected.as_ref().is_some_and(|row| row.thread_id == thread)
			&& matches!(
				panel.mutation,
				Mutation::Idle | Mutation::Failed(_) | Mutation::Confirming(_)
			) {
			panel.mutation = Mutation::Confirming(relation);

			cx.notify();
		}
	}

	fn confirm_adoption(&mut self, thread: &str, cx: &mut Context<Self>) {
		let profile = self.profile.clone().filter(|_| self.command_connection_ready());
		let Some(panel) = self.workspace.registration.as_mut() else { return };
		let Mutation::Confirming(relation) = &panel.mutation else { return };

		if panel.selected.as_ref().is_none_or(|c| c.thread_id != thread) {
			return;
		}

		let Ok(thread_id) = EntityId::new(thread) else {
			panel.mutation = Mutation::Failed("Invalid Codex conversation ID.".into());

			cx.notify();

			return;
		};
		let Some(profile) = profile else {
			panel.mutation = Mutation::Failed("Connect to the service and try again.".into());

			cx.notify();

			return;
		};
		let action = AgentActionDto::RegisterNativeThread { thread_id, relation: relation.clone() };
		let key = IdempotencyKey::new(super::unique_command()).expect("generated command identity");

		panel.mutation = Mutation::Saving(key.clone());

		let request_profile = profile.clone();
		let request_key = key.clone();
		let request = cx.background_executor().spawn(async move {
			let runtime = Builder::new_current_thread()
				.enable_all()
				.build()
				.map_err(|_| "Could not start the client.".to_owned())?;

			runtime
				.block_on(AgentClient::new(request_profile).execute(action, request_key))
				.map_err(|error| CatalogProblem::Service(error).message().to_owned())
		});

		cx.spawn(async move |surface, cx| {
			let result = request.await;
			let _ = surface.update(cx, |s, cx| {
				if s.profile.as_ref() == Some(&profile) {
					s.finish_thread_registration(&key, &result);
					s.refresh(cx);
					cx.notify();
				}
			});
		})
		.detach();

		cx.notify();
	}

	pub(super) fn adopt_conversation_entry(
		&self,
		selector: String,
		id: &str,
		cx: &mut Context<Self>,
	) -> Option<AnyElement> {
		if !self.can_adopt_for_agent(id) {
			return None;
		}

		let work = id.to_owned();

		Some(self.conversation_action_button(
			selector,
			"Adopt",
			"Choose a conversation for this Agent to manage",
			cx,
			move |s, _, cx| {
				s.open_thread_registration(Some(&work), cx);
			},
		))
	}

	pub(super) fn can_adopt_for_agent(&self, id: &str) -> bool {
		self.snapshot.as_ref().is_some_and(|s| {
			!self.is_assistant_conversation(id)
				&& !s.archived_work_ids.contains(id)
				&& s.agents.iter().any(|a| a.id == id)
		})
	}

	fn registration_id_available(&self, id: &str) -> bool {
		self.snapshot.as_ref().is_some_and(|s| !s.archived_work_ids.contains(id))
	}

	fn registration_heading(&self, cx: &mut Context<Self>) -> AnyElement {
		gpui::div()
			.w_full()
			.min_w_0()
			.flex()
			.items_center()
			.justify_between()
			.gap_1()
			.child(ui_empty::catalog_heading(Symbol::NavigationChats, "Codex conversations"))
			.child(self.conversation_grouping(cx))
			.into_any_element()
	}

	pub(super) fn render_thread_registration(
		&mut self,
		width: Pixels,
		cx: &mut Context<Self>,
	) -> AnyElement {
		if self.workspace.registration.is_none() {
			self.start_registration(Source::Codex, None, cx);
		}

		let wide = catalog_browser::wide(width);
		let panel = self.workspace.registration.as_mut().expect("initialized catalog");
		let candidates = panel.candidates(self.snapshot.as_ref(), self.workspace.catalog_grouping);

		if wide
			&& panel.selected.is_none()
			&& let Some(first) = candidates.first()
		{
			panel.selected = Some(first.clone());
		}

		let panel =
			self.workspace.registration.as_ref().expect("catalog remains open after selection");
		let selected = panel.selected.as_ref();
		let listing = wide || selected.is_none() || panel.batch.active();
		let viewport = catalog_browser::Viewport::default();
		let mut catalog = catalog_browser::frame("thread-registration", &viewport);

		if listing {
			let heading = if panel.batch.active() {
				Self::catalog_batch_heading(panel, &candidates, cx)
			} else {
				self.registration_heading(cx)
			};

			catalog = catalog
				.child(
					gpui::div()
						.id("registration-heading")
						.w_full()
						.min_w_0()
						.flex_none()
						.h(gpui::px(CONTROL_GROUP_HEIGHT))
						.when(wide, |row| row.w(gpui::relative(LIST_FRACTION)))
						.child(
							ui_motion::arrival(panel.batch.heading_state(), heading)
								.starting_opacity(0.65),
						),
				)
				.child(catalog_browser::search_toolbar(
					wide,
					"registration-search",
					Some(&panel.search),
				))
				.when(panel.batch.confirm_delete, |catalog| {
					catalog.child(catalog_browser::selection_deletion_notice(
						panel.batch.selection.ids.len(),
					))
				});
		} else {
			catalog = catalog.child(catalog_browser::back(
				"registration-back",
				"Back to conversations",
				cx,
				|s, window, cx| {
					let Some(panel) = s.workspace.registration.as_ref() else { return };
					let focus = panel.search.read(cx).focus_handle(cx);

					s.select_registration(None, cx);
					window.on_next_frame(move |window, cx| window.focus(&focus, cx));
				},
			));
		}

		catalog = catalog.child(catalog_browser::panes(
			listing.then(|| self.registration_choices(panel, candidates, wide, cx)),
			selected
				.filter(|_| wide || !listing)
				.map(|row| self.registration_preview(panel, row, wide, &viewport, cx)),
		));

		if let Some(candidate) = selected.filter(|_| wide || !listing) {
			catalog = catalog.child(
				catalog_browser::footer(width)
					.when(wide, |footer| footer.min_h(gpui::px(SETTINGS_CONTROL_HEIGHT + 9.)))
					.child(catalog_browser::thread_identifier(&candidate.thread_id))
					.when(!panel.batch.active(), |footer| {
						footer.children(self.adoption_controls(candidate, panel, cx))
					}),
			);
		}

		if wide && matches!(panel.mutation, Mutation::Idle) {
			catalog = catalog_browser::navigation(catalog, cx, |s, forward, window, cx| {
				let Some(panel) = s.workspace.registration.as_ref() else { return };
				let search = panel.search.read(cx);

				if search.is_composing() {
					return;
				}

				let rows = panel.candidates(s.snapshot.as_ref(), s.workspace.catalog_grouping);
				let current = rows.iter().position(|r| {
					panel.selected.as_ref().is_some_and(|v| v.thread_id == r.thread_id)
				});

				if let Some(i) = catalog_browser::adjacent(forward, current, rows.len()) {
					window.focus(&search.focus_handle(cx), cx);
					panel.list_scroll.scroll_to_item(i);
					s.select_registration(Some(rows[i].clone()), cx);
				}
			});
		}

		ui_motion::arrival(if listing { "conversations" } else { "preview" }, catalog)
			.starting_opacity(0.55)
			.into_any_element()
	}

	fn conversation_grouping(&self, cx: &Context<Self>) -> Segmented {
		Segmented::new(
			"conversation-grouping",
			"Group conversations",
			[
				Choice::new("group-by-time", "Time", "Group by update date"),
				Choice::new("group-by-project", "Project", "Group by project, with Chats last"),
			],
			usize::from(self.workspace.catalog_grouping == Grouping::Project),
			cx.listener(|s, index: &usize, _, cx| {
				let next = if *index == 0 { Grouping::Time } else { Grouping::Project };

				if s.workspace.catalog_grouping != next {
					s.workspace.catalog_grouping = next;

					if let Some(panel) = s.workspace.registration.as_mut() {
						panel.list_scroll = Default::default();

						if matches!(panel.mutation, Mutation::Idle) {
							panel.selected = None;
						}
					}

					cx.notify();
				}
			}),
		)
		.label_size(BODY_SIZE)
	}

	fn registration_rows(
		&self,
		panel: &Panel,
		candidates: Vec<NativeThreadCandidate>,
		wide: bool,
		cx: &mut Context<Self>,
	) -> Stateful<Div> {
		let mut rows = gpui::div()
			.id("registration-candidates")
			.debug_selector(|| "registration-candidates".into())
			.size_full()
			.min_h_0()
			.min_w_0()
			.flex()
			.flex_col();
		let manage = matches!(panel.source, Source::Codex)
			&& matches!(panel.mutation, Mutation::Idle | Mutation::Failed(_));
		let mut sections = Sections::default();

		for candidate in candidates {
			let id = candidate.thread_id.clone();
			let updated = candidate.updated_at_micros;
			let project = candidate.project.clone();
			let title = conversation_title(&candidate).to_owned();
			let selected =
				panel.selected.as_ref().is_some_and(|c| c.thread_id == candidate.thread_id);
			let keyboard = candidate.clone();
			let row = catalog_browser::conversation_row(format!("choose-thread-{id}"), selected)
				.role(if manage && (wide || panel.batch.active()) {
					Role::CheckBox
				} else {
					Role::Button
				})
				.when(manage && (wide || panel.batch.active()), |r| {
					r.aria_toggled(if panel.batch.selection.ids.contains(&id) {
						Toggled::True
					} else {
						Toggled::False
					})
				})
				.aria_label(title.clone())
				.aria_selected(selected)
				.when(wide, |row| {
					let preview = candidate.clone();

					row.on_hover(cx.listener(move |s, inside: &bool, _, cx| {
						if *inside {
							s.hover_registration(&preview, cx);
						}
					}))
				})
				.child(
					gpui::div()
						.flex_1()
						.min_w_0()
						.flex()
						.items_center()
						.when(manage, |r| {
							r.child(LeadingCheck {
								id: format!("registration-check-{id}"),
								selecting: panel.batch.active(),
								checked: panel.batch.selection.ids.contains(&id),
							})
						})
						.child(catalog_browser::row_title().truncate().child(title)),
				)
				.when(manage && !wide && !panel.batch.active(), |row| {
					let key = id.clone();

					row.child(super::catalog_action(
						selection::checkbox(
							format!("select-thread-{id}"),
							format!("Select {}", conversation_title(&candidate)),
							false,
							false,
						),
						cx,
						move |s, _, cx| s.toggle_catalog_row(&key, false, cx),
					))
				})
				.on_click(cx.listener(move |s, event: &ClickEvent, _, cx| {
					s.activate_catalog_row(&candidate, manage, wide, event.modifiers().shift, cx);
				}))
				.on_key_down(cx.listener(move |s, key: &KeyDownEvent, _, cx| {
					if !key.is_held && ["enter", "space"].contains(&key.keystroke.key.as_str()) {
						cx.stop_propagation();
						s.activate_catalog_row(
							&keyboard,
							manage,
							wide,
							key.keystroke.modifiers.shift,
							cx,
						);
					}
				}));
			let date;
			let section = match self.workspace.catalog_grouping {
				Grouping::Time => {
					date = ui_time::local_parts(updated).0;

					Section::Date(&date)
				},
				Grouping::Project => project.as_ref().map_or(Section::Chats, Section::Project),
			};

			rows = rows.child(sections.row(&id, Some(section), row));
		}

		rows
	}

	fn registration_page_trigger(panel: &Panel, cx: &Context<Self>) -> Option<AnyElement> {
		let cursor =
			panel.cursor.clone().filter(|_| panel.read.is_none() && panel.read_error.is_none())?;
		let owner = cx.weak_entity();
		let search = panel.search.clone();
		let term = panel.term.clone();

		Some(
			gpui::canvas(
				move |bounds, window, cx| {
					if !bounds.intersect(&window.content_mask().bounds).is_empty() {
						cx.defer(move |cx| {
							let _ = owner.update(cx, |s, cx| {
								if s.workspace.registration.as_ref().is_some_and(|current| {
									current.search == search
										&& current.term == term
										&& current.cursor.as_ref() == Some(&cursor)
										&& current.read_error.is_none()
								}) {
									s.read_registration_page(cx);
								}
							});
						});
					}
				},
				|_, _, _, _| {},
			)
			.h(gpui::px(1.))
			.w_full()
			.flex_none()
			.into_any_element(),
		)
	}

	fn registration_choices(
		&self,
		panel: &Panel,
		candidates: Vec<NativeThreadCandidate>,
		wide: bool,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let count = candidates.len();
		let mut rows = self
			.registration_rows(panel, candidates, wide, cx)
			.children(Self::registration_page_trigger(panel, cx));

		if panel.read.is_some() {
			rows = rows.child(ui_loading::loading("Loading conversations"));
		} else if count == 0 && panel.cursor.is_none() && panel.read_error.is_none() {
			rows = rows.child(if panel.term.is_empty() {
				ui_empty::list_state(
					Symbol::NavigationChats,
					"No conversations available",
					"Codex conversations you can bring into Decodex appear here.",
				)
			} else {
				ui_empty::list_state(
					Symbol::ActivitySearch,
					"No matching conversations",
					"Try a different title or a phrase from the conversation.",
				)
				.child(self.clear_catalog_search(&panel.search, cx))
			});
		}

		let mut view = gpui::div().size_full().min_w_0().min_h_0().flex().flex_col().gap_2();

		if let Some(message) = &panel.batch.feedback {
			view = view.children(ui_feedback::inline_feedback(
				"catalog-management-feedback",
				"",
				&Feedback::error(message),
			));
		}
		if let Source::Agent(id) = &panel.source
			&& let Some(agent) =
				self.snapshot.as_ref().and_then(|s| s.agents.iter().find(|a| &a.id == id))
		{
			let label = self.agent_conversation_label(agent);

			view = view
				.child(gpui::div().truncate().child(format!("Choose a conversation for {label}.")));
		}
		if let Some(error) = panel.read_error {
			let mut actions = gpui::div().flex().flex_wrap().justify_center().gap_1();

			if let Some(destination) = error.destination() {
				let (id, label) = if destination == Destination::Accounts {
					("registration-open-accounts", "Open Accounts")
				} else {
					("registration-open-diagnostics", "Open Diagnostics")
				};

				actions = actions.child(self.conversation_action_button(
					id.into(),
					label,
					label,
					cx,
					move |_, _, cx| cx.emit(CatalogEvent::OpenSettings(destination)),
				));
			}

			actions = actions.child(self.conversation_action_button(
				"registration-retry".into(),
				"Retry",
				"Retry",
				cx,
				|s, _, cx| s.read_registration_page(cx),
			));
			rows = if count == 0 {
				rows.child(
					ui_empty::list_state(
						Symbol::NavigationChats,
						"Conversations unavailable",
						error.message(),
					)
					.child(actions),
				)
			} else {
				rows.child(
					gpui::div()
						.flex()
						.flex_col()
						.items_start()
						.child(error.message())
						.child(actions),
				)
			};
		}

		let mode = match self.workspace.catalog_grouping {
			Grouping::Time => "time",
			Grouping::Project => "project",
		};

		view.child(
			gpui::div().flex_1().min_h_0().w_full().overflow_hidden().child(ui_motion::arrival(
				mode,
				rows.smooth_scroll(format!("registration-list-{mode}-{}", panel.term))
					.with_handle(&panel.list_scroll)
					.with_overflow_hint()
					.contain_scroll()
					.with_scrollbar("registration-list-scrollbar", "Scroll conversations"),
			)),
		)
		.into_any_element()
	}

	fn registration_preview(
		&self,
		panel: &Panel,
		candidate: &NativeThreadCandidate,
		wide: bool,
		viewport: &catalog_browser::Viewport,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let title = conversation_title(candidate);
		let review = if let Mutation::Confirming(destination) = &panel.mutation {
			Some(destination)
		} else {
			None
		};
		let preview = candidate
			.preview
			.as_deref()
			.filter(|_| review.is_none())
			.map(|text| markdown::after_repeated_title(text.trim(), title))
			.filter(|text| !text.is_empty());
		let mut article = catalog_browser::article(
			wide,
			title,
			(review.is_none() && candidate.updated_at_micros > 0)
				.then(|| format!("Updated {}", ui_time::timestamp(candidate.updated_at_micros))),
		)
		.when_some(preview, |view, preview| {
			view.child(
				gpui::div()
					.id("registration-preview")
					.debug_selector(|| "registration-preview".into())
					.w_full()
					.min_w_0()
					.flex_none()
					.child(markdown::render(
						preview,
						&format!("registration-preview-{}", candidate.thread_id),
					)),
			)
		});

		if let Some(relation) = review {
			article = article.child(self.adoption_destination(
				&candidate.thread_id,
				&panel.source,
				relation,
				cx,
			));
		}
		if let Mutation::Failed(message) = &panel.mutation {
			article = article.child(super::muted(message.clone()));
		}

		catalog_browser::reader(
			"registration-actions",
			"Scroll conversation details",
			format!("{}-{}", candidate.thread_id, review.is_some()),
			article,
			viewport,
		)
	}

	fn adoption_target_name(&self, id: &str) -> Option<String> {
		self.snapshot
			.as_ref()?
			.agents
			.iter()
			.find(|a| a.id == id && self.registration_id_available(id))
			.map(|a| self.agent_conversation_label(a))
	}

	fn adoption_destination(
		&self,
		thread: &str,
		source: &Source,
		relation: &ThreadRegistration,
		cx: &mut Context<Self>,
	) -> AnyElement {
		match source {
			Source::Agent(id) => match self.adoption_target_name(id) {
				Some(name) =>
					super::muted(format!("{name} will permanently manage this conversation."))
						.into_any_element(),
				None => super::muted("This agent is no longer available.").into_any_element(),
			},
			Source::Codex => {
				let destinations = iter::once((
					"registration-chats".to_owned(),
					"Chats".to_owned(),
					ThreadRegistration::Promote {},
				))
				.chain(
					self.snapshot
						.iter()
						.flat_map(|s| s.agents.iter())
						.filter(|a| self.registration_id_available(&a.id))
						.map(|a| {
							(
								format!("registration-assign-{}", a.id),
								self.agent_conversation_label(a),
								ThreadRegistration::Assign { agent_id: a.id.clone() },
							)
						}),
				);
				let mut count = 0;
				let mut list = gpui::div()
					.id("registration-targets")
					.role(Role::RadioGroup)
					.aria_label("Conversation destination (permanent)")
					.size_full()
					.flex()
					.flex_col();

				for (id, name, target) in destinations {
					count += 1;

					let current = relation == &target;
					let thread = thread.to_owned();
					let selector = id.clone();
					let row = ui_theme::menu_row(id, true)
						.debug_selector(move || selector.clone())
						.role(Role::RadioButton)
						.aria_label(name.clone())
						.aria_toggled(if current { Toggled::True } else { Toggled::False })
						.aria_selected(current)
						.flex()
						.items_center()
						.gap_2()
						.when(current, |row| row.bg(ui_theme::rgba(HOVER_FILL)))
						.child(workspace_symbols::icon_sized(
							if matches!(target, ThreadRegistration::Promote {}) {
								Symbol::NavigationChats
							} else {
								Symbol::Agents
							},
							14.,
						))
						.child(gpui::div().min_w_0().flex_1().truncate().child(name))
						.when(current, |row| row.child("✓"));

					list = list.child(super::catalog_action(row, cx, move |s, _, cx| {
						s.review_adoption(&thread, target.clone(), cx)
					}));
				}

				gpui::div()
					.w_full()
					.min_w_0()
					.flex()
					.flex_col()
					.gap_1()
					.child(super::muted("Choose a destination. This choice is permanent."))
					.child(
						gpui::div()
							.id("registration-picker")
							.debug_selector(|| "registration-picker".into())
							.h(gpui::px((count as f32 * CONTROL_SIZE).min(140.)))
							.overflow_hidden()
							.child(
								list.smooth_scroll("registration-agent-list")
									.contain_scroll()
									.with_scrollbar(
										"registration-agent-scrollbar",
										"Scroll destinations",
									),
							),
					)
					.into_any_element()
			},
		}
	}

	fn default_adoption(&self) -> Option<ThreadRegistration> {
		match &self.workspace.registration.as_ref()?.source {
			Source::Codex => Some(ThreadRegistration::Promote {}),
			Source::Agent(id) if self.adoption_target_name(id).is_some() =>
				Some(ThreadRegistration::Assign { agent_id: id.clone() }),
			Source::Agent(_) => None,
		}
	}

	fn adoption_controls(
		&self,
		candidate: &NativeThreadCandidate,
		panel: &Panel,
		cx: &mut Context<Self>,
	) -> Option<AnyElement> {
		let thread_id = candidate.thread_id.as_str();

		match panel.mutation {
			Mutation::Saving(_) =>
				return Some(ui_loading::loading("Adopting conversation").into_any_element()),
			Mutation::Saved(_) =>
				return Some(ui_loading::loading("Loading adopted conversation").into_any_element()),
			_ => {},
		}

		let Some(snapshot) = self.snapshot.as_ref() else {
			return Some(
				super::muted("Connect to the service to adopt this conversation.")
					.into_any_element(),
			);
		};

		if snapshot.work_items.iter().any(|w| w.codex_thread_id.as_deref() == Some(thread_id)) {
			return Some(
				super::muted("This conversation is already in Decodex.").into_any_element(),
			);
		}

		let thread = thread_id.to_owned();
		let primary_row = gpui::div().flex_none().flex().items_center().justify_end().gap_2();

		if let Mutation::Confirming(relation) = &panel.mutation {
			let cancel = registration_button(
				"registration-cancel".into(),
				"Cancel".into(),
				false,
				cx,
				|s, cx| {
					s.cancel_adoption_choice(cx);
				},
			);

			if let ThreadRegistration::Assign { agent_id } = relation
				&& self.adoption_target_name(agent_id).is_none()
			{
				return Some(primary_row.child(cancel).into_any_element());
			}

			let confirm = registration_button(
				"registration-confirm".into(),
				match relation {
					ThreadRegistration::Promote {} => "Add to Chats",
					ThreadRegistration::Assign { .. } => "Assign to agent",
				}
				.into(),
				true,
				cx,
				move |s, cx| s.confirm_adoption(&thread, cx),
			);

			return Some(primary_row.child(cancel).child(confirm).into_any_element());
		}

		if self.default_adoption().is_none() {
			return Some(super::muted("This agent is no longer available.").into_any_element());
		}

		Some(
			primary_row
				.child(registration_button(
					format!("adopt-thread-{thread}"),
					"Adopt".into(),
					true,
					cx,
					move |s, cx| {
						if let Some(relation) = s.default_adoption() {
							s.review_adoption(&thread, relation, cx);
						}
					},
				))
				.into_any_element(),
		)
	}
}

pub(super) struct Panel {
	source: Source,
	search: Entity<ComposerInput>,
	threads: Vec<NativeThreadCandidate>,
	search_hits: Vec<NativeThreadCandidate>,
	term: String,
	list_scroll: ScrollHandle,
	cursor: Option<String>,
	read: Option<Task<()>>,
	read_error: Option<CatalogProblem>,
	selected: Option<NativeThreadCandidate>,
	mutation: Mutation,
	batch: Batch,
}
impl Panel {
	fn candidates(
		&self,
		snapshot: Option<&AgentSnapshotDto>,
		grouping: Grouping,
	) -> Vec<NativeThreadCandidate> {
		let query = self.term.to_lowercase();
		let mut seen: HashSet<_> = snapshot
			.iter()
			.flat_map(|s| &s.work_items)
			.filter_map(|work| work.codex_thread_id.clone())
			.collect();
		let matches_loaded = |c: &&NativeThreadCandidate| {
			query.is_empty()
				|| c.title.to_lowercase().contains(&query)
				|| c.thread_id.to_lowercase().contains(&query)
				|| c.preview.as_ref().is_some_and(|p| p.to_lowercase().contains(&query))
		};
		let mut candidates: Vec<_> = self
			.search_hits
			.iter()
			.chain(self.threads.iter().filter(matches_loaded))
			.filter(|c| seen.insert(c.thread_id.clone()))
			.cloned()
			.collect();

		grouping.order(&mut candidates);

		candidates
	}
}

fn conversation_title(candidate: &NativeThreadCandidate) -> &str {
	match candidate.title.trim() {
		"" => "Untitled conversation",
		title => title,
	}
}

fn registration_button(
	id: String,
	label: String,
	primary: bool,
	cx: &Context<AgentSurface>,
	action: impl Fn(&mut AgentSurface, &mut Context<AgentSurface>) + 'static,
) -> AnyElement {
	let button = if primary {
		ui_theme::settings_primary_button(id, label.clone())
	} else {
		ui_theme::settings_button(id, label.clone())
	};

	super::catalog_action(button.max_w_full().min_w_0().hover_hint(label), cx, move |s, _, cx| {
		action(s, cx)
	})
}

async fn load_catalog(
	profile: ClientProfile,
	cursor: Option<String>,
	search: Option<String>,
) -> Result<NativeThreadPage, CatalogProblem> {
	if let Some(mut page) = AgentClient::new(profile.clone())
		.native_threads(cursor, search)
		.await
		.map_err(CatalogProblem::Service)?
	{
		desktop_projects::complete_memberships(&mut page.threads);

		return Ok(page);
	}

	if matches!(AccountClient::new(profile).list().await, Ok(AccountsResult::Available { accounts, .. }) if accounts.is_empty())
	{
		Err(CatalogProblem::NoAccounts)
	} else {
		Err(CatalogProblem::Unavailable)
	}
}

#[cfg(test)]
mod tests {
	use futures_util::StreamExt as _;
	use gpui::{AppContext as _, Focusable as _};
	use tokio_tungstenite::tungstenite::Message;

	use crate::shell::{
		agent_surface::{
			thread_registration::{self, AgentSurface, CatalogProblem, Mutation},
			wire_test_support,
		},
		tests,
	};
	use decodex_protocol::{
		AccountDto, AccountLifecycleReadinessDto, AccountObservedStateDto, AccountQuotaStateDto,
		AccountQuotaWindowDto, AccountsResult, AgentCommandResponse, AgentSnapshotResult,
		ClientFailure, ClientMessage, EntityId, EntityRevision, IdempotencyKey, NativeThreadPage,
		QueryPayload, QueryResultPayload, WireText,
	};

	fn candidate(id: &str) -> super::NativeThreadCandidate {
		super::NativeThreadCandidate {
			project: None,
			updated_at_micros: 0,
			thread_id: id.into(),
			title: id.into(),
			preview: None,
		}
	}

	#[gpui::test]
	fn thread_registration_groups_projects_by_identity_and_keeps_chats_last(
		cx: &mut gpui::TestAppContext,
	) {
		let (shell, visual) = tests::open_shell(cx);

		visual.simulate_resize(gpui::size(gpui::px(1_280.), gpui::px(900.)));

		shell.update(visual, |shell, cx| {
			shell.agent.update(cx, |s, cx| {
				s.visual_workspace_fixture(cx);
				s.open_thread_registration(None, cx);

				let panel = s.workspace.registration.as_mut().unwrap();

				panel.read_error = None;
				panel.threads = [
					("chat", 9, None),
					("older", 1, Some("a")),
					("other", 4, Some("b")),
					("recent", 6, Some("a")),
				]
				.map(|(id, t, project)| super::NativeThreadCandidate {
					updated_at_micros: t,
					project: project.map(|id| decodex_protocol::NativeThreadProject {
						id: id.into(),
						name: "Chats".into(),
					}),
					..candidate(id)
				})
				.to_vec();

				cx.notify();
			})
		});

		visual.update(crate::ui_frame::draw_frame);

		let group = visual.debug_bounds("group-by-project").unwrap();
		let search = visual.debug_bounds("registration-search").unwrap();
		let toggle = visual.debug_bounds("conversation-grouping").unwrap();

		assert!(toggle.bottom() <= search.top());
		assert!((toggle.right() - search.right()).abs() <= gpui::px(1.));

		visual.simulate_click(group.center(), Default::default());
		visual.update(crate::ui_frame::draw_frame);

		let first = visual.debug_bounds("catalog-project-recent").unwrap();
		let older = visual.debug_bounds("choose-thread-older").unwrap();
		let other = visual.debug_bounds("catalog-project-other").unwrap();
		let chats = visual.debug_bounds("catalog-chats-chat").unwrap();

		assert!(
			first.top() < older.top() && older.top() < other.top() && other.top() < chats.top()
		);
		assert!(visual.debug_bounds("catalog-project-older").is_none());

		shell.read_with(visual, |shell, cx| {
			let s = shell.agent.read(cx);
			let panel = s.workspace.registration.as_ref().unwrap();

			assert_eq!(
				panel
					.candidates(s.snapshot.as_ref(), s.workspace.catalog_grouping)
					.into_iter()
					.map(|r| r.thread_id)
					.collect::<Vec<_>>(),
				["recent", "older", "other", "chat"]
			);
		});

		let time = visual.debug_bounds("group-by-time").unwrap();

		visual.simulate_click(time.center(), Default::default());
		visual.update(crate::ui_frame::draw_frame);

		assert!(visual.debug_bounds("catalog-date-chat").is_some());
		assert!(visual.debug_bounds("catalog-project-recent").is_none());
	}

	#[gpui::test]
	fn thread_registration_recovery_actions_open_the_relevant_settings(
		cx: &mut gpui::TestAppContext,
	) {
		let (shell, visual) = tests::open_shell(cx);

		visual.simulate_resize(gpui::size(gpui::px(1_440.), gpui::px(920.)));

		for (error, selector, destination) in [
			(
				super::CatalogProblem::NoAccounts,
				"registration-open-accounts",
				super::Destination::Accounts,
			),
			(
				super::CatalogProblem::Service(super::ClientFailure::ProtocolDisconnected),
				"registration-open-diagnostics",
				super::Destination::Health,
			),
		] {
			shell.update(visual, |shell, cx| {
				shell.agent.update(cx, |s, cx| {
					s.visual_workspace_fixture(cx);
					s.open_thread_registration(None, cx);

					s.workspace.registration.as_mut().unwrap().read_error = Some(error);

					cx.notify();
				})
			});

			visual.update(crate::ui_frame::draw_current_frame);
			visual.executor().advance_clock(std::time::Duration::from_millis(250));
			visual.update(crate::ui_frame::draw_frame);

			let action = visual.debug_bounds(selector).expect("recovery action");

			visual.simulate_click(action.center(), Default::default());
			shell.read_with(visual, |shell, _| {
				assert_eq!(shell.settings_selected, destination);
				assert!(shell.settings_open());
			});
		}
	}

	#[gpui::test]
	fn thread_registration_empty_workspace_keeps_archive_and_current_conversation(
		cx: &mut gpui::TestAppContext,
	) {
		let (shell, visual) = tests::open_shell(cx);

		visual.simulate_resize(gpui::size(gpui::px(1_440.), gpui::px(920.)));
		shell.update(visual, |shell, cx| {
			shell.agent.update(cx, |s, cx| {
				s.visual_workspace_fixture(cx);
				s.visual_workspace_page("empty", cx);
				cx.notify();
			})
		});
		visual.update(crate::ui_frame::draw_frame);

		let catalog = visual.debug_bounds("codex-conversations").unwrap();
		let archive = visual.debug_bounds("archive-browser").unwrap();

		assert!(catalog.bottom() <= archive.top());

		visual.simulate_click(
			gpui::point(catalog.left() + gpui::px(12.), catalog.center().y),
			Default::default(),
		);
		visual.update(crate::ui_frame::draw_frame);
		visual.executor().advance_clock(std::time::Duration::from_millis(250));
		visual.update(crate::ui_frame::draw_frame);

		assert!(visual.debug_bounds("workspace-overlay-close").is_none());

		let panel = visual.debug_bounds("workspace-overlay-panel").unwrap();

		assert!(visual.debug_bounds("registration-candidates").is_some());

		shell.read_with(visual, |shell, cx| {
			assert_eq!(
				shell.agent.read(cx).navigation_location(),
				crate::shell::agent_surface::AgentLocation::Root
			)
		});
		visual.simulate_click(
			gpui::point(panel.left() - gpui::px(6.), panel.center().y),
			Default::default(),
		);
		visual.update(crate::ui_frame::draw_frame);

		assert!(visual.debug_bounds("workspace-overlay-close").is_none());
		assert!(visual.debug_bounds("archive-browser").is_some());
	}

	fn open_registration_catalog(
		cx: &mut gpui::TestAppContext,
	) -> (gpui::Entity<crate::shell::Shell>, &mut gpui::VisualTestContext) {
		let (shell, visual) = tests::open_shell(cx);

		visual.simulate_resize(gpui::size(gpui::px(1_280.), gpui::px(920.)));

		shell.update(visual, |shell, cx| {
			shell.agent.update(cx, |s, cx| {
				s.visual_workspace_fixture(cx);

				s.workspace.graph_visible = false;
				s.snapshot.as_mut().unwrap().work_items[0].codex_thread_id =
					Some("already-in-decodex".into());

				cx.notify();
			})
		});

		visual.run_until_parked();
		visual.update(crate::ui_frame::draw_frame);

		let catalog = visual.debug_bounds("codex-conversations").unwrap();

		visual.simulate_click(catalog.center(), Default::default());

		shell.update(visual, |shell, cx| {
			shell.agent.update(cx, |s, cx| {
				let panel = s.workspace.registration.as_mut().unwrap();
				let noon = 1_790_000_000_000_000;

				panel.threads = [
					("already-in-decodex", noon),
					("release-handoff", noon - 86_400_000_000),
					("same-day", noon - 86_400_000_001),
					("first-visible", noon),
				]
				.map(|(id, updated_at_micros)| super::NativeThreadCandidate {
					updated_at_micros,
					..candidate(id)
				})
				.to_vec();
				panel.read_error = None;

				cx.notify();
			})
		});

		visual.run_until_parked();
		visual.update(crate::ui_frame::draw_frame);

		(shell, visual)
	}

	fn assert_catalog_keyboard_navigation(
		shell: &gpui::Entity<crate::shell::Shell>,
		visual: &mut gpui::VisualTestContext,
	) {
		assert!(visual.debug_bounds("choose-thread-already-in-decodex").is_none());

		let field = visual.debug_bounds("registration-search").unwrap();
		let row = visual.debug_bounds("choose-thread-first-visible").unwrap();
		let first_date = visual.debug_bounds("catalog-date-first-visible").unwrap();
		let next_date = visual.debug_bounds("catalog-date-release-handoff").unwrap();

		assert_eq!(row.left(), field.left());
		assert!((row.right() - field.right()).abs() <= gpui::px(1.));
		assert!(first_date.bottom() <= row.top() && row.bottom() <= next_date.top());
		assert!(visual.debug_bounds("catalog-date-same-day").is_none());
		assert!(visual.debug_bounds("adopt-thread-first-visible").is_some());

		shell.read_with(visual, |shell, cx| {
			let panel = shell.agent.read(cx).workspace.registration.as_ref().unwrap();

			assert_eq!(panel.selected.as_ref().unwrap().thread_id, "first-visible");
			assert!(matches!(panel.mutation, Mutation::Idle));
		});
		visual.update(|window, cx| {
			let panel = shell.read(cx).agent.read(cx).workspace.registration.as_ref().unwrap();

			window.focus(&panel.search.focus_handle(cx), cx);
		});

		for (key, id) in [("down", "release-handoff"), ("up", "first-visible")] {
			visual.simulate_keystrokes(key);

			shell.read_with(visual, |shell, cx| {
				let panel = shell.agent.read(cx).workspace.registration.as_ref().unwrap();

				assert_eq!(panel.selected.as_ref().unwrap().thread_id, id);
				assert!(matches!(panel.mutation, Mutation::Idle));
			});
		}
	}

	#[gpui::test]
	fn thread_registration_selection_and_dismissal_preserve_conversation_history(
		cx: &mut gpui::TestAppContext,
	) {
		let (shell, visual) = open_registration_catalog(cx);

		assert_catalog_keyboard_navigation(&shell, visual);

		let list_bounds = visual.debug_bounds("workspace-overlay-panel").unwrap();
		let conversation = visual
			.debug_bounds("choose-thread-release-handoff")
			.expect("conversation in the catalog");
		let first = visual.debug_bounds("choose-thread-first-visible").unwrap();

		for (row, expected) in [
			(conversation, "release-handoff"),
			(first, "first-visible"),
			(conversation, "release-handoff"),
		] {
			visual.simulate_mouse_move(row.center(), None, Default::default());

			shell.read_with(visual, |shell, cx| {
				let panel = shell.agent.read(cx).workspace.registration.as_ref().unwrap();

				assert_eq!(panel.selected.as_ref().unwrap().thread_id, expected);
			});
		}

		visual.update(crate::ui_frame::draw_frame);

		assert!(
			visual.debug_bounds("adopt-thread-release-handoff").is_some(),
			"expected detail at {:?}",
			shell.read_with(visual, |shell, cx| shell.agent.read(cx).navigation_location())
		);
		assert!(visual.debug_bounds("choose-thread-release-handoff").is_some());

		shell.read_with(visual, |shell, cx| {
			let panel = shell.agent.read(cx).workspace.registration.as_ref().unwrap();

			assert_eq!(panel.selected.as_ref().unwrap().thread_id, "release-handoff");
			assert!(matches!(panel.mutation, Mutation::Idle));
		});

		assert_eq!(visual.debug_bounds("workspace-overlay-panel"), Some(list_bounds));

		let adopt = visual.debug_bounds("adopt-thread-release-handoff").unwrap();

		assert!(adopt.left() > conversation.right());

		visual.simulate_click(adopt.center(), Default::default());
		visual.update(crate::ui_frame::draw_frame);

		let other = visual.debug_bounds("choose-thread-first-visible").unwrap();

		visual.simulate_mouse_move(other.center(), None, Default::default());

		shell.read_with(visual, |shell, cx| {
			let panel = shell.agent.read(cx).workspace.registration.as_ref().unwrap();

			assert_eq!(panel.selected.as_ref().unwrap().thread_id, "release-handoff");
			assert!(matches!(panel.mutation, Mutation::Confirming(_)));
		});

		assert_eq!(visual.debug_bounds("registration-confirm").unwrap().right(), adopt.right());
		assert!(visual.debug_bounds("adopt-thread-release-handoff").is_none());

		let cancel = visual.debug_bounds("registration-cancel").unwrap();

		visual.simulate_click(cancel.center(), Default::default());
		visual.simulate_resize(gpui::size(gpui::px(700.), gpui::px(820.)));
		visual.update(crate::ui_frame::draw_frame);

		let back = visual
			.debug_bounds("registration-back")
			.expect("compact detail can return to the list");
		let narrow_bounds = visual.debug_bounds("workspace-overlay-panel").unwrap();

		assert!(visual.debug_bounds("choose-thread-release-handoff").is_none());
		assert!(visual.debug_bounds("workspace-overlay-close").is_none());

		visual.simulate_click(back.center(), Default::default());
		visual.run_until_parked();
		visual.update(crate::ui_frame::draw_frame);

		assert!(visual.debug_bounds("choose-thread-release-handoff").is_some());
		assert!(visual.debug_bounds("registration-confirm").is_none());

		let row = visual.debug_bounds("choose-thread-release-handoff").unwrap();

		visual.simulate_mouse_move(row.center(), None, Default::default());
		visual.update(crate::ui_frame::draw_frame);

		assert!(visual.debug_bounds("registration-back").is_none());
		assert_eq!(visual.debug_bounds("workspace-overlay-panel"), Some(narrow_bounds));

		visual.update(|window, cx| {
			let agent = shell.read(cx).agent.read(cx);
			let panel = agent.workspace.registration.as_ref().unwrap();

			assert!(
				panel.search.read(cx).focus_handle(cx).is_focused(window),
				"return focus to search"
			);
		});

		assert!(visual.debug_bounds("adopt-thread-release-handoff").is_none());

		visual.simulate_click(row.center(), Default::default());
		visual.update(crate::ui_frame::draw_frame);

		let quick = visual.debug_bounds("adopt-thread-release-handoff").unwrap();

		visual.simulate_click(quick.center(), Default::default());

		verify_registration_destination(shell, visual);
	}

	fn verify_registration_destination(
		shell: gpui::Entity<crate::shell::Shell>,
		visual: &mut gpui::VisualTestContext,
	) {
		visual.update(crate::ui_frame::draw_frame);

		assert!(visual.debug_bounds("registration-confirm").is_some());

		shell.read_with(visual, |shell, cx| {
			let panel = shell.agent.read(cx).workspace.registration.as_ref().unwrap();

			assert_eq!(panel.selected.as_ref().unwrap().thread_id, "release-handoff");
			assert!(matches!(panel.mutation, Mutation::Confirming(_)));
		});

		let cancel = visual.debug_bounds("registration-cancel").unwrap();

		visual.simulate_click(cancel.center(), Default::default());
		visual.update(crate::ui_frame::draw_frame);
		visual.simulate_keystrokes("escape");
		visual.run_until_parked();
		visual.update(crate::ui_frame::draw_frame);

		assert!(
			visual.debug_bounds("thread-registration").is_none(),
			"Escape must dismiss the catalog. Active overlay: {:?}",
			shell.read_with(visual, |shell, _| shell.overlay)
		);

		shell.read_with(visual, |shell, cx| {
			assert_eq!(
				shell.agent.read(cx).navigation_location(),
				crate::shell::agent_surface::AgentLocation::Root
			)
		});
	}

	#[gpui::test]
	fn thread_registration_agent_only_adopts_external_conversations(cx: &mut gpui::TestAppContext) {
		let (shell, visual) = tests::open_shell(cx);

		visual.simulate_resize(gpui::size(gpui::px(1_280.), gpui::px(920.)));

		shell.update(visual, |shell, cx| {
			shell.agent.update(cx, |s, cx| {
				s.visual_workspace_fixture(cx);

				let snapshot = s.snapshot.as_mut().unwrap();
				let template = snapshot.work_items[0].clone();

				for id in ["ordinary", "managed", "archived", "personal"] {
					let mut work = template.clone();

					work.id = id.into();
					work.codex_thread_id = Some(id.into());

					snapshot.work_items.push(work);
				}

				snapshot.work_items[0].codex_thread_id = Some("agent".into());

				snapshot.agents.push(decodex_protocol::work::Agent {
					id: "agent".into(),
					name: "Coordinator".into(),
					native_thread_id: Some("agent".into()),
					assistant: false,
					managed_conversation_ids: vec!["managed".into()],
					scheduled_wakes: Default::default(),
				});
				snapshot.agents.push(decodex_protocol::work::Agent {
					id: "personal".into(),
					name: "Personal Assistant".into(),
					native_thread_id: Some("personal".into()),
					assistant: true,
					managed_conversation_ids: vec![],
					scheduled_wakes: Default::default(),
				});

				snapshot.assistant.agent_id = Some("personal".into());

				snapshot.archived_work_ids.insert("archived".into());

				assert!(s.adopt_conversation_entry("adopt".into(), "personal", cx).is_none());
				assert!(s.adopt_conversation_entry("adopt".into(), "agent", cx).is_some());

				s.open_thread_registration(Some("agent"), cx);

				let panel = s.workspace.registration.as_mut().unwrap();

				panel.read_error = None;
				panel.threads = ["external", "ordinary", "managed", "archived", "agent"]
					.map(candidate)
					.to_vec();

				cx.notify();
			})
		});

		visual.update(crate::ui_frame::draw_current_frame);

		for selector in [
			"choose-thread-managed",
			"choose-thread-archived",
			"choose-thread-agent",
			"choose-thread-ordinary",
		] {
			assert!(visual.debug_bounds(selector).is_none(), "{selector}");
		}

		{
			let selector = "choose-thread-external";
			let row = visual.debug_bounds(selector).expect(selector);

			visual.simulate_click(row.center(), Default::default());
			visual.update(crate::ui_frame::draw_current_frame);

			assert!(visual.debug_bounds("adopt-thread-external").is_some());

			for hidden in ["registration-chats", "registration-picker", "registration-release"] {
				assert!(visual.debug_bounds(hidden).is_none(), "{hidden}");
			}
		}
		shell.update(visual, |shell, cx| {
			shell.agent.update(cx, |s, cx| {
				s.workspace.graph_expanded = true;

				s.composer.update(cx, |input, cx| input.set_content("Keep drafting", cx));

				let location = s.navigation_location();

				{
					let source = super::Source::Agent("agent".into());

					s.start_registration(source, Some(candidate("ordinary")), cx);

					s.workspace.registration.as_mut().unwrap().mutation =
						Mutation::Saved("ordinary".into());

					s.open_registered_thread(cx);

					assert!(s.workspace.registration.is_none() && s.workspace.graph_expanded);
					assert_eq!(s.navigation_location(), location);
					assert_eq!(s.composer.read(cx).content(), "Keep drafting");
				}
			})
		});
	}

	#[gpui::test]
	fn thread_registration_agent_picker_scrolls_to_the_last_choice(cx: &mut gpui::TestAppContext) {
		let (shell, visual) = tests::open_shell(cx);

		visual.simulate_resize(gpui::size(gpui::px(700.), gpui::px(560.)));

		shell.update(visual, |shell, cx| {
			shell.agent.update(cx, |s, cx| {
				s.visual_workspace_fixture(cx);

				let snapshot = s.snapshot.as_mut().unwrap();

				for index in 0..60 {
					snapshot.agents.push(decodex_protocol::work::Agent {
						id: format!("agent-{index}"),
						name: format!("Work coordinator {index}"),
						assistant: false,
						native_thread_id: None,
						managed_conversation_ids: vec![],
						scheduled_wakes: Default::default(),
					});
				}

				s.open_thread_registration(None, cx);

				let panel = s.workspace.registration.as_mut().unwrap();
				let mut long = candidate("first");

				long.title = "1. A paragraph from the conversation.2. A second…".into();
				long.preview = Some(
					"1\\. A paragraph from the conversation.\\\n2\\. A second paragraph.\n\n"
						.repeat(50),
				);
				panel.threads = vec![long.clone(), candidate("second")];
				panel.read_error = None;

				s.select_registration(Some(long), cx);
			})
		});

		visual.update(crate::ui_frame::draw_frame);
		visual.executor().advance_clock(std::time::Duration::from_millis(250));
		visual.update(crate::ui_frame::draw_frame);

		let expand = visual.debug_bounds("adopt-thread-first").unwrap();
		let pane = visual.debug_bounds("registration-actions").unwrap();
		let text = visual.debug_bounds("registration-preview").unwrap();
		let title = visual.debug_bounds("catalog-preview-title").expect("excerpt-based title");

		assert!(pane.contains(&title.center()) && title.bottom() <= text.top());
		assert!(pane.bottom() <= expand.top());
		assert!(text.bottom() > expand.top());

		visual.simulate_event(gpui::ScrollEvent {
			position: pane.center(),
			delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-600.))),
			..Default::default()
		});
		visual.update(crate::ui_frame::draw_frame);

		assert!(visual.debug_bounds("registration-preview").unwrap().top() < text.top());
		assert_eq!(visual.debug_bounds("adopt-thread-first").unwrap(), expand);

		visual.simulate_click(expand.center(), Default::default());
		visual.update(crate::ui_frame::draw_frame);
		visual.executor().advance_clock(std::time::Duration::from_millis(250));
		visual.update(crate::ui_frame::draw_frame);

		let viewport = visual.debug_bounds("registration-picker").unwrap();
		let last = "registration-assign-agent-59";

		assert!(visual.debug_bounds(last).is_none_or(|b| !viewport.contains(&b.center())));

		visual.simulate_event(gpui::ScrollEvent {
			position: viewport.center(),
			delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-6_000.))),
			..Default::default()
		});
		visual.update(crate::ui_frame::draw_frame);

		let choice = visual.debug_bounds(last).expect("last Agent reachable by scrolling");

		assert!(viewport.contains(&choice.center()));

		visual.simulate_click(choice.center(), Default::default());

		shell.update(visual, |shell, cx| {
			shell.agent.update(cx, |s, cx| {
				assert!(
					matches!(
						s.workspace.registration.as_ref().unwrap().mutation,
						Mutation::Confirming(super::ThreadRegistration::Assign { ref agent_id }) if agent_id == "agent-59"
					),
					"selecting an agent only requests confirmation"
				);

				s.select_registration(Some(candidate("second")), cx);
				s.confirm_adoption("first", cx);

				let panel = s.workspace.registration.as_ref().unwrap();

				assert!(
					matches!(panel.mutation, Mutation::Idle),
					"changing conversations discards the previous picker and its actions"
				);
			})
		});
	}

	#[gpui::test]
	fn thread_registration_opens_the_existing_local_identity_after_receipt(
		cx: &mut gpui::TestAppContext,
	) {
		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, cx| {
			s.visual_workspace_fixture(cx);
			s.open_page("agent", cx);
			s.start_registration(
				super::Source::Codex,
				Some(decodex_protocol::NativeThreadCandidate {
					project: None,
					updated_at_micros: 0,
					thread_id: "native-existing".into(),
					title: "Existing conversation".into(),
					preview: None,
				}),
				cx,
			);

			let key = IdempotencyKey::new("adopt").unwrap();

			s.workspace.registration.as_mut().unwrap().mutation = Mutation::Saving(key.clone());

			s.finish_thread_registration(
				&key,
				&Ok(AgentCommandResponse::Accepted {
					work_id: EntityId::new("native-existing").unwrap(),
				}),
			);
			s.open_registered_thread(cx);

			assert_eq!(s.selected.as_deref(), Some("agent"));

			let mut snapshot = s.snapshot.clone().unwrap();
			let mut local = snapshot.work_items[0].clone();

			local.id = "conversation-existing".into();
			local.codex_thread_id = Some("native-existing".into());

			snapshot.work_items.push(local);
			s.apply_refreshed_snapshot(Ok(AgentSnapshotResult::Available(snapshot)), cx);

			assert!(s.workspace.registration.is_none());
			assert_eq!(s.selected.as_deref(), Some("conversation-existing"));
			assert_eq!(s.composer_manager.as_deref(), Some("conversation-existing"));
		});
	}

	#[tokio::test]
	async fn thread_registration_catalog_checks_accounts_only_after_an_unavailable_reply() {
		let empty = NativeThreadPage { threads: vec![], next_cursor: None };
		let quota = |duration_minutes| AccountQuotaWindowDto {
			duration_minutes,
			observed_at_unix_micros: None,
			result: AccountQuotaStateDto::Unknown,
		};
		let account = AccountDto {
			account_id: EntityId::new("10000000-0000-4000-8000-000000000001").unwrap(),
			alias: WireText::new("Primary").unwrap(),
			enabled: true,
			account_revision: EntityRevision(1),
			observed_state: AccountObservedStateDto::Unknown,
			lifecycle_readiness: AccountLifecycleReadinessDto::CredentialAbsent,
			credential_binding: None,
			unsettled_operation: None,
			credits: None,
			five_hour_quota: quota(300),
			seven_day_quota: quota(10_080),
		};

		for (page, accounts, expected) in [
			(Some(empty.clone()), None, Ok(empty)),
			(
				None,
				Some(AccountsResult::Available { accounts: vec![], routing: None }),
				Err(CatalogProblem::NoAccounts),
			),
			(
				None,
				Some(AccountsResult::Available { accounts: vec![account], routing: None }),
				Err(CatalogProblem::Unavailable),
			),
			(None, Some(AccountsResult::Unavailable), Err(CatalogProblem::Unavailable)),
		] {
			let (_home, profile, server) = wire_test_support::fixture(|listener| async move {
				let mut replies = vec![(
					QueryPayload::ListNativeThreads { cursor: None, search: None },
					QueryResultPayload::NativeThreads(page),
				)];

				if let Some(accounts) = accounts {
					replies
						.push((QueryPayload::ListAccounts, QueryResultPayload::Accounts(accounts)));
				}

				for (payload, reply) in replies {
					let mut socket = wire_test_support::accept(&listener).await;
					let Message::Text(raw) = socket.next().await.unwrap().unwrap() else {
						panic!("text query")
					};
					let ClientMessage::Query(query) = serde_json::from_str(&raw).unwrap() else {
						panic!("catalog query")
					};

					assert_eq!(query.payload, payload);

					wire_test_support::answer_query(&mut socket, query.query_id, reply).await;
				}
			});

			assert_eq!(thread_registration::load_catalog(profile, None, None).await, expected);

			server.join().unwrap();
		}

		let (_home, profile, stopped) = wire_test_support::fixture(|_| async {});

		stopped.join().unwrap();

		let error = thread_registration::load_catalog(profile, None, None).await.unwrap_err();

		assert_eq!(error, CatalogProblem::Service(ClientFailure::ProtocolDisconnected));
		assert_eq!(error.destination(), Some(super::Destination::Health));
	}
}
