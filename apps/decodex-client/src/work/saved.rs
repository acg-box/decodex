//! Local reply bookmarks. Navigation and quotations never dispatch a command.
use nsh_core::prelude::{
	self, FluentBuilder as _, IntoElement, ParentElement as _, Styled as _, View,
};

use crate::{
	Client, Section, composer,
	timeline::{self, Outline},
	work::{
		self,
		evidence::{self, ItemView},
		keep, overview,
	},
};
use decodex_protocol::{
	AgentTimelineContent, AgentTimelinePage, ClientProfile, DesktopSavedReply, EntityId,
	ItemContextRequest,
};

#[derive(Clone, PartialEq)]
pub(crate) struct Target {
	scope: Scope,
	source: ItemContextRequest,
	pub saved: bool,
}
impl Target {
	pub(crate) fn new(client: Client, thread: &str, turn: &str, item: &str) -> Option<Self> {
		let scope = Scope::current(client)?;

		if scope.thread != thread || turn.is_empty() || item.is_empty() {
			return None;
		}

		let source = evidence::item_request(&scope.work, thread, turn, item)?;
		let saved = client
			.book
			.saved_replies
			.with(|items| items.iter().any(|reply| scope.owns(reply) && reply.source == source));

		Some(Self { scope, source, saved })
	}

	pub(crate) fn focused(client: Client) -> Option<Self> {
		let (thread, turn, item) = prelude::use_context::<Outline>()?.reply()?;

		Self::new(client, &thread, &turn, &item)
	}

	pub(crate) fn label(&self) -> &'static str {
		if self.saved { "Remove from saved replies" } else { "Save reply" }
	}

	fn text(&self, client: Client) -> Option<String> {
		if Scope::current(client).as_ref() != Some(&self.scope) {
			return None;
		}

		client.timeline.with_untracked(|pages| {
			answer(
				pages,
				&self.scope.thread,
				self.source.turn_id.as_str(),
				self.source.item_id.as_str(),
			)
			.map(|(text, truncated)| quoted_text(text, truncated))
		})
	}

	pub(crate) fn toggle(&self, client: Client) {
		let Some(text) = self.text(client) else {
			client
				.chat_error("Open the completed reply in its original chat and try again.".into());

			return;
		};
		let reply = DesktopSavedReply {
			source: self.source.clone(),
			account_id: self.scope.account.clone(),
			project_id: self.scope.project.clone(),
			label: keep::title(&text),
		};

		client.book.set_reply(client, reply, !self.saved);
	}

	pub(crate) fn quote(&self, client: Client) {
		if composer::can_add_context(client) {
			if let Some(text) = self.text(client) {
				client.quote_reply(&text);
			} else {
				client.chat_error("Reopen the completed reply to quote it.".into());
			}
		}
	}
}

// A service restart changes the runtime. Use it to invalidate an open reader,
// while the saved source stays bound to its original profile and account.
#[derive(Clone, PartialEq)]
struct Scope {
	profile: ClientProfile,
	runtime: EntityId,
	account: EntityId,
	project: Option<EntityId>,
	work: String,
	thread: String,
}
impl Scope {
	fn current(client: Client) -> Option<Self> {
		if client.section.get() != Section::Chat
			|| !client.connected.get()
			|| client.browser.is_browsing()
			|| client.browser.reading()
		{
			return None;
		}

		let snapshot = client.snapshot.get()?;
		let work = client.selected.get()?;

		if snapshot.connection_initializing || snapshot.archived_work_ids.contains(&work) {
			return None;
		}

		let chat = snapshot.work_items.iter().find(|w| w.id == work)?;
		let scope = overview::scope(&snapshot, Some(&work), None);

		Some(Self {
			profile: client.profile.get()?,
			runtime: snapshot.runtime_source.clone()?,
			account: client.timeline_mode.with(|mode| mode.account().cloned())?,
			project: scope.project_id().map(EntityId::new).transpose().ok()?,
			thread: chat.codex_thread_id.clone()?,
			work,
		})
	}

