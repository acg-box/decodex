//! Presentation state for a single local service. Keep navigation independent of command
//! completion.
mod delivery;

pub(crate) use delivery::{Confirmation, PendingInput, preview};

use std::{
	collections::{HashMap, HashSet},
	rc::Rc,
	sync::mpsc::TryRecvError,
	thread::Builder,
};

use nsh_core::{
	element::desktop::WindowRef,
	prelude::{self, Owner, Signal, Stored},
};
use tokio::sync::oneshot::{self, Receiver};

use crate::{
	composer::{self, voice},
	drafts::{self, Loaded},
	menu,
	requests::{self, Timers},
	service::{self, Event, Service, SnapshotFailure, WorkspaceIssue},
	settings, startup,
	tabs::{self, SideChatSource},
	timeline::{self, Bookmark},
	work::{self, Delivery, reply::Target},
	workspace,
};
use decodex_protocol::{
	AgentActionDto, AgentDispatchStateDto, AgentHistoryResult, AgentLiveMessageDto,
	AgentRequestResult, AgentSnapshotDto, AgentTimelinePage, ClientProfile, DesktopMessageState,
	EntityId, IdempotencyKey, MAX_HISTORY_INLINE_BYTES, work::WorkFeedback,
};

type ConnectionResult = Result<(Service, ClientProfile, Loaded), String>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Section {
	Chat,
	Work,
	Projects,
	Automations,
	Settings,
	Accounts,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum ChatAlert {
	Error(String),
	SendPaused,
	Confirmed { message: &'static str, at: std::time::Instant },
}

pub(crate) enum ActionResult {
	Accepted(String),
	Rejected,
	Unknown,
}

enum Completion {
	Tracked(Option<u64>, Box<dyn FnOnce(ActionResult)>),
	Sent { from: Location, input: Rc<PendingInput> },
	Open(Origin),
	SideChat(Origin, Box<SideChatSource>, String),
	Register(Origin),
	Remove { work: String, thread: Option<String>, parent: Option<String>, permanent: bool },
	AddedProject(Origin),
	Refresh(Option<u64>),
}

// Only identities reach the sidebar. The contents stay in the original draft stores.
#[derive(Clone, Default, Eq, PartialEq)]
pub(crate) struct Parked {
	pub new_chats: HashSet<Option<String>>,
	pub chats: HashSet<String>,
}
impl Parked {
	pub(crate) fn add(&mut self, work: &Option<String>, project: &Option<String>) {
		if let Some(id) = work {
			self.chats.insert(id.clone());
		} else {
			self.new_chats.insert(project.clone());
		}
	}
}

#[derive(Clone, Copy)]
pub(crate) struct Client {
	owner: Owner,
	// Mounted readers must observe first connection and release their source on disconnect.
	pub profile: Signal<Option<ClientProfile>>,
	pub snapshot: Signal<Option<Rc<AgentSnapshotDto>>>,
	pub selected: Signal<Option<String>>,
	pub project: Signal<Option<String>>,
	pub section: Signal<Section>,
	pub surface: Signal<Section>,
	pub search: Signal<bool>,
	pub search_query: Signal<String>,
	pub browser: crate::sidebar::BrowserState,
	pub delivery: Stored<Option<Delivery>>,
	pub collapsed: Signal<bool>,
	pub compact: Signal<bool>,
	pub work_detail: Signal<Option<String>>,
	pub task_reply: Signal<Option<Target>>,
	pub work_draft: Signal<Option<crate::work::keep::Draft>>,
	pub feedback_draft: Signal<Option<WorkFeedback>>,
	pub draft: Signal<String>,
	pub parked: Signal<Parked>,
	pub pending: Signal<Option<Rc<PendingInput>>>,
	posted: Signal<Option<Rc<PendingInput>>>,
	pub checking: Signal<HashSet<IdempotencyKey>>,
	pub confirmed_input: Signal<Option<Confirmation>>,
	pub composer: composer::State,
	pub conversation_settings: crate::tabs::ConversationSettings,
	pub native: crate::work::transcript::Inputs,
	pub book: crate::drafts::Book,
	pub prompt: crate::prompt::State,
	pub history: Signal<Option<Rc<AgentHistoryResult>>>,
	pub timeline_mode: Signal<crate::timeline::Mode>,
	pub reading_view: Signal<u64>,
	pub bookmarks: Stored<HashMap<String, Bookmark>>,
	pub timeline: Signal<Rc<Vec<AgentTimelinePage>>>,
	pub live: Signal<Rc<Vec<AgentLiveMessageDto>>>,
	pub request: Signal<Option<(i64, Rc<AgentRequestResult>)>>,
	pub confirmed_request: Signal<Option<(i64, &'static str)>>,
	pub question_timers: Stored<Timers>,
	pub busy: Signal<bool>,
	pub connection_error: Signal<Option<String>>,
	pub workspace_issue: Signal<Option<WorkspaceIssue>>,
	pub workspace_alert: Signal<Option<(String, String)>>,
	pub chat_alert: Signal<Option<ChatAlert>>,
	pub connected: Signal<bool>,
	pub connecting: Signal<bool>,
	pub visible: Signal<bool>,
	pub window: Stored<Option<WindowRef>>,
	#[cfg(feature = "desktop-benchmark")]
	pub benchmark_list: Stored<Option<nsh_core::prelude::ElementRef>>,
	pub can_back: Signal<bool>,
	pub can_forward: Signal<bool>,
	navigation: Stored<Navigation>,
	service: Stored<Option<Rc<Service>>>,
	receipts: Stored<HashMap<String, Completion>>,
	awaiting: Stored<Option<i64>>,
}
impl Client {
	pub fn new() -> Self {
		Self {
			owner: Owner::current(),
			profile: prelude::signal(None),
			native: crate::work::transcript::Inputs::new(),
			book: crate::drafts::Book::new(),
			prompt: crate::prompt::State::new(),
			snapshot: prelude::signal(None),
			selected: prelude::signal(None),
			project: prelude::signal(None),
			section: prelude::signal(Section::Chat),
			surface: prelude::signal(Section::Chat),
			browser: crate::sidebar::BrowserState::new(),
			delivery: prelude::stored(None),
			search: prelude::signal(false),
			search_query: prelude::signal(String::new()),
			collapsed: prelude::signal(
				settings::preference("SidebarCollapsed", None).as_deref() == Some("true"),
			),
			compact: prelude::signal(false),
			work_detail: prelude::signal(None),
			task_reply: prelude::signal(None),
			work_draft: prelude::signal(None),
			feedback_draft: prelude::signal(None),
			draft: prelude::signal(String::new()),
			parked: prelude::signal(Parked::default()),
			pending: prelude::signal(None),
			posted: prelude::signal(None),
			checking: prelude::signal(HashSet::new()),
			confirmed_input: prelude::signal(None),
			composer: composer::State::new(),
			conversation_settings: crate::tabs::ConversationSettings::new(),
			history: prelude::signal(None),
			timeline: prelude::signal(Rc::default()),
			timeline_mode: prelude::signal(crate::timeline::Mode::Native),
			reading_view: prelude::signal(0),
			bookmarks: prelude::stored(HashMap::new()),
			live: prelude::signal(Rc::default()),
			request: prelude::signal(None),
			confirmed_request: prelude::signal(None),
			question_timers: prelude::stored(Default::default()),
			busy: prelude::signal(false),
			connected: prelude::signal(false),
			connecting: prelude::signal(false),
			connection_error: prelude::signal(None),
			workspace_issue: prelude::signal(None),
			workspace_alert: prelude::signal(None),
			chat_alert: prelude::signal(None),
			window: prelude::stored(None),
			#[cfg(feature = "desktop-benchmark")]
			benchmark_list: prelude::stored(None),
			visible: prelude::signal(true),
			can_back: prelude::signal(false),
			can_forward: prelude::signal(false),
			navigation: prelude::stored(Navigation::default()),
			service: prelude::stored(None),
			receipts: prelude::stored(HashMap::new()),
			awaiting: prelude::stored(None),
		}
	}

	pub fn show_workspace(self) {
		self.visible.set(true);

		if let Some(window) = self.window.get() {
			window.show();
			window.focus();
		}
	}

	pub fn connect(self, install: bool) {
		if self.connecting.get_untracked() || self.connected.get_untracked() {
			return;
		}

		// The live poller already retries service failures. A manual retry only
		// wakes it up. Do not create a second worker or replay a pending turn.
		if let Some(service) = self.service.get() {
			service.refresh();

			return;
		}

		self.connecting.set(true);
		self.connection_error.set(None);
		self.workspace_issue.set(None);

		let (tx, rx) = oneshot::channel();
		let result = Builder::new().name("decodex-startup".into()).spawn(move || {
			let connect = || {
				if install {
					startup::install_codex()?;
				}

				let connection = startup::connect()?;
				let service =
					Service::start(connection.profile.clone()).map_err(|e| e.to_string())?;
				let drafts = drafts::open(&connection.profile);

				Ok::<_, String>((service, connection.profile, drafts))
			};
			let _ = tx.send(connect());
		});

		if let Err(err) = result {
			self.connection_error.set(Some(err.to_string()));
			self.connecting.set(false);

			return;
		}

		self.observe_connection(rx);
	}

	fn observe_connection(self, rx: Receiver<ConnectionResult>) {
		// Retry can come from a transient alert, tab or menu. Removing that
		// control must not cancel startup or the service notification loop.
		self.owner.run(|| drop(prelude::spawn(self.follow_service(rx))));
	}

	async fn follow_service(self, rx: Receiver<ConnectionResult>) {
		let result = rx.await.unwrap_or_else(|_| Err("The local service could not start.".into()));

		self.connecting.set(false);

		let (service, profile, drafts) = match result {
			Ok(value) => value,
			Err(err) => {
				self.connection_error.set(Some(err));

				return;
			},
		};
		let service = Rc::new(service);
		let updates = service.updates();

		self.service.replace(Some(service.clone()));

		prelude::batch(|| {
			self.profile.set(Some(profile.clone()));
			self.book.attach(self, drafts);
			self.connected.set(true);
		});
		menu::connected(Some(profile));

		service.select(self.selected.get_untracked().as_deref());

		loop {
			updates.notified().await;

			let closed = prelude::batch(|| {
				loop {
					match service.try_recv() {
						Ok(event) => self.receive(event),
						Err(TryRecvError::Empty) => return false,
						Err(TryRecvError::Disconnected) => return true,
					}
				}
			});

			if closed {
				break;
			}
		}

		self.service.replace(None);
		self.checking.set(HashSet::new());
		self.confirmed_input.set(None);
		self.lost_deliveries();

		prelude::batch(|| {
			self.profile.set(None);
			self.connected.set(false);
			self.workspace_issue.set(None);
		});
		menu::connected(None);

		let abandoned = self.receipts.with(std::mem::take);

		for (_, completion) in abandoned {
			if let Completion::Tracked(_, done) = completion {
				done(ActionResult::Unknown);
			}
		}

		self.navigation.with(|nav| nav.registration = None);

		self.posted.set(None);
		self.busy.set(false);
		self.pending.set(None);
		self.connection_error.set(Some("The service stopped. Check conversation history before sending a pending message again.".into()));
	}

	pub(crate) fn restore_chat(
		self,
		work: Option<String>,
		project: Option<String>,
		text: String,
		draft: composer::Draft,
	) {
		let location = Location { work: work.clone(), project: project.clone() };

		if location == self.location() {
			if self.draft.get_untracked().is_empty()
				&& self.composer.current() == composer::Draft::default()
			{
				self.draft.set(text);
				self.composer.restore(draft);
			}
		} else if !self.navigation.with(|n| n.drafts.contains_key(&location)) {
			if !text.is_empty() {
				self.navigation.with(|n| n.drafts.insert(location, text));
			}

			self.composer.restore_parked(work, project, draft);
		}
	}

	// Inactive editors are stored outside the reactive tree. Publish only their
	// locations when they change, never the contents of private drafts.
	pub(crate) fn refresh_parked(self) {
		let mut parked = Parked::default();

		self.navigation.with(|nav| {
			for (location, draft) in &nav.drafts {
				if !draft.trim().is_empty() {
					parked.add(&location.work, &location.project);
				}
			}
		});
		self.composer.add_parked(&mut parked);

		if self.parked.with_untracked(|shown| shown != &parked) {
			self.parked.set(parked);
		}
	}

	fn location(self) -> Location {
		Location { work: self.selected.get_untracked(), project: self.project.get_untracked() }
	}

	fn origin(self) -> Origin {
		Origin {
			revision: self.navigation.with(|n| n.revision),
			section: self.section.get_untracked(),
		}
	}

	pub fn open(self, id: String) {
		let to = self.snapshot.with_untracked(|s| Location::chat(id, s.as_deref()));

		self.navigate(to, true);
	}

	/// Use the same content boundary as Send. A folder or a model choice can belong
	/// to an empty editor, whereas a pending import belongs to the user's draft.
	pub(crate) fn draft_is_empty(self) -> bool {
		self.draft.with(|draft| draft.trim().is_empty())
			&& !self.composer.has_attachments_or_references()
			&& !self.composer.importing()
	}

	pub(crate) fn discuss_work(self, owner: &str, title: &str) {
		self.open(owner.to_owned());

		if self.draft_is_empty() && !self.composer.is_composing() {
			self.quote_reply(title);
		} else {
			self.composer.focus();
		}
	}

	/// A new draft inherits a project, never the Assistant's personal authority.
	pub fn new_chat_here(self) {
		let project = self.selected.get_untracked().map_or_else(
			|| self.project.get_untracked(),
			|id| {
				self.snapshot.with_untracked(|s| {
					if s.as_ref().is_some_and(|s| s.assistant.is_conversation(&id)) {
						None
					} else {
						Location::chat(id, s.as_deref()).project
					}
				})
			},
		);

		self.new_chat(project);
	}

	pub fn new_chat(self, project: Option<String>) {
		self.navigate(Location { work: None, project }, true);
		self.composer.focus();
	}

	pub fn back_available(self) -> bool {
		self.section.get() != Section::Chat || self.browser.reading() || self.can_back.get()
	}

	pub fn travel(self, forward: bool) {
		// Settings and other destinations sit over the current conversation.
		if !forward && matches!(self.section.get_untracked(), Section::Accounts | Section::Settings)
		{
			workspace::close_settings(self);

			return;
		}
		if !forward && self.section.get_untracked() != Section::Chat {
			self.section.set(Section::Chat);
			self.search.set(false);

			return;
		}
		if !forward && self.browser.dismiss_archive() {
			return;
		}

		let here = self.location();
		let to = self.navigation.with(|nav| {
			if forward {
				let to = nav.forward.pop()?;

				nav.back.push(here);

				Some(to)
			} else {
				let to = nav.back.pop()?;

				nav.forward.push(here);

				Some(to)
			}
		});

		if let Some(to) = to {
			self.navigate(to, false)
		}
	}

	fn navigate(self, to: Location, push: bool) {
		self.browser.dismiss_archive();
		self.section.set(Section::Chat);
		self.search.set(false);
		self.select_location(to, push, false);
	}

	fn select_location(self, to: Location, push: bool, follow: bool) {
		self.navigation.with(|nav| {
			nav.revision = nav.revision.wrapping_add(1);
			nav.registration = None;

			if let Some(id) = &to.work
				&& nav.ready.as_ref().is_some_and(|s| s.assistant.is_conversation(id))
			{
				nav.personal = Some(id.clone());
			}
		});

		let from = self.location();

		if from == to {
			return;
		}

		voice::cancel_dictation(self);

		let draft = self.navigation.with(|nav| {
			if push {
				nav.forward.clear();
				nav.back.push(from.clone());
			}

			self.can_forward.set(!nav.forward.is_empty());
			self.can_back.set(!nav.back.is_empty());

			let draft = self.draft.get_untracked();

			if follow {
				return draft;
			}
			if !draft.is_empty() {
				nav.drafts.insert(from, draft);
			}

			nav.drafts.remove(&to).unwrap_or_default()
		});

		prelude::batch(|| {
			self.posted.set(None);
			self.clear_view();

			if follow {
				self.composer.bind_new_chat(to.work.clone(), to.project.clone());
			} else {
				self.composer.select(to.work.clone(), to.project.clone());
			}

			self.refresh_parked();
			self.draft.set(draft);
			self.project.set(to.project.clone());

			work::reset_inspector();

			self.selected.set(to.work.clone());
			self.pending.set(self.receipts.with(|entries| {
				entries.values().find_map(|c| match c {
					Completion::Sent { from, input } if from == &to => Some(input.clone()),
					_ => None,
				})
			}));
		});

		if let Some(service) = self.service.get() {
			service.select(to.work.as_deref());
		}
	}

	fn retire(self, unavailable: impl Fn(&Location) -> bool, parent: Option<Location>) {
		let here = self.location();
		let to = if unavailable(&here) { parent.unwrap_or_default() } else { here.clone() };
		let (back, forward) = self.navigation.with(|nav| {
			for stack in [&mut nav.back, &mut nav.forward] {
				stack.retain(|entry| !unavailable(entry));
				stack.dedup();

				if stack.last() == Some(&to) {
					stack.pop();
				}
			}

			(!nav.back.is_empty(), !nav.forward.is_empty())
		});

		self.can_back.set(back);
		self.can_forward.set(forward);

		if here != to {
			self.select_location(to, false, false);
		}
	}

	pub(crate) fn bound_draft(self, work: &str, thread: &str) -> bool {
		self.navigation.with(|nav| nav.draft_threads.get(work).is_some_and(|t| t == thread))
	}

	fn removed(
		self,
		work: String,
		thread: Option<String>,
		parent: Option<String>,
		permanent: bool,
	) {
		// The service can publish a removal before the receipt, or bind
		// this owner to another thread while the request is in flight.
		let changed = self.navigation.with(|nav| {
			if let Some(item) =
				nav.ready.as_ref().and_then(|s| s.work_items.iter().find(|w| w.id == work))
			{
				return item.codex_thread_id != thread;
			}

			nav.draft_threads.get(&work).is_some_and(|t| Some(t) != thread.as_ref())
		});

		if changed {
			return;
		}

		let target = self.snapshot.with_untracked(|s| {
			let snapshot = s.as_ref()?;
			let id = parent?;

			(snapshot.work_items.iter().any(|w| w.id == id)
				&& !snapshot.archived_work_ids.contains(&id))
			.then(|| Location::chat(id, Some(snapshot)))
		});
		let personal = !permanent
			&& self.selected.get_untracked().as_ref() == Some(&work)
			&& self
				.snapshot
				.with_untracked(|s| s.as_ref().is_some_and(|s| s.assistant.is_conversation(&work)));

		// Navigation parks the editor that it leaves. Forget it only afterwards.
		self.retire(|entry| entry.work.as_ref() == Some(&work), target);

		if personal && self.service.get().is_some() && self.chat_view().is_some() {
			self.new_assistant_chat();
		}
		if permanent {
			self.navigation.with(|nav| {
				nav.draft_threads.remove(&work);
				nav.drafts.retain(|loc, _| loc.work.as_ref() != Some(&work));
			});
			self.detach(&work, false);
			self.composer.forget_references(&work);
			self.refresh_parked();
			self.native.forget(&work);
			self.book.forget(self, work, thread);
		}
	}

	fn resolve_registration(self) {
		let origin = self.origin();
		let target = self.navigation.with(|nav| {
			let (source, thread) = nav.registration.as_ref()?;

			if *source != origin {
				nav.registration = None;

				return None;
			}

			let snapshot = nav.ready.as_ref()?;
			let work = snapshot.work_items.iter().find(|item| {
				item.codex_thread_id.as_deref() == Some(thread.as_str())
					&& !snapshot.archived_work_ids.contains(&item.id)
			})?;

			Some(work.id.clone())
		});

		if let Some(id) = target {
			self.open(id);
		}
	}

	fn detach_rebound_drafts(self, snapshot: &AgentSnapshotDto, same_runtime: bool) {
		let current = self.selected.get_untracked();
		let changed = self.navigation.with(|nav| {
			let mut changed = Vec::new();

			for item in &snapshot.work_items {
				let previous = nav.draft_threads.get(&item.id);

				if previous == item.codex_thread_id.as_ref() {
					continue;
				}

				if let Some(previous) = previous {
					let renewed = same_runtime
						&& drafts::continuation(
							snapshot,
							&item.id,
							previous,
							item.codex_thread_id.as_deref(),
						);

					if !renewed {
						nav.drafts.retain(|location, _| location.work.as_ref() != Some(&item.id));
					}

					changed.push((&item.id, renewed));
				}
				if let Some(thread) = &item.codex_thread_id {
					nav.draft_threads.insert(item.id.clone(), thread.clone());
				} else {
					nav.draft_threads.remove(&item.id);
				}
			}

			changed
		});

		if changed.is_empty() {
			return;
		}

		for (id, renewed) in changed {
			self.detach(id, renewed);

			if current.as_ref() == Some(id) {
				self.pending.set(None);

				if !renewed {
					voice::cancel_dictation(self);

					self.draft.set(String::new());
				}
			}
		}

		self.refresh_parked();
	}

	// Receipts from a retired thread must never clear the new editor, even for identical text.
	fn detach(self, id: &str, keep_draft: bool) {
		self.composer.detach(id, keep_draft);

		self.receipts.with(|receipts| {
			for completion in receipts.values_mut() {
				if matches!(completion, Completion::Sent { from, .. } if from.work.as_deref() == Some(id))
				{
					*completion = Completion::Refresh(None);
				}
			}
		});
	}

	fn update_snapshot(self, snapshot: Rc<AgentSnapshotDto>) {
		if snapshot.connection_initializing {
			self.snapshot.set(Some(snapshot));

			return;
		}

		let selected = self.selected.get_untracked();
		let previous = self.navigation.with(|nav| nav.ready.clone());
		let same_runtime =
			previous.as_ref().is_some_and(|old| old.runtime_source == snapshot.runtime_source);

		if let Some(old) = &previous {
			self.update_selected_thread(old, &snapshot, selected.as_deref(), same_runtime);
		}

		if snapshot.work_items.iter().any(|w| {
			Some(&w.id) == selected.as_ref() && w.dispatch_state == AgentDispatchStateDto::Unknown
		}) {
			self.posted.set(None);
		}

		// A request may end while the same turn is still running. Drop its details
		// and ignore any late read so the transcript and graph follow the live inbox.
		if let Some(event) = self.awaiting.get()
			&& !snapshot
				.pending_events
				.iter()
				.any(|e| e.id == event && Some(&e.work_item_id) == selected.as_ref())
		{
			self.awaiting.replace(None);
			self.request.set(None);
		}

		self.detach_rebound_drafts(&snapshot, same_runtime);

		// Only a previously visible conversation can disappear. New work may be
		// accepted while an older snapshot is already on the way to this window.
		let visible: HashSet<_> = snapshot
			.work_items
			.iter()
			.filter(|w| !snapshot.archived_work_ids.contains(&w.id))
			.map(|w| &w.id)
			.collect();
		let personal = |id: &String| visible.contains(id) && snapshot.assistant.is_conversation(id);

		self.navigation.with(|nav| {
			if !same_runtime || nav.personal.as_ref().is_some_and(|id| !personal(id)) {
				nav.personal = None;
			}
			// A newly created Assistant can open before its first snapshot.
			if (same_runtime || previous.is_none()) && selected.as_ref().is_some_and(personal) {
				nav.personal.clone_from(&selected);
			}

			nav.ready = Some(snapshot.clone());
		});

		self.snapshot.set(Some(snapshot.clone()));
		self.book.restore(self, &snapshot);
		self.bookmarks.with(|views| views.retain(|work, _| same_runtime && visible.contains(work)));

		let mut removed: HashSet<_> = snapshot.archived_work_ids.iter().collect();
		let mut removed_projects = HashSet::new();

		if let Some(old) = previous.as_ref() {
			removed.extend(old.work_items.iter().map(|w| &w.id).filter(|id| !visible.contains(id)));

			let projects: HashSet<_> = snapshot.projects.iter().map(|p| &p.id).collect();

			removed_projects
				.extend(old.projects.iter().map(|p| &p.id).filter(|id| !projects.contains(id)));
		}

		if !removed.is_empty() || !removed_projects.is_empty() {
			// A snapshot can confirm a close before its command reply arrives.
			// An archived or missing chat otherwise returns to the blank draft.
			let parent = self.receipts.with(|pending| {
				pending.values().find_map(|receipt| match receipt {
					Completion::Remove { work, parent: Some(parent), .. }
						if selected.as_ref() == Some(work) && visible.contains(parent) =>
						Some(Location::chat(parent.clone(), Some(&snapshot))),
					_ => None,
				})
			});

			self.retire(
				|entry| match &entry.work {
					Some(id) => removed.contains(id),
					None => entry.project.as_ref().is_some_and(|id| removed_projects.contains(id)),
				},
				parent,
			);

			if selected
				.as_ref()
				.is_some_and(|id| removed.contains(id) && snapshot.assistant.is_conversation(id))
				&& self.service.get().is_some()
				&& self.chat_view().is_some()
			{
				self.new_assistant_chat();
			}
		}

		self.resolve_registration();

		if previous.is_none() && self.service.get().is_some() {
			self.start_in_assistant(&snapshot);
		}
		if same_runtime {
			self.follow_created_chat();
		} else {
			self.confirmed_input.set(None);
		}
	}

	fn update_selected_thread(
		self,
		old: &AgentSnapshotDto,
		snapshot: &AgentSnapshotDto,
		selected: Option<&str>,
		same_runtime: bool,
	) {
		let thread = |s: &AgentSnapshotDto| {
			s.work_items
				.iter()
				.find(|w| Some(w.id.as_str()) == selected)
				.and_then(|w| w.codex_thread_id.clone())
		};
		let (prior, current) = (thread(old), thread(snapshot));

		if !same_runtime || prior != current {
			if !same_runtime || prior.is_some() {
				self.posted.set(None);
			}
			if same_runtime
				&& let (Some(id), Some(prior), Some(current)) = (selected, &prior, &current)
				&& drafts::continuation(snapshot, id, prior, Some(current))
				&& timeline::renew(self, prior, current)
			{
				self.clear_ephemeral();
			} else {
				self.clear_view();
			}
		}
	}

	pub fn refresh(self) {
		if let Some(s) = self.service.get() {
			s.refresh()
		}
	}

	fn clear_view(self) {
		self.task_reply.set(None);
		self.chat_alert.set(None);
		self.confirmed_input.set(None);

		self.reading_view.update(|id| *id = id.wrapping_add(1));

		self.timeline_mode.set(crate::timeline::Mode::Native);
		self.timeline.set(Rc::default());
		self.clear_ephemeral();
	}

	fn clear_ephemeral(self) {
		self.history.set(None);
		self.live.set(Rc::default());
		self.awaiting.replace(None);
		self.request.set(None);
		self.confirmed_request.set(None);
	}

	pub(crate) fn chat_available(snapshot: &AgentSnapshotDto, id: &str) -> bool {
		!snapshot.archived_work_ids.contains(id)
			&& (snapshot.work_items.iter().any(|item| item.id == id)
				|| snapshot.agents.iter().any(|agent| agent.id == id))
	}

	fn unclaimed_start(self) -> bool {
		self.origin().revision == 0
			&& self.chat_view().is_some()
			&& self.location() == Location::default()
			&& !self.search.get_untracked()
			&& self.draft_is_empty()
			&& !self.composer.is_composing()
			&& self.pending.get_untracked().is_none()
	}

	fn start_in_assistant(self, snapshot: &AgentSnapshotDto) {
		if !self.unclaimed_start() || self.busy.get_untracked() {
			return;
		}

		if let Some(id) = snapshot.active_assistant_chat() {
			self.select_location(Location::chat(id.into(), Some(snapshot)), false, false);
		} else if let Ok(id) = EntityId::new(crate::request_id()) {
			// The first input starts Codex. A late reply must never replace a new draft.
			let action = if snapshot.assistant.agent_id.is_some() {
				AgentActionDto::NewAssistantChat { work_id: id }
			} else {
				AgentActionDto::CreateAssistant { agent_id: id }
			};

			self.track(action, move |result| {
				if let ActionResult::Accepted(id) = result
					&& !id.is_empty()
					&& self.unclaimed_start()
				{
					self.select_location(Location::chat(id, None), false, false);
				}
			});
		}
	}

	fn new_assistant_chat(self) {
		if let Ok(work_id) = EntityId::new(crate::request_id()) {
			self.action(AgentActionDto::NewAssistantChat { work_id });
		}
	}

	pub(crate) fn assistant_target(self, snapshot: &AgentSnapshotDto) -> Option<String> {
		if snapshot.connection_initializing {
			return None;
		}

		self.navigation
			.with(|nav| nav.personal.clone())
			.or_else(|| snapshot.active_assistant_chat().map(str::to_owned))
	}

	pub fn assistant(self) {
		let snapshot = self.snapshot.get_untracked();

		if snapshot.as_ref().is_some_and(|s| s.connection_initializing) {
			return;
		}

		if let Some(id) = snapshot.as_ref().and_then(|s| self.assistant_target(s)) {
			self.open(id);
		} else if snapshot.as_ref().is_some_and(|s| s.assistant.agent_id.is_some()) {
			self.new_assistant_chat();
		} else if !self.busy.get_untracked()
			&& let Ok(agent_id) = EntityId::new(crate::request_id())
		{
			self.action(AgentActionDto::CreateAssistant { agent_id });
		}
	}

	pub fn ask_in_side_chat(self, passage: &str) {
		let Some(source) = tabs::creation_source(self) else { return };
		let Ok(target) = EntityId::new(crate::request_id()) else { return };
		let action = source.action(target);

		self.submit(
			|s| s.execute(action),
			Completion::SideChat(self.origin(), Box::new(source), quoted_passage(passage)),
		);
	}

	fn open_side_chat(self, work: String, quote: &str) {
		self.open(work);
		self.append_quote(quote);
	}

	pub(crate) fn quote_reply(self, reply: &str) {
		self.append_quote(&quoted_passage(reply));
	}

	fn append_quote(self, quote: &str) {
		if !quote.is_empty() {
			let mut draft = self.draft.get_untracked();
			// A native question temporarily owns the editor. The answer and the
			// conversation draft are distinct even when the user clicks twice.
			let parked = requests::question(self).is_some();

			if parked && draft.ends_with(quote) {
				self.chat_confirmation()("This quote is already in your draft.");

				return;
			}
			if draft.trim().is_empty() {
				draft.clear();
			}

			let separator = if draft.is_empty() { "" } else { "\n\n" };

			if draft.len() + separator.len() + quote.len() <= MAX_HISTORY_INLINE_BYTES {
				draft.push_str(separator);
				draft.push_str(quote);
				self.draft.set(draft);

				if parked {
					self.chat_confirmation()(
						"Quote added. Your draft will appear when the question closes.",
					);

					return;
				}
			} else {
				self.chat_error("Could not add the passage. Your current draft is kept.".into());
			}
		}

		self.composer.focus();
	}

	fn submit(self, op: impl FnOnce(&Service) -> Result<String, String>, on_result: Completion) {
		let Some(service) = self.service.get() else {
			return self
				.report_failure(Some(&on_result), "Connect to the local service first.".into());
		};

		match op(&service) {
			Err(message) => self.report_failure(Some(&on_result), message),
			Ok(key) => {
				self.receipts.with(|entries| entries.insert(key, on_result));
				self.busy.set(true);
			},
		}
	}

	fn completion(self, action: &AgentActionDto) -> Completion {
		match action {
			AgentActionDto::RegisterNativeThread { .. } => Completion::Register(self.origin()),
			AgentActionDto::CreateAssistant { .. }
				if matches!(
					self.section.get_untracked(),
					Section::Settings | Section::Accounts
				) =>
				Completion::Refresh(None),
			AgentActionDto::CreateAssistant { .. }
			| AgentActionDto::NewAssistantChat { .. }
			| AgentActionDto::OpenSideChat { .. } => Completion::Open(self.origin()),
			AgentActionDto::ArchiveConversation { work_id, thread_id }
			| AgentActionDto::CloseSideChat { work_id, thread_id }
			| AgentActionDto::DeleteConversation { work_id, thread_id }
			| AgentActionDto::DeleteArchivedThread { work_id, thread_id } => Completion::Remove {
				work: work_id.as_str().into(),
				thread: Some(thread_id.as_str().into()),
				parent: if matches!(action, AgentActionDto::CloseSideChat { .. }) {
					self.snapshot.with_untracked(|s| {
						s.as_ref()?.side_chat_sources.get(work_id.as_str()).cloned()
					})
				} else {
					None
				},
				permanent: !matches!(action, AgentActionDto::ArchiveConversation { .. }),
			},
			AgentActionDto::DiscardEmptyWork { work_id } => Completion::Remove {
				work: work_id.as_str().into(),
				thread: None,
				parent: None,
				permanent: true,
			},
			_ => Completion::Refresh(self.action_view(action)),
		}
	}

	/// Receipts outlive the view where the user submitted the command. Handlers update
	/// client-owned state only, keyed to the submitted target.
	pub fn track(self, action: AgentActionDto, done: impl FnOnce(ActionResult) + 'static) {
		let view = self.action_view(&action);

		self.submit(|s| s.execute(action), Completion::Tracked(view, Box::new(done)));
	}

	pub fn action(self, action: AgentActionDto) {
		let completion = self.completion(&action);

		self.submit(|s| s.execute(action), completion)
	}

	pub fn stop(self) {
		let current = self.selected.get_untracked();

		if let Some((work, turn)) = self.snapshot.with_untracked(|s| {
			let item =
				s.as_ref()?.work_items.iter().find(|item| Some(&item.id) == current.as_ref())?;

			Some((item.id.clone(), item.active_turn_id.clone()?))
		}) {
			self.submit(|s| s.stop(&work, &turn), Completion::Refresh(self.chat_view()))
		}
	}

	pub fn add_project(self, directory: &str) {
		self.submit(|s| s.add_project(directory), Completion::AddedProject(self.origin()))
	}

	fn chat_view(self) -> Option<u64> {
		(self.section.get_untracked() == Section::Chat
			&& !self.browser.reading()
			&& !self.browser.is_browsing())
		.then(|| self.reading_view.get_untracked())
	}

	fn action_view(self, action: &AgentActionDto) -> Option<u64> {
		// The inspector, Dock and sidebar can all issue commands over an unrelated chat.
		match action {
			AgentActionDto::ManageWork { .. }
			| AgentActionDto::SetProjectLead { .. }
			| AgentActionDto::DeleteProject { .. }
			| AgentActionDto::AddProject { .. }
			| AgentActionDto::PrepareNativeAgent { .. }
			| AgentActionDto::NativeAgentInput { .. }
			| AgentActionDto::ArchiveNativeThread { .. }
			| AgentActionDto::DeleteNativeThread { .. }
			| AgentActionDto::RestoreArchivedThread { .. } => None,
			_ => self.chat_view(),
		}
	}

	fn report_failure(self, completion: Option<&Completion>, message: String) {
		// Only a receipt for this editor can take the place of its current feedback.
		let here = match completion {
			Some(Completion::Tracked(Some(view), _) | Completion::Refresh(Some(view))) =>
				self.chat_view() == Some(*view),
			Some(Completion::Open(origin) | Completion::SideChat(origin, ..)) =>
				self.origin() == *origin,
			Some(Completion::Sent { from, .. }) => self.location() == *from,
			Some(Completion::Remove { work, thread, .. }) =>
				self.selected.get_untracked().as_ref() == Some(work)
					&& self.snapshot.with_untracked(|s| {
						s.as_ref().is_some_and(|s| {
							s.work_items
								.iter()
								.any(|w| &w.id == work && &w.codex_thread_id == thread)
						})
					}),
			_ => false,
		};

		if here { self.chat_error(message) } else { self.error(message) }
	}

	pub(crate) fn chat_error(self, message: String) {
		if self.chat_view().is_some() {
			self.chat_alert.set(Some(ChatAlert::Error(message)));
		} else {
			self.error(message);
		}
	}

	pub(crate) fn has_chat_error(self) -> bool {
		matches!(self.chat_alert.get_untracked(), Some(ChatAlert::Error(_) | ChatAlert::SendPaused))
	}

	/// An asynchronous operation can finish after its chat has been replaced.
	pub(crate) fn chat_reporter(self) -> impl Fn(String) + Copy {
		let view = self.chat_view();

		move |message| {
			if view.is_some() && view == self.chat_view() {
				self.chat_error(message);
			} else {
				self.error(message);
			}
		}
	}

	/// A late confirmation belongs only to its original editor and must leave errors visible.
	pub(crate) fn chat_confirmation(self) -> impl Fn(&'static str) + Copy {
		let view = self.chat_view();

		move |message| {
			if view.is_some() && view == self.chat_view() && !self.has_chat_error() {
				// Repeating the same action restarts the confirmation timeout.
				self.chat_alert
					.set(Some(ChatAlert::Confirmed { message, at: std::time::Instant::now() }));
			}
		}
	}

	/// Workspace failures have no implicit connection to the open editor.
	pub(crate) fn error(self, message: String) {
		// A second failed action is a new notification even if the text is identical.
		self.workspace_alert.set(Some((crate::request_id(), message)));
	}

	pub fn older(self, cursor: &str) {
		if let Some(s) = self.service.get() {
			s.older(cursor)
		}
	}

	pub fn request(self, event_id: i64) {
		self.awaiting.replace(Some(event_id));

		if let Some(s) = self.service.get() {
			s.request(event_id)
		}
	}

	fn take_receipt(self, key: &str) -> Option<Completion> {
		let (completion, waiting) = self.receipts.with(|map| (map.remove(key), !map.is_empty()));

		self.busy.set(waiting);

		if let Some(Completion::Sent { from, .. }) = &completion
			&& self.location() == *from
		{
			self.pending.set(None)
		}

		completion
	}

	pub fn reconnecting(self) -> bool {
		!self.connected.get() && self.service.get().is_some()
	}

	fn reachable(self) {
		if !self.connected.get_untracked() {
			self.connected.set(true);
			self.connection_error.set(None);
			self.check_restored_inputs();
		}
	}

	fn receive(self, update: Event) {
		let current = self.location();

		match update {
			Event::Snapshot(snapshot) => prelude::batch(|| {
				self.workspace_issue.set(None);

				if self.chat_alert.get_untracked() == Some(ChatAlert::SendPaused) {
					self.chat_alert.set(None);
				}

				self.reachable();
				self.update_snapshot(Rc::from(snapshot));
			}),
			Event::SnapshotFailed(SnapshotFailure::Transport(error)) => {
				// Preserve the displayed history and drafts. Disable actions that
				// require the service until it answers another read.
				self.connected.set(false);
				self.workspace_issue.set(None);
				self.connection_error.set(Some(service::connection_error(error)));
			},
			Event::SnapshotFailed(SnapshotFailure::Workspace(issue)) => {
				self.workspace_issue.set(Some(issue));
				self.reachable();
			},
			Event::Checked { key, work } => self.checked(&key, work),
			Event::Accepted { key, work } =>
				prelude::batch(|| self.action_accepted(key, work, current)),
			Event::Rejected { key, message } => {
				let saved = self.book.resolve(
					self,
					&key,
					Some((DesktopMessageState::Failed, message.clone())),
				);
				let completion = self.take_receipt(&key);

				if !saved {
					self.report_failure(completion.as_ref(), message);
				}

				match completion {
					Some(Completion::Tracked(_, done)) => done(ActionResult::Rejected),
					Some(Completion::Sent { from, .. }) if from == current =>
						self.composer.refresh_settings(),
					_ => {},
				}
			},
			Event::Unknown { key, message } => {
				let completion = self.take_receipt(&key);

				if !self.book.resolve(
					self,
					&key,
					Some((
						DesktopMessageState::Unconfirmed,
						"No receipt yet. Check delivery before sending the same message again."
							.into(),
					)),
				) {
					self.report_failure(completion.as_ref(), message);
				}

				if let Some(Completion::Tracked(_, done)) = completion {
					done(ActionResult::Unknown);
				}
			},
			Event::Request { event_id, result } if self.awaiting.get() == Some(event_id) => {
				self.request.set(Some((event_id, Rc::from(result))));
			},
			Event::History { work, result } if current.work.as_ref() == Some(&work) =>
				self.history.set(Some(Rc::from(result))),
			Event::Output { work, messages } if current.work.as_ref() == Some(&work) => {
				// Empty means the stream ended, not that the saved reply is already visible.
				if !messages.is_empty() {
					self.live.set(Rc::new(messages))
				}
			},
			Event::Timeline { work, thread, cursor, result }
				if current.work.as_ref() == Some(&work) =>
			{
				// Retire the stream and publish its saved text in the same NSH update.
				prelude::batch(|| {
					timeline::receive(self, &work, &thread, cursor.as_deref(), *result)
				});
			},
			Event::Error(message) => self.error(message),
			_ => {},
		}
	}

	fn action_accepted(self, key: String, work: String, current: Location) {
		self.book.resolve(self, &key, None);

		match self.take_receipt(&key) {
			Some(Completion::Tracked(_, done)) => done(ActionResult::Accepted(work)),
			Some(Completion::Sent { from, input })
				if from == current
					&& !work.is_empty()
					&& self.section.get_untracked() == Section::Chat =>
			{
				if from.work.is_none() {
					self.created_chat(key, work.clone(), input.fresh());
				}
				if self.selected.get_untracked().as_ref() == Some(&work) {
					self.posted.set(Some(input));
				}
			},
			Some(Completion::Open(source)) if source == self.origin() && !work.is_empty() =>
				self.open(work),
			Some(Completion::SideChat(origin, source, quote))
				if origin == self.origin()
					&& !work.is_empty()
					&& SideChatSource::current(self).as_ref() == Some(&source) =>
				self.open_side_chat(work, &quote),
			Some(Completion::Register(source)) if source == self.origin() => {
				// The receipt carries the native thread ID. Resolve its local binding.
				self.navigation.with(|nav| nav.registration = Some((source, work)));

				self.resolve_registration();
			},
			Some(Completion::Remove { work: expected, thread, parent, permanent })
				if expected == work =>
			{
				self.removed(work, thread, parent, permanent);
			},
			Some(Completion::AddedProject(source))
				if source == self.origin() && !work.is_empty() =>
				self.new_chat(Some(work)),
			_ => {},
		}

		if let Some(s) = self.service.get() {
			s.refresh();
		}
	}
}

#[derive(Clone, Debug, Default, Eq, Hash, PartialEq)]
struct Location {
	work: Option<String>,
	project: Option<String>,
}
impl Location {
	fn chat(id: String, snapshot: Option<&AgentSnapshotDto>) -> Self {
		let project = snapshot
			.and_then(|s| s.projects.iter().find(|p| p.agent_ids.contains(&id)))
			.map(|p| p.id.clone());

		Self { work: Some(id), project }
	}
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct Origin {
	revision: u64,
	section: Section,
}

#[derive(Default)]
struct Navigation {
	// Window-local destination. A reply in another chat cannot move it.
	personal: Option<String>,
	back: Vec<Location>,
	forward: Vec<Location>,
	drafts: HashMap<Location, String>,
	// Retain the original binding across a temporary disappearance from the catalog.
	draft_threads: HashMap<String, String>,
	revision: u64,
	registration: Option<(Origin, String)>,
	// A reconnect can publish an incomplete snapshot before the catalog is ready.
	ready: Option<Rc<AgentSnapshotDto>>,
}

// Keep room for the question. Large transcripts must also fit while a fork is pending.
fn quoted_passage(passage: &str) -> String {
	const LIMIT: usize = MAX_HISTORY_INLINE_BYTES / 2;

	let mut quote = String::new();

	for line in passage.lines() {
		quote.push_str("> ");
		quote.push_str(&line[..line.floor_char_boundary(LIMIT.min(line.len()))]);
		quote.push('\n');

		if quote.len() > LIMIT {
			quote.truncate(quote.floor_char_boundary(LIMIT));
			quote.push_str("\n> … (excerpt)\n");

			break;
		}
	}

	if !quote.is_empty() {
		quote.push('\n');
	}

	quote
}

#[cfg(test)]
pub(crate) mod tests {
	use nsh_core::{
		ApproxTextEngine, Core, MountItem, PayloadValue,
		element::{self, Root, Runtime},
		prelude::{
			self, AccessibilityRole, Accessible as _, Component, Environment, EventKind,
			EventPayload, Interactive as _, IntoElement, NoEvent, ParentElement as _, Scope,
			Styled as _, view,
		},
	};
	use tokio::sync::oneshot;

	use crate::{
		client::{
			self, ChatAlert, Client, Completion, Event, Location, Section, SideChatSource,
			WorkspaceIssue,
		},
		composer, menu,
		service::{Message, SnapshotFailure},
		sidebar,
		tabs::{self, find},
	};
	use decodex_core::{DecodexClientConfig, DecodexRoot};
	use decodex_protocol::{
		AgentAccountQuotaRecovery::{Exhausted, Unavailable},
		AgentActionDto, AgentDispatchStateDto, AgentSnapshotDto, AgentTaskReferenceDto,
		AgentTimelinePage, AgentWorkItemDto, AgentWorkKindDto, AgentWorkStatusDto, ClientFailure,
		ClientProfile, EntityId, MAX_HISTORY_INLINE_BYTES, WireText,
		work::ThreadRegistration,
	};

	struct SearchFocusFixture;
	impl Component for SearchFocusFixture {
		type Event = NoEvent;
		type Props = ();

		fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
			let client = Client::new();

			client.receive(Event::Snapshot(snapshot(&["active"])));
			client.selected.set(Some("active".into()));
			client.draft.set("🌊 old draft".to_owned());

			view()
				.size_full()
				.child(composer::panel(client))
				.child(
					view()
						.role(AccessibilityRole::Button)
						.label("Find")
						.on_press(move || find::open(client)),
				)
				.child(
					view()
						.role(AccessibilityRole::Button)
						.label("Palette")
						.on_press(move || menu::open_commands(client)),
				)
				.child(find::panel(client, |_| {}))
				.child(sidebar::search(client))
		}
	}

	struct RetryFixture;
	impl Component for RetryFixture {
		type Event = NoEvent;
		type Props = ();

		fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
			let client = Client::new();

			client.connecting.set(true);

			let (tx, rx) = oneshot::channel();
			let (button, ()) = element::create_root(|| client.observe_connection(rx));

			button.dispose();

			assert!(tx.send(Err("Service disconnected".to_owned())).is_ok());

			prelude::text(move || {
				client.connection_error.get().unwrap_or_else(|| "Connecting".to_owned())
			})
		}
	}

	struct ConversationSettingsFixture;
	impl Component for ConversationSettingsFixture {
		type Event = NoEvent;
		type Props = ();

		fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
			let client = Client::new();

			client.receive(Event::Snapshot(snapshot(&["main"])));
			client.selected.set(Some("main".into()));

			view().size_full().child(tabs::panel(client)).child(composer::panel(client)).child(
				view().label("Update conversations").on_press(move || {
					client.receive(Event::Snapshot(snapshot(&["main", "other"])))
				}),
			)
		}
	}

	struct FirstQueryFixture;
	impl Component for FirstQueryFixture {
		type Event = NoEvent;
		type Props = ();

		fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
			let client = Client::new();
			let home = tempfile::TempDir::new_in("/private/tmp").unwrap();
			let root = DecodexRoot::from_home(home.path()).unwrap();

			DecodexClientConfig::load_or_initialize_local(&root.paths()).unwrap();

			let profile = ClientProfile::load(root.as_path(), None).unwrap();

			prelude::cleanup(move || drop(home));

			view()
				.size_full()
				.child(find::panel(client, |_| {}))
				.child(view().label("Connect").on_press(move || {
					client.profile.set(Some(profile.clone()));
					client.receive(Event::Snapshot(snapshot(&["selected"])));
					client.selected.set(Some("selected".into()));
				}))
				.child(view().label("Search").on_press(move || {
					find::open(client);
					find::edit("earliest result");
				}))
		}
	}

	pub(crate) fn stage_preview(client: Client) {
		let input = super::PendingInput::new("Again".into(), client, None);

		client.pending.set(Some(input.clone()));
		client.receipts.with(|entries| {
			entries.insert("submitted".into(), Completion::Sent { from: client.location(), input })
		});
	}

	pub(crate) fn accept_input(client: Client, work: &str) {
		client.receive(Event::Accepted { key: "submitted".into(), work: work.into() });
	}

	pub(crate) fn run(check: impl FnOnce(Client)) {
		let runtime = Runtime::default();
		let _entered = runtime.enter();
		let (owner, client) = element::create_root(Client::new);

		check(client);

		owner.dispose();
	}

	pub(crate) fn snapshot(ids: &[&str]) -> Box<AgentSnapshotDto> {
		Box::new(AgentSnapshotDto {
			assistant: Default::default(),
			agents: Default::default(),
			guardian: Default::default(),
			work_status: Default::default(),
			pending_questions: Default::default(),
			archived_work_ids: Default::default(),
			side_chat_sources: Default::default(),
			agent_slots: Default::default(),
			conversation_titles: Default::default(),
			assignment_previews: Default::default(),
			active_chat_requests: Default::default(),
			unread_threads: Default::default(),
			context_references: Default::default(),
			connection_initializing: false,
			runtime_source: Some(EntityId::new("runtime").unwrap()),
			model_catalog_revision: None,
			projects: Vec::new(),
			pending_events: Vec::new(),
			work_items: ids
				.iter()
				.map(|id| AgentWorkItemDto {
					id: (*id).into(),
					parent_goal_id: None,
					kind: AgentWorkKindDto::Goal,
					title: (*id).into(),
					codex_thread_id: Some(format!("thread-{id}")),
					active_turn_id: None,
					status: AgentWorkStatusDto::Open,
					dispatch_state: AgentDispatchStateDto::Idle,
					next_check_at_micros: None,
					created_at_micros: 1,
					updated_at_micros: 1,
				})
				.collect(),
		})
	}

	#[test]
	fn a_retry_outlives_the_button_that_started_it() {
		let mut core =
			Core::new(ApproxTextEngine, prelude::size(prelude::px(600.), prelude::px(450.)));

		core.mount_root(&Root::new::<RetryFixture>(|| ()));

		let mut messages = vec![];

		for _ in 0..2 {
			if let Some(batch) = core.commit() {
				for item in batch.items {
					if let MountItem::Text { text, .. } = item {
						messages.push(text.text.to_string());
					}
				}
			}

			core.run_component_tasks();
		}

		assert_eq!(
			messages.last().map(String::as_str),
			Some("Service disconnected"),
			"{messages:?}"
		);
	}

	#[test]
	fn a_transport_loss_keeps_history_and_drafts_until_the_service_responds() {
		run(|client| {
			client.receive(Event::Snapshot(snapshot(&["active"])));
			client.selected.set(Some("active".into()));
			client.draft.set("Keep my notes".into());

			let lost = || {
				client.receive(Event::SnapshotFailed(SnapshotFailure::Transport(
					ClientFailure::ProtocolDisconnected,
				)))
			};

			lost();

			assert!(!client.connected.get());
			assert!(client.connection_error.get().is_some());
			assert!(client.snapshot.get().is_some());
			assert_eq!(client.draft.get(), "Keep my notes");

			client.receive(Event::Snapshot(snapshot(&["active"])));

			assert!(client.connected.get());
			assert!(client.connection_error.get().is_none());
			assert_eq!(client.draft.get(), "Keep my notes");

			lost();

			let issue =
				WorkspaceIssue::Quota(decodex_protocol::AgentAccountQuotaRecovery::Unavailable);

			client.receive(Event::SnapshotFailed(SnapshotFailure::Workspace(issue)));

			assert!(client.connected.get());
			assert!(client.connection_error.get().is_none());
			assert_eq!(client.workspace_issue.get(), Some(issue));
			assert!(client.chat_alert.get().is_none());

			client.receive(Event::Snapshot(snapshot(&["active"])));

			assert!(client.workspace_issue.get().is_none());
			assert_eq!(client.draft.get(), "Keep my notes");
		});
	}

	#[test]
	fn quota_blocks_only_an_attempted_send_and_recovery_never_resends_it() {
		run(|client| {
			let fault = |reason| {
				client.receive(Event::SnapshotFailed(SnapshotFailure::Workspace(
					WorkspaceIssue::Quota(reason),
				)))
			};

			fault(Unavailable);

			assert!(client.connected.get());
			assert!(client.chat_alert.get().is_none());
			assert!(client.workspace_alert.get().is_none());

			let text = "Check the Lisbon route for steps.";

			client.draft.set(text.into());
			client.send(Message { text: text.into(), ..Default::default() });

			assert_eq!(client.chat_alert.get(), Some(ChatAlert::SendPaused));
			assert!(client.pending.get().is_none());

			fault(Exhausted);

			assert_eq!(client.workspace_issue.get(), Some(WorkspaceIssue::Quota(Exhausted)));

			client.receive(Event::Snapshot(snapshot(&["Lisbon"])));

			assert!(client.chat_alert.get().is_none());
			assert!(client.workspace_issue.get().is_none());
			assert!(client.receipts.with(|entries| entries.is_empty()));
			assert_eq!(client.draft.get(), text);

			client.chat_error("Could not attach the map.".into());

			fault(Unavailable);

			client.receive(Event::Snapshot(snapshot(&["Lisbon"])));

			assert_eq!(
				client.chat_alert.get(),
				Some(ChatAlert::Error("Could not attach the map.".into()))
			);
		});
	}

	#[test]
	fn export_confirmations_stay_in_the_original_chat_and_preserve_errors() {
		run(|client| {
			client.receive(Event::Snapshot(snapshot(&["Lisbon", "Tides"])));
			client.open("Lisbon".into());

			let confirm = client.chat_confirmation();

			confirm("Transcript saved.");

			assert!(matches!(
				client.chat_alert.get(),
				Some(ChatAlert::Confirmed { message: "Transcript saved.", .. })
			));
			assert!(!client.has_chat_error());

			client.chat_error("Could not attach the map.".into());

			confirm("Transcript copied.");

			assert!(client.has_chat_error());

			client.open("Tides".into());

			confirm("Transcript saved.");

			assert!(client.chat_alert.get().is_none());

			client.open("Lisbon".into());

			confirm("Transcript saved.");

			assert!(client.chat_alert.get().is_none());
			assert!(client.workspace_alert.get().is_none());
		});
	}

	#[test]
	fn late_failures_cannot_replace_feedback_in_another_chat() {
		run(|client| {
			client.receive(Event::Snapshot(snapshot(&["Lisbon", "Tides"])));
			client.open("Lisbon".into());

			let origin = client.chat_view();
			let report = client.chat_reporter();

			client.receipts.with(|entries| {
				entries.insert("late".into(), Completion::Refresh(origin));
				entries.insert(
					"uncertain".into(),
					Completion::Tracked(
						origin,
						Box::new(|result| {
							assert!(matches!(result, super::ActionResult::Unknown));
						}),
					),
				);
			});
			client.chat_error("Could not attach the map.".into());
			client.open("Tides".into());

			assert!(client.chat_alert.get().is_none());

			client.chat_error("Check the tide table.".into());

			report("Could not copy the route.".into());

			let first = client.workspace_alert.get().unwrap();

			assert_eq!(first.1, "Could not copy the route.");

			report(first.1.clone());

			assert_ne!(first.0, client.workspace_alert.get().unwrap().0);

			client.receive(Event::Rejected {
				key: "late".into(),
				message: "Route unavailable.".into(),
			});

			assert_eq!(
				client.workspace_alert.get().as_ref().map(|(_, message)| message.as_str()),
				Some("Route unavailable.")
			);

			client.receive(Event::Unknown {
				key: "uncertain".into(),
				message: "Check the route.".into(),
			});

			assert_eq!(
				client.workspace_alert.get().as_ref().map(|(_, message)| message.as_str()),
				Some("Check the route.")
			);
			assert_eq!(
				client.chat_alert.get(),
				Some(ChatAlert::Error("Check the tide table.".into()))
			);

			client.receipts.with(|entries| {
				entries.insert("current".into(), Completion::Refresh(client.chat_view()));
			});
			client.receive(Event::Rejected {
				key: "current".into(),
				message: "Table unavailable.".into(),
			});

			assert_eq!(
				client.chat_alert.get(),
				Some(ChatAlert::Error("Table unavailable.".into()))
			);
		});
	}

	fn submit(client: Client, action: AgentActionDto) {
		let completion = client.completion(&action);

		client.receipts.with(|entries| entries.insert("key".into(), completion));
	}

	fn accept(client: Client, work: &str) {
		client.receive(Event::Accepted { key: "key".into(), work: work.into() });
	}

	fn register(client: Client) {
		submit(
			client,
			AgentActionDto::RegisterNativeThread {
				thread_id: EntityId::new("thread-imported").unwrap(),
				relation: ThreadRegistration::Promote {},
			},
		);
	}

	#[test]
	fn side_chat_quotes_leave_space_for_a_question_and_preserve_utf8_and_blank_lines() {
		assert!(client::quoted_passage("").is_empty());
		assert_eq!(client::quoted_passage("A\r\n\r\n答案\n"), "> A\n> \n> 答案\n\n");

		let quote = client::quoted_passage(&"📗".repeat(MAX_HISTORY_INLINE_BYTES));

		assert_eq!(
			quote,
			format!("> {}\n> … (excerpt)\n\n", "📗".repeat((MAX_HISTORY_INLINE_BYTES / 2 - 2) / 4))
		);
		assert!(
			client::quoted_passage(&"\n".repeat(MAX_HISTORY_INLINE_BYTES))
				.ends_with("> … (excerpt)\n\n")
		);
	}

	fn pending_passage(client: Client) {
		let source = SideChatSource::current(client).unwrap();
		let pending = Completion::SideChat(
			client.origin(),
			Box::new(source),
			client::quoted_passage("quoted"),
		);

		client.receipts.with(|entries| entries.insert("key".into(), pending));
	}

	#[test]
	fn a_finished_approval_cannot_keep_the_same_turn_waiting_for_input() {
		run(|client| {
			let mut pending = snapshot(&["card"]);

			pending.work_items[0].active_turn_id = Some("write".into());
			pending.work_items[0].dispatch_state = decodex_protocol::AgentDispatchStateDto::Running;

			pending.pending_events.push(decodex_protocol::AgentPendingEventDto {
				id: 7,
				source_event_id: "approval".into(),
				work_item_id: "card".into(),
				event_kind: "permission_pending".into(),
				created_at_micros: 4,
				is_blocking: Some(true),
				delivery_claimed: false,
			});
			client.receive(Event::Snapshot(pending.clone()));
			client.open("card".into());
			client.draft.set("My next message".into());
			client.request(7);

			let read = || Event::Request {
				event_id: 7,
				result: Box::new(decodex_protocol::AgentRequestResult::Available {
					event_id: 7,
					work_id: "card".into(),
					method: "item/commandExecution/requestApproval".into(),
					request_json: decodex_protocol::AgentRequestText::new("{}").unwrap(),
				}),
			};

			client.receive(read());
			client.receive(Event::Snapshot(pending.clone()));

			assert!(client.request.get().is_some());

			pending.pending_events.clear();
			client.receive(Event::Snapshot(pending));
			client.receive(read());

			assert!(client.request.get().is_none());
			assert_eq!(client.draft.get(), "My next message");
		});
	}

	#[test]
	fn a_native_writer_lock_blocks_only_its_conversation_and_leaves_the_draft_intact() {
		run(|client| {
			let mut locked = snapshot(&["locked", "idle"]);

			locked.pending_events.push(decodex_protocol::AgentPendingEventDto {
				id: 7,
				source_event_id: "lock".into(),
				work_item_id: "locked".into(),
				event_kind: "thread_in_use_needs_attention".into(),
				created_at_micros: 1,
				is_blocking: None,
				delivery_claimed: false,
			});
			client.receive(Event::Snapshot(locked));
			client.open("locked".into());
			client.draft.set("Keep this draft".into());

			assert!(composer::blocked(client));
			assert!(!tabs::can_create(client));

			client.open("idle".into());

			assert!(!composer::blocked(client));
			assert!(tabs::can_create(client));

			client.open("locked".into());
			client.receive(Event::Snapshot(snapshot(&["locked", "idle"])));

			assert!(!composer::blocked(client));
			assert_eq!(client.draft.get(), "Keep this draft");
			assert!(client.pending.get().is_none());
		});
	}

	#[test]
	fn discussing_work_quotes_the_title_only_into_an_empty_owner_draft() {
		run(|client| {
			client.receive(Event::Snapshot(snapshot(&["one", "two"])));
			client.open("one".into());
			client.draft.set("Unsent caption".into());
			client.discuss_work("two", "September exhibit");

			assert_eq!(client.selected.get().as_deref(), Some("two"));
			assert_eq!(client.draft.get(), "> September exhibit\n\n");

			client.discuss_work("one", "New exhibition");

			assert_eq!(client.draft.get(), "Unsent caption");
			assert!(client.pending.get().is_none());
		});
	}

	#[test]
	fn quoting_a_reply_preserves_the_open_chat_and_its_unsent_draft() {
		run(|client| {
			client.receive(Event::Snapshot(snapshot(&["one", "two"])));
			client.open("one".into());
			client.draft.set("My notes".into());
			client.quote_reply("Line 1\n\n答案");

			assert_eq!(client.selected.get().as_deref(), Some("one"));
			assert_eq!(client.draft.get(), "My notes\n\n> Line 1\n> \n> 答案\n\n");
			assert!(client.pending.get().is_none());

			client.open("two".into());

			assert!(client.parked.get().chats.contains("one"));
			assert!(client.draft.get().is_empty());

			client.open("one".into());

			assert!(client.parked.get().chats.is_empty());
			assert!(client.draft.get().ends_with("> 答案\n\n"));
		});
	}

	#[test]
	fn a_side_chat_quote_never_replaces_a_draft_or_sends_it() {
		run(|client| {
			client.receive(Event::Snapshot(snapshot(&["main", "side"])));
			client.open("side".into());
			client.draft.set("first".into());
			client.open("main".into());
			client.draft.set("main draft".into());

			pending_passage(client);
			accept(client, "side");

			assert_eq!(client.draft.get(), "first\n\n> quoted\n\n");
			assert!(client.pending.get().is_none());

			client.draft.set("x".repeat(MAX_HISTORY_INLINE_BYTES));
			client.open("main".into());

			assert_eq!(client.draft.get(), "main draft");

			pending_passage(client);
			accept(client, "side");

			assert_eq!(client.draft.get(), "x".repeat(MAX_HISTORY_INLINE_BYTES));
			assert!(
				matches!(client.chat_alert.get(), Some(ChatAlert::Error(message)) if message.contains("draft is kept"))
			);
		});
	}

	#[test]
	fn late_side_chat_quotes_cannot_follow_navigation_or_a_rebound_native_thread() {
		run(|client| {
			client.receive(Event::Snapshot(snapshot(&["main", "other"])));
			client.open("main".into());

			pending_passage(client);

			client.open("other".into());

			accept(client, "side");

			assert_eq!(client.selected.get().as_deref(), Some("other"));

			client.open("main".into());

			pending_passage(client);

			let mut new = snapshot(&["main", "other"]);

			new.work_items[0].codex_thread_id = Some("unrelated".into());

			client.receive(Event::Snapshot(new));

			accept(client, "side");

			assert_eq!(client.selected.get().as_deref(), Some("main"));
			assert!(client.draft.get().is_empty());

			client.connected.set(false);

			assert!(!tabs::can_create(client));
		});
	}

	#[test]
	fn title_search_and_command_palette_cannot_open_find_in_a_hidden_conversation() {
		run(|client| {
			client.receive(Event::Snapshot(snapshot(&["active"])));
			client.open("active".into());

			assert!(find::available(client));

			for show in [crate::sidebar::native_browser, crate::sidebar::archive] {
				show(client);

				assert!(client.browser.searchable());
				assert!(find::available(client));

				find::open(client);

				assert!(!find::active(client));
			}

			client.search.set(true);

			assert!(!find::available(client));
		});
	}

	#[test]
	fn conversation_settings_move_focus_with_the_visible_page() {
		let window = prelude::size(prelude::px(820.), prelude::px(565.));
		let mut app = Core::new(ApproxTextEngine, window);

		app.set_environment(Environment {
			window,
			reduce_motion: true,
			pixel_ratio: 2.,
			os: nsh_core::platform::Os::MacOs,
			..Default::default()
		});
		app.mount_root(&Root::new::<ConversationSettingsFixture>(|| ()));

		let mut buttons = std::collections::HashMap::new();
		let mut focus = None;

		for (expected, press) in [
			(None, "Conversation actions"),
			(Some("Add attachments…"), "Export transcript"),
			(Some("Back to conversation settings"), "Back to conversation settings"),
			(Some("Export transcript"), "Conversation settings"),
			(None, "Conversation settings"),
			(Some("Conversation details…"), "Memory summary (read-only)"),
			(Some("Back to conversation settings"), "Back to conversation settings"),
			(Some("Memory summary (read-only)"), "Update conversations"),
			(Some("Memory summary (read-only)"), ""),
		] {
			for _ in 0..2 {
				app.run_component_tasks();

				// NSH commits the views before a popover can focus its content.
				let batch = app.commit();

				app.take_events(&mut Vec::new());

				let Some(batch) = batch else { continue };

				for item in batch.items {
					match item {
						MountItem::ViewProps { id, props } => {
							if let Some(label) = props.accessibility.label {
								buttons.insert(label.to_string(), id);
							}
						},
						MountItem::Command { id, command: nsh_core::Command::Focus } =>
							focus = Some(id),
						MountItem::Delete { id } if focus == Some(id) => focus = None,
						MountItem::Frame { id, frame } => {
							app.component_event(
								id,
								EventKind::Layout,
								&EventPayload::Layout(frame),
							);
						},
						_ => {},
					}
				}
			}

			if let Some(label) = expected {
				assert_eq!(
					focus,
					Some(buttons[label]),
					"Focus should move to {label} before {press}"
				);
			}

			if !press.is_empty() {
				assert!(app.component_event(buttons[press], EventKind::Press, &EventPayload::None));
			}
		}
	}

	#[test]
	fn find_observes_the_first_query_when_the_service_connects_after_mount() {
		let mut core =
			Core::new(ApproxTextEngine, prelude::size(prelude::px(850.), prelude::px(450.)));

		core.mount_root(&Root::new::<FirstQueryFixture>(|| ()));

		let first = core.commit().unwrap();
		let mut observed = Vec::new();

		for name in ["Connect", "Search"] {
			let id = first
				.items
				.iter()
				.find_map(|item| match item {
					MountItem::ViewProps { id, props }
						if props.accessibility.label.as_deref() == Some(name) =>
						Some(*id),
					_ => None,
				})
				.unwrap();

			assert!(core.component_event(id, EventKind::Press, &EventPayload::None));

			for _ in 0..3 {
				core.run_component_tasks();

				if let Some(batch) = core.commit() {
					for item in batch.items {
						if let MountItem::Text { text, .. } = item {
							observed.push(text.text.to_string());
						}
					}
				}
			}
		}

		assert!(observed.iter().any(|value| value == "Searching…"), "{observed:?}");
	}

	#[test]
	fn find_and_command_palette_move_focus_in_the_first_mount_batch() {
		for command in ["Find", "Palette"] {
			let mut core =
				Core::new(ApproxTextEngine, prelude::size(prelude::px(940.), prelude::px(780.)));

			core.mount_root(&Root::new::<SearchFocusFixture>(|| ()));

			let initial = core.commit().unwrap();
			let button = initial
				.items
				.iter()
				.find_map(|item| match item {
					MountItem::ViewProps { id, props }
						if props.accessibility.label.as_deref() == Some(command) =>
						Some(*id),
					_ => None,
				})
				.unwrap();
			let editor = initial
				.items
				.iter()
				.find_map(|item| match item {
					MountItem::InputValue { id, text, .. } if text == "🌊 old draft" => Some(*id),
					_ => None,
				})
				.expect("composer");

			assert!(core.component_event(editor, EventKind::Focus, &EventPayload::None));
			assert!(core.component_event(
				editor,
				EventKind::SelectionChange,
				&EventPayload::Map(vec![
					("start", PayloadValue::Number(3.0)),
					("end", PayloadValue::Number(6.0))
				])
			));

			core.commit().unwrap();

			assert!(core.component_event(button, EventKind::Press, &EventPayload::None));

			// The platform queued the edits before receiving the focus command.
			for (count, typed) in [(1, "t"), (2, "ti"), (3, "tid"), (4, "tide潮汐")] {
				let text = format!("🌊 {typed} draft");

				core.input_changed(editor, &text, count);

				assert!(core.component_event(
					editor,
					EventKind::ChangeText,
					&EventPayload::Text { text, count }
				));
			}

			let opening = core.commit().unwrap();
			let input = opening
				.items
				.iter()
				.find_map(|item| match item {
					MountItem::Input { id, .. } => Some(*id),
					_ => None,
				})
				.unwrap_or_else(|| panic!("{command} did not show an editor"));

			assert!(
				opening.items.iter().any(
					|item| matches!(item,MountItem::Command{id,command:nsh_core::Command::Focus} if *id==input)
				),
				"{command} must not wait for a second frame to take keyboard input"
			);
			assert!(
				!opening.items.iter().any(|item| matches!(item,
					MountItem::Command{id,command:nsh_core::Command::SelectAll} if *id==input
				)),
				"typing the next character must not replace the start of {command}"
			);

			let value = |target| {
				opening
					.items
					.iter()
					.filter_map(|item| match item {
						MountItem::InputValue { id, text, .. } if *id == target =>
							Some(text.as_str()),
						_ => None,
					})
					.next_back()
			};

			assert_eq!(
				value(input),
				Some("tide潮汐"),
				"{command} must receive each character once"
			);
			assert_eq!(
				value(editor),
				Some("🌊 old draft"),
				"opening {command} must repair the native editor before the frame is drawn"
			);
		}
	}

	#[test]
	fn back_from_settings_preserves_the_conversation_and_draft() {
		run(|client| {
			client.receive(Event::Snapshot(snapshot(&["start"])));
			client.open("start".into());
			client.draft.set("How long will the walk take?".into());
			client.section.set(Section::Settings);

			assert!(client.back_available());

			client.travel(false);

			assert_eq!(client.section.get_untracked(), Section::Chat);
			assert_eq!(client.selected.get_untracked().as_deref(), Some("start"));
			assert_eq!(client.draft.get_untracked(), "How long will the walk take?");

			client.travel(false);

			assert!(client.selected.get_untracked().is_none());
		});
	}

	#[test]
	fn registration_resolves_the_native_thread_in_either_reply_order() {
		for accepted_first in [false, true] {
			run(|client| {
				client.receive(Event::Snapshot(snapshot(&["start", "thread-imported"])));
				client.open("start".into());
				client.draft.set("Keep this".into());

				register(client);

				if accepted_first {
					accept(client, "thread-imported");

					client.receive(Event::Snapshot(snapshot(&["start", "thread-imported"])));

					assert_eq!(client.selected.get_untracked().as_deref(), Some("start"));
				}

				client.receive(Event::Snapshot(snapshot(&[
					"start",
					"thread-imported",
					"imported",
				])));

				if !accepted_first {
					accept(client, "thread-imported");
				}

				assert_eq!(client.selected.get_untracked().as_deref(), Some("imported"));

				client.travel(false);

				assert_eq!(client.draft.get_untracked(), "Keep this");
			});
		}
	}

	#[test]
	fn delayed_registration_does_not_override_new_navigation() {
		run(|client| {
			client.receive(Event::Snapshot(snapshot(&["start"])));

			register(client);
			accept(client, "thread-imported");

			client.open("start".into());
			client.travel(false);
			client.receive(Event::Snapshot(snapshot(&["start", "imported"])));

			assert_eq!(client.location(), Location::default());
		});
	}

	#[test]
	fn startup_and_new_chat_keep_the_intended_scope() {
		run(|client| {
			let mut data = snapshot(&["personal", "invite"]);

			data.assistant.agent_id = Some("personal".into());

			data.projects.push(decodex_protocol::ProjectDto {
				id: "market".into(),
				name: "Market".into(),
				directory: "/market".into(),
				native_project_id: None,
				lead_agent_id: None,
				agent_ids: vec!["invite".into()],
			});
			client.receive(Event::Snapshot(data.clone()));
			client.start_in_assistant(&data);

			assert_eq!(client.selected.get_untracked().as_deref(), Some("personal"));
			assert!(!client.back_available());

			client.draft.set("Keep my meeting point".into());
			client.new_chat_here();

			assert_eq!(client.location(), Location::default());
			assert!(client.draft.get_untracked().is_empty());

			client.draft.set("Suggest three books".into());
			client.assistant();

			assert_eq!(client.draft.get_untracked(), "Keep my meeting point");

			client.new_chat_here();

			assert_eq!(client.draft.get_untracked(), "Suggest three books");

			client.open("invite".into());
			client.new_chat_here();

			assert_eq!(client.location(), Location { work: None, project: Some("market".into()) });

			client.start_in_assistant(&data);

			assert_eq!(client.project.get_untracked().as_deref(), Some("market"));
		});
		run(|client| {
			let mut data = snapshot(&["personal"]);

			data.assistant.agent_id = Some("personal".into());

			client.draft.set("Do not move me".into());
			client.start_in_assistant(&data);

			assert_eq!(client.location(), Location::default());

			client.new_chat(None);
			client.draft.set(String::new());
			client.start_in_assistant(&data);

			assert_eq!(client.location(), Location::default());
		});
	}

	#[test]
	fn assistant_returns_to_the_last_viewed_personal_chat_until_it_is_archived() {
		run(|client| {
			let mut data = snapshot(&["old", "recent", "book"]);

			data.assistant.agent_id = Some("old".into());
			data.assistant.conversation_ids = vec!["recent".into(), "old".into()];

			client.receive(Event::Snapshot(data.clone()));
			client.start_in_assistant(&data);

			assert_eq!(client.selected.get_untracked().as_deref(), Some("recent"));

			client.draft.set("Museum notes".into());
			client.open("old".into());

			assert!(client.draft.get_untracked().is_empty());

			client.draft.set("East gate".into());
			client.open("book".into());
			client.receive(Event::Snapshot(data.clone()));
			client.assistant();

			assert_eq!(client.selected.get_untracked().as_deref(), Some("old"));
			assert_eq!(client.draft.get_untracked(), "East gate");

			client.open("book".into());
			data.archived_work_ids.insert("old".into());
			client.receive(Event::Snapshot(data.clone()));
			client.assistant();

			assert_eq!(client.selected.get_untracked().as_deref(), Some("recent"));
			assert_eq!(client.draft.get_untracked(), "Museum notes");

			data.archived_work_ids.insert("recent".into());

			assert_eq!(data.active_assistant_chat(), None);
		});
	}

	#[test]
	fn assistant_does_not_reuse_a_window_target_from_another_runtime() {
		run(|client| {
			let mut data = snapshot(&["old", "recent", "books"]);

			data.assistant.agent_id = Some("old".into());
			data.assistant.conversation_ids = vec!["recent".into(), "old".into()];

			client.receive(Event::Snapshot(data.clone()));
			client.open("old".into());
			client.open("books".into());

			data.runtime_source = Some(EntityId::new("other-runtime").unwrap());

			client.receive(Event::Snapshot(data));
			client.assistant();

			assert_eq!(client.selected.get_untracked().as_deref(), Some("recent"));
		});
	}

	#[test]
	fn setting_up_assistant_does_not_navigate_or_replace_the_open_draft() {
		run(|client| {
			client.receive(Event::Snapshot(snapshot(&["start"])));
			client.open("start".into());
			client.draft.set("Unsaved outline".into());
			client.section.set(Section::Settings);

			submit(
				client,
				AgentActionDto::CreateAssistant { agent_id: EntityId::new("setup").unwrap() },
			);
			accept(client, "setup");

			assert_eq!(client.section.get_untracked(), Section::Settings);
			assert_eq!(client.draft.get_untracked(), "Unsaved outline");
			assert_eq!(client.selected.get_untracked().as_deref(), Some("start"));
		});
	}

	#[test]
	fn opening_a_source_from_an_archived_preview_closes_the_sheet() {
		run(|client| {
			client.receive(Event::Snapshot(snapshot(&["guide"])));

			sidebar::archive(client);

			assert!(client.browser.is_browsing());

			client.open("guide".into());

			assert!(!client.browser.is_browsing());
			assert_eq!(client.selected.get_untracked().as_deref(), Some("guide"));
		});
	}

	#[test]
	fn archived_assistant_never_opens_the_archive_or_overwrites_an_unrelated_draft() {
		run(|client| {
			let mut data = snapshot(&["start"]);

			data.assistant.agent_id = Some("past".into());

			client.receive(Event::Snapshot(data));
			client.open("start".into());
			client.draft.set("Compare train routes".into());
			client.assistant();

			assert!(!client.browser.is_browsing());
			assert_eq!(client.selected.get_untracked().as_deref(), Some("start"));
			assert_eq!(client.draft.get_untracked(), "Compare train routes");
			assert!(!client.busy.get_untracked());
		});
	}

	#[test]
	fn assistant_uses_the_confirmed_id_while_snapshots_catch_up() {
		run(|client| {
			client.receive(Event::Snapshot(snapshot(&[])));

			submit(
				client,
				AgentActionDto::CreateAssistant { agent_id: EntityId::new("requested").unwrap() },
			);
			accept(client, "existing");

			client.draft.set("Assistant draft".into());
			client.receive(Event::Snapshot(snapshot(&[])));

			assert_eq!(client.selected.get_untracked().as_deref(), Some("existing"));

			let mut ready = snapshot(&["existing"]);

			ready.work_items[0].codex_thread_id = None;

			client.receive(Event::Snapshot(ready));

			assert_eq!(client.draft.get_untracked(), "Assistant draft");

			let mut connecting = snapshot(&[]);

			connecting.connection_initializing = true;

			client.receive(Event::Snapshot(connecting));

			assert_eq!(client.selected.get_untracked().as_deref(), Some("existing"));

			client.receive(Event::Snapshot(snapshot(&[])));

			assert_eq!(client.location(), Location::default());
			assert!(!client.can_back.get_untracked());
		});
	}

	#[test]
	fn closing_a_temporary_chat_restores_only_an_active_parent_and_its_draft() {
		for (reply_first, active) in [(true, true), (false, true), (false, false)] {
			run(|client| {
				let mut family = snapshot(&["main", "side"]);

				family.side_chat_sources.insert("side".into(), "main".into());
				client.receive(Event::Snapshot(family));
				client.draft.set("Blank draft".into());
				client.open("main".into());
				client.draft.set("Main draft".into());
				client.open("side".into());
				client.draft.set("Discard this side chat".into());

				submit(
					client,
					AgentActionDto::CloseSideChat {
						work_id: EntityId::new("side").unwrap(),
						thread_id: WireText::new("thread-side").unwrap(),
					},
				);

				if reply_first {
					accept(client, "side");
				}

				let mut after = snapshot(&["main"]);

				if !active {
					after.archived_work_ids.insert("main".into());
				}

				client.receive(Event::Snapshot(after));

				if !reply_first {
					accept(client, "side");
				}

				assert_eq!(client.selected.get_untracked().as_deref(), active.then_some("main"));
				assert!(
					client.navigation.with(|nav| !nav
						.drafts
						.keys()
						.any(|key| key.work.as_deref() == Some("side")))
				);
				assert_eq!(
					client.draft.get_untracked(),
					if active { "Main draft" } else { "Blank draft" }
				);

				client.travel(false);

				assert_eq!(client.location(), Location::default());
				assert_eq!(client.can_forward.get_untracked(), active);
			});
		}
	}

	#[test]
	fn deletion_only_retires_the_confirmed_thread_and_its_references() {
		for (archived, snapshot_first) in
			[(false, false), (false, true), (true, false), (true, true)]
		{
			run(|client| {
				client.receive(Event::Snapshot(snapshot(&["keep", "remove", "other"])));

				let work_id = EntityId::new("remove").unwrap();
				let thread_id = WireText::new("thread-remove").unwrap();
				let refs = crate::composer::Draft {
					references: vec![AgentTaskReferenceDto {
						work_id: work_id.clone(),
						thread_id: thread_id.clone(),
						title: WireText::new("Deleted source").unwrap(),
					}],
					cwd: Some("/tmp/plan".into()),
					..Default::default()
				};

				client.open("keep".into());
				client.draft.set("Keep this text".into());
				client.composer.restore(refs.clone());
				client.open("remove".into());
				client.draft.set("Delete this draft".into());
				client.composer.restore(crate::composer::Draft {
					cwd: Some("/tmp/deleted".into()),
					..Default::default()
				});

				if archived {
					submit(
						client,
						AgentActionDto::ArchiveConversation {
							work_id: work_id.clone(),
							thread_id: thread_id.clone(),
						},
					);
					accept(client, "remove");

					assert!(
						client
							.navigation
							.with(|n| n.drafts.values().any(|s| s == "Delete this draft"))
					);
				}

				client.open("other".into());
				client.draft.set("Keep my new selection".into());
				client.composer.restore(refs);

				submit(
					client,
					if archived {
						AgentActionDto::DeleteArchivedThread { work_id, thread_id }
					} else {
						AgentActionDto::DeleteConversation { work_id, thread_id }
					},
				);

				if snapshot_first {
					client.receive(Event::Snapshot(snapshot(&["keep", "other"])));
				}

				accept(client, "remove");

				assert!(client.navigation.with(|n| !n.draft_threads.contains_key("remove")
					&& n.drafts.values().all(|s| s != "Delete this draft")));
				assert!(client.composer.parked(Some("remove".into()), None).cwd.is_none());
				assert!(client.composer.current().references.is_empty());
				assert_eq!(client.draft.get_untracked(), "Keep my new selection");

				client.open("keep".into());

				assert_eq!(client.draft.get_untracked(), "Keep this text");
				assert!(client.composer.current().references.is_empty());
				assert_eq!(client.composer.current().cwd.as_deref(), Some("/tmp/plan"));
			});
		}
	}

	#[test]
	fn an_unconfirmed_or_late_deletion_keeps_the_current_draft() {
		for receipt in ["rejected", "unknown", "wrong", "rebound"] {
			run(|client| {
				client.receive(Event::Snapshot(snapshot(&["a", "b"])));
				client.open("a".into());
				client.draft.set("Retain me".into());

				submit(
					client,
					AgentActionDto::DeleteConversation {
						work_id: EntityId::new("a").unwrap(),
						thread_id: WireText::new("thread-a").unwrap(),
					},
				);

				match receipt {
					"rejected" =>
						client.receive(Event::Rejected { key: "key".into(), message: "No".into() }),
					"unknown" => client
						.receive(Event::Unknown { key: "key".into(), message: "Unknown".into() }),
					"wrong" => {
						client.open("b".into());
						client.draft.set("Retain me".into());

						accept(client, "b");
					},
					_ => {
						let mut next = snapshot(&["a", "b"]);

						next.work_items[0].codex_thread_id = Some("replacement".into());

						client.receive(Event::Snapshot(next));
						client.draft.set("Retain me".into());

						accept(client, "a");
					},
				}

				assert_eq!(client.draft.get_untracked(), "Retain me", "{receipt}");
			})
		}
	}

	#[test]
	fn an_accepted_empty_draft_deletion_forgets_the_active_draft() {
		run(|client| {
			let mut data = snapshot(&["empty"]);

			data.work_items[0].codex_thread_id = None;

			client.receive(Event::Snapshot(data));
			client.draft.set("New chat".into());
			client.open("empty".into());
			client.draft.set("Remove".into());

			submit(
				client,
				AgentActionDto::DiscardEmptyWork { work_id: EntityId::new("empty").unwrap() },
			);
			accept(client, "empty");

			assert_eq!(client.draft.get_untracked(), "New chat");
			assert!(client.navigation.with(|nav| nav.drafts.is_empty()));
		});
	}

	#[test]
	fn archive_and_disappearance_prune_both_history_stacks_without_discarding_drafts() {
		run(|client| {
			client.receive(Event::Snapshot(snapshot(&["first", "second", "third"])));
			client.draft.set("Blank draft".into());
			client.open("first".into());
			client.open("second".into());
			client.draft.set("Second draft".into());
			client.open("third".into());
			client.travel(false);
			client.section.set(Section::Work);

			let mut next = snapshot(&["second"]);

			next.archived_work_ids.insert("second".into());
			client.receive(Event::Snapshot(next));

			assert_eq!(client.section.get_untracked(), Section::Work);
			assert_eq!(client.draft.get_untracked(), "Blank draft");
			assert!(!client.can_back.get_untracked());
			assert!(!client.can_forward.get_untracked());

			client.receive(Event::Snapshot(snapshot(&["second"])));
			client.open("second".into());

			assert_eq!(client.draft.get_untracked(), "Second draft");
		});
	}

	#[test]
	fn assistant_renewal_keeps_the_editable_draft_and_the_original_page_sources() {
		run(|client| {
			let mut initial = snapshot(&["personal", "other"]);

			initial.assistant.agent_id = Some("personal".into());

			let mut next = initial.clone();

			next.work_items[0].codex_thread_id = Some("fresh".into());

			next.assistant
				.conversation_history
				.insert("personal".into(), vec!["thread-personal".into()]);
			client.receive(Event::Snapshot(initial));
			client.open("personal".into());

			let text = "Compare the revised forecasts.";

			client.draft.set(text.into());
			client.composer.restore(crate::composer::Draft {
				cwd: Some("/tmp/notes".into()),
				..Default::default()
			});

			let sent = Completion::Sent {
				from: client.location(),
				input: super::PendingInput::new(text.into(), client, None),
			};

			client.receipts.with(|entries| entries.insert("key".into(), sent));

			let page: AgentTimelinePage = serde_json::from_value(serde_json::json!({
				"thread_id":"thread-personal","next_cursor":"original-page","thread_token_total":421,
				"entries":[{"position":5,"content":{
					"type":"item","kind":"agentMessage","item_id":"id","turn_id":"t",
					"text":"Forecast","attachments":[],"truncated":false
				}}],
				"weather":{}
			}))
			.unwrap();

			client
				.timeline_mode
				.set(crate::timeline::Mode::Timeline(EntityId::new("owner").unwrap()));
			client.timeline.set(std::rc::Rc::new(vec![page]));

			let reader = client.reading_view.get_untracked();
			let mut connecting = snapshot(&[]);

			connecting.connection_initializing = true;
			connecting.runtime_source = None;

			client.receive(Event::Snapshot(connecting));
			client.receive(Event::Snapshot(next.clone()));

			assert_eq!(client.reading_view.get_untracked(), reader);
			assert_eq!(client.draft.get_untracked(), text);
			assert_eq!(client.composer.current().cwd.as_deref(), Some("/tmp/notes"));
			assert!(client.bound_draft("personal", "fresh"));

			let pages = client.timeline.get_untracked();

			assert_eq!(pages.len(), 1);
			assert_eq!(pages[0].source_threads[&5], "thread-personal");
			assert_eq!(pages[0].thread_id, "fresh");
			assert_eq!(pages[0].thread_token_total, None);
			assert_eq!(
				pages[0].next_cursor,
				Some(format!(
					"assistant:{}",
					serde_json::json!(["fresh", "thread-personal", "original-page"])
				))
			);

			accept(client, "personal");

			assert_eq!(client.draft.get_untracked(), text);

			client.open("other".into());

			next.work_items[0].codex_thread_id = Some("third".into());

			next.assistant
				.conversation_history
				.get_mut("personal")
				.unwrap()
				.insert(0, "fresh".into());
			client.receive(Event::Snapshot(next));
			client.open("personal".into());

			assert_eq!(client.draft.get_untracked(), text);
			assert!(client.bound_draft("personal", "third"));
		});
	}

	#[test]
	fn assistant_renewal_requires_a_confirmed_lineage_and_the_same_runtime() {
		for invalid in ["missing", "runtime", "wrong-owner", "retired"] {
			run(|client| {
				let mut first = snapshot(&["personal", "other"]);

				first.assistant.agent_id = Some("personal".into());

				let mut second = first.clone();

				second.work_items[0].codex_thread_id = Some("new-thread".into());

				second
					.assistant
					.conversation_history
					.insert("personal".into(), vec!["thread-personal".into()]);

				match invalid {
					"missing" => second.assistant.conversation_history.clear(),
					"runtime" =>
						second.runtime_source = Some(EntityId::new("another-runtime").unwrap()),
					"wrong-owner" => second.assistant.agent_id = Some("other".into()),
					"retired" => second
						.assistant
						.conversation_history
						.get_mut("personal")
						.unwrap()
						.push("new-thread".into()),
					_ => unreachable!(),
				}

				client.receive(Event::Snapshot(first));
				client.open("personal".into());

				let reader = client.reading_view.get_untracked();

				client.draft.set("private".into());
				client.receive(Event::Snapshot(second));

				assert!(client.draft.get_untracked().is_empty());
				assert_ne!(client.reading_view.get_untracked(), reader);
			});
		}
	}

	#[test]
	fn native_rebinding_isolates_open_and_parked_drafts_and_late_receipts() {
		run(|client| {
			client.receive(Event::Snapshot(snapshot(&["a", "b", "c"])));

			for id in ["a", "b", "c"] {
				client.open(id.into());
				client.draft.set(format!("draft {id}"));
				client.composer.restore(crate::composer::Draft {
					cwd: Some("/tmp/notes".into()),
					..Default::default()
				});
			}

			let sent = Completion::Sent {
				from: client.location(),
				input: super::PendingInput::new("draft c".into(), client, None),
			};

			client.receipts.with(|entries| entries.insert("key".into(), sent));

			let mut reconnect = snapshot(&["a", "b", "c"]);

			reconnect.connection_initializing = true;
			reconnect.work_items[2].codex_thread_id = None;

			client.receive(Event::Snapshot(reconnect));

			assert_eq!(client.draft.get_untracked(), "draft c");

			let mut next = snapshot(&["a", "b", "c"]);

			for i in [0, 2] {
				next.work_items[i].codex_thread_id = Some(format!("replacement-{i}"));
			}

			client.receive(Event::Snapshot(next));

			assert!(client.draft.get_untracked().is_empty());
			assert!(client.composer.current().cwd.is_none());

			client.draft.set("draft c".into());

			accept(client, "c");

			assert_eq!(client.draft.get_untracked(), "draft c");

			client.open("a".into());

			assert!(client.draft.get_untracked().is_empty());
			assert!(client.composer.current().cwd.is_none());

			client.open("b".into());

			assert_eq!(client.draft.get_untracked(), "draft b");
			assert_eq!(client.composer.current().cwd.as_deref(), Some("/tmp/notes"));
		});
	}

	#[test]
	fn an_unsent_image_marks_the_chat_until_the_draft_is_cleared() {
		run(|client| {
			client.receive(Event::Snapshot(snapshot(&["one", "two"])));
			client.open("one".into());

			let mut draft = crate::composer::Draft::default();

			draft.attachments.push(decodex_protocol::AgentAttachmentDto {
				path: decodex_protocol::ConversationWorkingDirectory::new("/tmp/chart.png")
					.unwrap(),
				image: true,
				skill_name: None,
			});
			client.composer.restore(draft);
			client.open("two".into());

			assert!(client.parked.get().chats.contains("one"));

			client.open("one".into());

			assert!(client.composer.has_attachments_or_references());

			client.composer.restore(crate::composer::Draft::default());
			client.draft.set("   ".into());
			client.open("two".into());

			assert!(client.parked.get().chats.is_empty());
		});
	}

	#[test]
	fn parked_new_chats_retain_their_own_text_and_attachment_entries() {
		run(|client| {
			let project = Some("survey".to_owned());

			client.draft.set("Separate unsent draft".into());
			client.new_chat(project.clone());

			assert!(client.parked.get().new_chats.contains(&None));

			let mut draft = crate::composer::Draft::default();

			draft.attachments.push(decodex_protocol::AgentAttachmentDto {
				path: decodex_protocol::ConversationWorkingDirectory::new("/tmp/photo.png")
					.unwrap(),
				image: true,
				skill_name: None,
			});
			client.composer.restore(draft);
			client.open("tides".into());

			assert_eq!(client.parked.get().new_chats.len(), 2);

			client.new_chat(None);

			assert_eq!(client.draft.get(), "Separate unsent draft");
			assert!(!client.composer.has_attachments_or_references());

			client.draft.set(String::new());
			client.new_chat(project);

			assert!(client.draft.get().is_empty());
			assert!(client.composer.has_attachments_or_references());
			assert!(client.parked.get().new_chats.is_empty());
		});
	}

	#[test]
	fn empty_editor_opens_the_new_chat_even_if_the_catalog_lags() {
		run(|client| {
			client.receive(Event::Snapshot(snapshot(&[])));
			client.created_chat("key".into(), "accepted".into(), Some(client.origin()));
			client.receive(Event::Snapshot(snapshot(&[])));

			assert_eq!(client.selected.get_untracked().as_deref(), Some("accepted"));
		});
	}

	#[test]
	fn retrying_another_message_or_returning_to_the_editor_does_not_move_a_draft() {
		for retry in [true, false] {
			run(|client| {
				client.receive(Event::Snapshot(snapshot(&["accepted"])));

				let fresh = (!retry).then(|| client.origin());

				if !retry {
					client.open("accepted".into());
					client.new_chat(None);
				}

				client.draft.set("My separate draft".into());
				client.created_chat("key".into(), "accepted".into(), fresh);
				client.receive(Event::Snapshot(snapshot(&["accepted"])));

				assert!(client.selected.get().is_none());
				assert_eq!(client.draft.get(), "My separate draft");

				let delivered = client.confirmed_input.get().unwrap();

				assert_eq!(delivered.work, "accepted");

				client.open(delivered.work);

				assert!(client.draft.get().is_empty());

				client.travel(false);

				assert_eq!(client.draft.get(), "My separate draft");
			});
		}
	}

	#[test]
	fn accepted_new_chat_survives_older_snapshots_and_preserves_unsent_edits() {
		run(|client| {
			client.receive(Event::Snapshot(snapshot(&[])));
			client.draft.set("New edits".into());

			let sent = Completion::Sent {
				from: client.location(),
				input: super::PendingInput::new("Sent text".into(), client, None),
			};

			client.receipts.with(|entries| entries.insert("key".into(), sent));

			accept(client, "accepted");

			client.receive(Event::Snapshot(snapshot(&[])));

			assert!(client.selected.get_untracked().is_none());
			assert_eq!(client.draft.get_untracked(), "New edits");

			client.receive(Event::Snapshot(snapshot(&["accepted"])));

			assert_eq!(client.selected.get_untracked().as_deref(), Some("accepted"));
			assert!(client.parked.get().new_chats.is_empty());
			assert_eq!(client.draft.get_untracked(), "New edits");

			client.travel(false);

			assert!(client.draft.get_untracked().is_empty());

			client.travel(true);

			assert_eq!(client.draft.get_untracked(), "New edits");
		});
	}
}