	fn owns(&self, reply: &DesktopSavedReply) -> bool {
		reply.account_id == self.account
			&& reply.project_id == self.project
			&& reply.source.work_id.as_str() == self.work
			&& reply.source.thread_id.as_str() == self.thread
	}
}

pub(crate) fn available(client: Client) -> bool {
	Scope::current(client).is_some_and(|scope| {
		client.book.saved_replies.with(|items| items.iter().any(|reply| scope.owns(reply)))
	})
}

pub(super) fn panel(client: Client) -> impl IntoElement {
	let replies = prelude::computed(move || {
		let scope = Scope::current(client)?;
		let entries = client.book.saved_replies.with(|items| {
			items.iter().rev().filter(|reply| scope.owns(reply)).cloned().collect::<Vec<_>>()
		});

		(!entries.is_empty()).then_some((scope, entries))
	});

	prelude::dynamic(move || {
		let (scope, entries) = replies.get()?;

		Some(
			prelude::view()
				.min_w_0()
				.gap(prelude::px(3.))
				.child(work::heading("Saved replies"))
				.children(entries.into_iter().map(|reply| {
					let scope = scope.clone();

					work::disclosure(reply.label.clone(), false, move || {
						reader(client, scope.clone(), reply.clone())
					})
				})),
		)
	})
}

fn reader(client: Client, scope: Scope, reply: DesktopSavedReply) -> View {
	let current = prelude::computed(move || {
		(Scope::current(client).as_ref() == Some(&scope)
			&& client.book.saved_replies.with(|items| items.contains(&reply)))
		.then(|| (scope.profile.clone(), reply.clone()))
	});
	let source = prelude::resource(
		move || current.get(),
		|(profile, reply), _| evidence::read_item(profile, reply.source, ItemView::SavedReply),
	);

	prelude::view().gap(prelude::px(4.)).child(prelude::dynamic(move || {
		let (_, reply) = current.get()?;
		let content = if source.loading() {
			work::note("Reading the original reply…").into_element()
		} else {
			source.with(|result| match result {
				Some((text, truncated)) => prelude::view()
					.when(*truncated, |v| v.child(work::note("Only an excerpt is available.")))
					.child(timeline::response(text))
					.into_element(),
				None => work::actions()
					.child(work::note("The original reply is unavailable."))
					.child(work::action("Retry", move || source.refetch()))
					.into_element(),
			})
		};
		let buttons = work::actions()
			.child(prelude::dynamic(move || {
				if source.loading() || !composer::can_add_context(client) {
					return None;
				}

				let truncated = source.with(|v| v.map(|(_, t)| *t))?;
				let label = if truncated { "Quote excerpt in draft" } else { "Quote in draft" };

				Some(work::action(label, move || {
					if current.get().is_some()
						&& composer::can_add_context(client)
						&& let Some((text, truncated)) = source.get()
					{
						client.quote_reply(&quoted_text(&text, truncated));
					}
				}))
			}))
			.child(work::action("Remove from saved replies", move || {
				if current.get().is_some() {
					client.book.set_reply(client, reply.clone(), false);
				}
			}));

		Some(prelude::view().gap(prelude::px(4.)).child(buttons).child(content))
	}))
}

fn quoted_text(text: &str, truncated: bool) -> String {
	if truncated { format!("{text}\n… (excerpt)") } else { text.into() }
}

// Page boundaries can split a reply from its terminal event. The same turn
// identifier in another Assistant context must not qualify the current reply.
fn answer<'a>(
	pages: &'a [AgentTimelinePage],
	thread: &'a str,
	turn: &str,
	item: &str,
) -> Option<(&'a str, bool)> {
	if item.is_empty() {
		return None;
	}

	let terminal = pages
		.iter()
		.rev()
		.filter(|page| page.thread_id == thread && page.turn_source(turn) == Some(thread))
		.find_map(|page| page.terminal_turns.get(turn));
	let completed = terminal.map_or_else(
		|| {
			timeline::own_entries(pages, thread).rev().any(|entry| {
				matches!(entry,AgentTimelineContent::TurnBoundary {turn_id, completed:true,status,..}
				if turn == turn_id && status.as_deref().is_none_or(|s| s == "completed"))
			})
		},
		|state| state.status == "completed",
	);

	if !completed {
		return None;
	}

	timeline::own_entries(pages, thread).rev().find_map(|entry| match entry {
		AgentTimelineContent::Item {
			turn_id,
			item_id,
			kind,
			phase,
			text,
			truncated,
			activity: None,
			..
		} if turn == turn_id
			&& item == item_id
			&& kind == "agentMessage"
			&& phase.as_deref().is_none_or(|phase| phase == "final_answer")
			&& !text.trim().is_empty() =>
			Some((text.as_str(), *truncated)),
		_ => None,
	})
}

#[cfg(test)]
mod tests {
	use serde_json::Value;

	use crate::{
		client::tests,
		requests,
		timeline::Mode,
		work::saved::{
			self, AgentTimelinePage, ClientProfile, DesktopSavedReply, EntityId, Target,
		},
	};
	use decodex_core::{DecodexClientConfig, DecodexRoot};

	fn page(thread: &str, entries: Value) -> AgentTimelinePage {
		serde_json::from_value(
			serde_json::json!({"thread_id":thread,"weather":{},"entries":entries}),
		)
		.unwrap()
	}

	fn message(id: &str, phase: &str) -> Value {
		serde_json::json!({"type":"item","kind":"agentMessage","item_id":id,"turn_id":"same","phase":phase,
               "text":id,"attachments":[],"truncated":false})
	}

	#[test]
	fn a_regular_chat_can_quote_its_own_saved_reply_without_assigning_a_task() {
		tests::run(|client| {
			let home = tempfile::tempdir().unwrap();
			let root = DecodexRoot::from_home(home.path().canonicalize().unwrap()).unwrap();

			DecodexClientConfig::load_or_initialize_local(&root.paths()).unwrap();

			client.profile.set(Some(ClientProfile::load(root.as_path(), None).unwrap()));
			client.connected.set(true);

			let mut state = tests::snapshot(&["visit", "other"]);

			assert!(state.agents.is_empty());

			client.snapshot.set(Some(state.clone().into()));
			client.selected.set(Some("visit".into()));

			let account = EntityId::new("guide").unwrap();

			client.timeline_mode.set(Mode::Timeline(account.clone()));
			client.timeline.set(vec![page("thread-visit", serde_json::json!([
				{"position":1,"content":message("answer","final_answer")},
				{"position":2,"content":{"type":"turn_boundary","turn_id":"same","completed":true,"status":"completed"}}
			]))].into());

			let target = || Target::new(client, "thread-visit", "same", "answer");
			let initial = target().unwrap();

			assert_eq!(initial.label(), "Save reply");

			client.draft.set("Check the museum hours".into());
			client.book.saved_replies.set(vec![DesktopSavedReply {
				account_id: account.clone(),
				project_id: None,
				source: initial.source.clone(),
				label: "Museum comparison".into(),
			}]);

			assert!(saved::available(client));
			assert_eq!(client.draft.get(), "Check the museum hours");

			let saved = target().unwrap();

			assert!(saved.saved);

			check_quote_with_pending_question(client, &saved);

			client.selected.set(Some("other".into()));

			assert!(!saved::available(client));
			assert!(target().is_none());

			client.selected.set(Some("visit".into()));
			client.timeline_mode.set(Mode::Timeline(EntityId::new("another").unwrap()));

			assert!(!saved::available(client));
			assert!(saved.text(client).is_none());

			client.timeline_mode.set(Mode::Timeline(account));

			state.runtime_source = Some(EntityId::new("restarted").unwrap());

			client.snapshot.set(Some(state.clone().into()));

			assert!(saved.text(client).is_none());
			assert!(target().unwrap().saved);

			state.projects.push(decodex_protocol::ProjectDto {
				id: "second".into(),
				name: "Second project".into(),
				directory: "/second".into(),
				native_project_id: None,
				lead_agent_id: None,
				agent_ids: vec!["visit".into()],
			});
			client.snapshot.set(Some(state.clone().into()));

			assert!(!saved::available(client));

			state.projects.clear();

			state.work_items[0].codex_thread_id = Some("rebound".into());

			client.snapshot.set(Some(state.clone().into()));

			assert!(!saved::available(client));

			state.work_items[0].codex_thread_id = Some("thread-visit".into());

			state.archived_work_ids.insert("visit".into());
			client.snapshot.set(Some(state.into()));

			assert!(!saved::available(client));
			assert!(target().is_none());
		});
	}

	fn check_quote_with_pending_question(client: crate::Client, saved: &Target) {
		client.history.set(Some(
			decodex_protocol::AgentHistoryResult::Available {
				missing_folder: None,
				expired_question_ids: vec![],
				questions_truncated: false,
				questions_recovering: false,
				misalignment: None,
				usage: None,
				has_more: false,
				next_before: None,
				live: vec![],
				entries: vec![],
				questions: vec![decodex_protocol::AgentAsyncQuestionDto {
					arrived_live: true,
					id: decodex_protocol::agent_async_question_id("station", 0),
					title: "Which station?".into(),
					options: vec!["Harbor".into()],
				}],
			}
			.into(),
		));

		assert!(requests::question(client).is_some());

		saved.quote(client);

		assert!(matches!(
			client.chat_alert.get(),
			Some(crate::client::ChatAlert::Confirmed { .. })
		));

		saved.quote(client);

		assert!(requests::question(client).is_some());

		client.history.set(None);

		assert_eq!(client.draft.get(), "Check the museum hours\n\n> answer\n\n");
		assert!(client.work_draft.get().is_none());
		assert!(client.pending.get().is_none());
		assert!(!client.busy.get());
	}

	#[test]
	fn only_a_completed_public_answer_in_the_selected_context_can_be_saved() {
		let mut pages = vec![
			page(
				"parent",
				serde_json::json!([
					{"position":1,"content":message("answer","final_answer")},
					{"position":2,"content":message("progress","commentary")},
					{"position":3,"content":message("foreign","final_answer")}
				]),
			),
			page(
				"parent",
				serde_json::json!([{"position":4,"content":{"type":"turn_boundary","turn_id":"same","completed":true,"status":"completed"}}]),
			),
		];

		pages[0].source_threads.insert(3, "elsewhere".into());

		assert_eq!(saved::answer(&pages, "parent", "same", "answer"), Some(("answer", false)));
		assert_eq!(saved::answer(&pages, "parent", "same", "foreign"), None);
		assert_eq!(saved::answer(&pages, "parent", "same", "progress"), None);
		assert_eq!(saved::answer(&pages, "elsewhere", "same", "answer"), None);
		assert_eq!(saved::answer(&pages, "parent", "same", "missing"), None);
		assert_eq!(saved::answer(&pages, "parent", "other", "answer"), None);

		pages[1].source_threads.insert(4, "elsewhere".into());

		assert_eq!(saved::answer(&pages, "parent", "same", "answer"), None);

		pages[1] = serde_json::from_value(
			serde_json::json!({"thread_id":"parent","weather":{},"entries":[],
            "terminal_turns":{"same":{"status":"interrupted"}}}),
		)
		.unwrap();

		assert_eq!(saved::answer(&pages, "parent", "same", "answer"), None);

		pages[1].terminal_turns.get_mut("same").unwrap().status = "completed".into();

		assert_eq!(saved::answer(&pages, "parent", "same", "answer"), Some(("answer", false)));
	}
}
