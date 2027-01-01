//! An explicit palette action checks a bounded page of saved chats, newest first.
//! Reuse Find's local, ownership-checked request. Never search the whole Codex catalog.
use std::rc::Rc;

use futures_util::{StreamExt as _, stream};
use nsh_base::{CommandItem, text_view::Parser};
use nsh_core::prelude::{self, Memo, Owner, Signal, Spawned, Stored};
use tokio::sync::Semaphore;

use crate::{
	sidebar::search::{self, Chat, Client, model},
	tabs::find,
};
use decodex_protocol::{
	AgentClient, AgentSnapshotDto, ClientProfile, ConversationMatch, ConversationMatches,
	ConversationSearchMatcher, EntityId, WireText,
};

const PAGE: usize = 24;
const PARALLEL: usize = 4;

// A dispatched occurrence read has no native cancel method. Keep its permit until the
// transport finishes, even if a new query has already disposed of the palette task.
static READS: Semaphore = Semaphore::const_new(PARALLEL);

#[derive(Clone, Copy)]
pub(super) struct Search {
	owner: Owner,
	scope: Memo<Option<Rc<Scope>>>,
	chats: Memo<Rc<Vec<Target>>>,
	reads: Signal<Vec<Read>>,
	task: Stored<Option<Spawned<()>>>,
	client: Client,
}
impl Search {
	pub(super) fn new(client: Client) -> Self {
		let source = super::super::source(client);
		let chats = prelude::computed(move || {
			Rc::new(client.snapshot.with(|s| s.as_deref().map(targets).unwrap_or_default()))
		});
		let scope = prelude::computed(move || {
			let (profile, runtime) = source.get()?;
			let term = client.search_query.get();
			let term = term.trim();

			if term.is_empty() || term.len() > 512 || chats.with(|v| v.is_empty()) {
				return None;
			}

			Some(Rc::new(Scope {
				profile,
				runtime: runtime?,
				term: WireText::new(term).ok()?,
				chats: chats.get(),
			}))
		});
		let reads = prelude::signal(Vec::new());
		let task = prelude::stored(None::<Spawned<()>>);

		// The palette owns the pending stream, not the detached transport calls. Editing
		// the term, losing a binding or switching connections stops further dispatch.
		prelude::effect(move || {
			scope.get();

			if let Some(active) = task.replace(None) {
				active.cancel();
			}

			reads.set(Vec::new());
		});

		Self { owner: Owner::current(), scope, chats, reads, task, client }
	}

	pub(super) fn choices(self, mut local: Vec<CommandItem>) -> Vec<CommandItem> {
		let term = self.client.search_query.get();

		if term.trim().is_empty() {
			return local;
		}

		let mut fallback = local.is_empty() && self.client.connected.get();

		if let Some(scope) = self.scope.get() {
			if self.reads.with(Vec::is_empty) {
				offer_search(&mut local);
			} else {
				let mut found = self.reads.with(|reads| matches(&scope.chats, reads));
				let loading = self.reads.with(|r| r.contains(&Read::Pending));

				if loading {
					return found;
				}

				fallback &= self.reads.with(|reads| {
					reads.len() == scope.chats.len() && reads.iter().all(|r| *r == Read::Miss)
				});

				found.extend(local);

				local = found;
			}
		} else if local.is_empty() && !self.chats.with(|v| v.is_empty()) {
			let reason = if term.trim().len() > 512 {
				"Use a shorter phrase to search messages."
			} else {
				"Message search is unavailable."
			};

			local.push(CommandItem::new("messages-status", reason).disabled(true));
		}

		// A second, separate action can send the term to the native title catalog.
		if fallback {
			local.push(CommandItem::new("native-search", "Search Codex titles"));
		}

		local
	}

	pub(super) fn select(self, owner: Owner, id: &str) -> bool {
		if matches!(id, "messages" | "messages-more" | "messages-retry") {
			if let Some(scope) = self.scope.get_untracked() {
				self.start(scope, id == "messages-retry");
			}

			return true;
		}

		let Some(work) = id.strip_prefix("message:") else { return false };
		let Some(scope) = self.scope.get_untracked() else { return true };
		let Some(i) = scope.chats.iter().position(|t| t.work.as_str() == work) else { return true };

		if let Some(Read::Hit { message, .. }) =
			self.reads.with_untracked(|rows| rows.get(i).cloned())
			&& message.thread_id == scope.chats[i].thread
		{
			owner.run(|| {
				self.client.open(work.to_owned());

				find::open_match(self.client, scope.term.as_str(), message);
			});
		}

		true
	}

	fn start(self, scope: Rc<Scope>, retry: bool) {
		let mut slots = Vec::new();

		self.reads.update(|rows| slots = batch(rows, scope.chats.len(), retry));

		if slots.is_empty() {
			return;
		}

		let task = self.owner.run(|| {
			prelude::spawn(async move {
				// Keep results in chat order by slot, but let other accounts make
				// progress while one thread is slow or inaccessible.
				let mut pages = stream::iter(slots)
					.map(|slot| {
						let scope = &scope;

						async move { (slot, read(scope, slot).await) }
					})
					.buffer_unordered(PARALLEL);

				while let Some((slot, result)) = pages.next().await {
					if !self.client.search.get_untracked()
						|| self.scope.get_untracked().as_ref() != Some(&scope)
					{
						break;
					}

					self.reads.update(|rows| rows[slot] = result);
				}
			})
		});

		if let Some(previous) = self.task.replace(Some(task)) {
			previous.cancel();
		}
	}
}

#[derive(Clone, PartialEq)]
struct Target {
	work: EntityId,
	thread: EntityId,
	title: String,
}

#[derive(Clone, PartialEq)]
struct Scope {
	profile: ClientProfile,
	runtime: EntityId,
	term: WireText,
	chats: Rc<Vec<Target>>,
}

#[derive(Clone, PartialEq)]
enum Read {
	Pending,
	Miss,
	Hit { message: Rc<ConversationMatch>, preview: String },
	Failed,
}
impl Read {
	fn from_page(thread: &EntityId, term: &str, page: Option<ConversationMatches>) -> Self {
		let Some(page) = page else { return Self::Failed };

		// Codex returns occurrences in chronological order. Preview and reveal the
		// same recent edit without walking extra pages for every saved chat.
		if page.data.iter().any(|hit| hit.thread_id != *thread) {
			return Self::Failed;
		}

		match page.data.into_iter().next_back() {
			Some(hit) => Self::Hit { preview: preview(term, &hit.snippet), message: Rc::new(hit) },
			None if page.next_cursor.is_none() => Self::Miss,
			_ => Self::Failed,
		}
	}
}

fn targets(snapshot: &AgentSnapshotDto) -> Vec<Target> {
	let mut chats = model::conversations(snapshot);

	Chat::sort(&mut chats, false);

	chats
		.into_iter()
		.filter_map(|chat| {
			Some(Target {
				work: EntityId::new(chat.id).ok()?,
				thread: EntityId::new(chat.thread?).ok()?,
				title: chat.title,
			})
		})
		.collect()
}

// Markdown can hide the literal query in a link destination, markup or code.
// Only the palette label is shortened. Keep the native match intact for Find.
fn preview(term: &str, snippet: &str) -> String {
	let matcher = ConversationSearchMatcher::new(term, Default::default());
	let plain = Parser::new().markdown(snippet).plain_text();
	let (mut line, range) = match matcher.find(&plain) {
		Some(range) => (plain, Some(range)),
		None => (snippet.to_owned(), matcher.find(snippet)),
	};

	// Leave space for the matching words beside the chat title in a narrow row.
	if let Some(range) = range
		&& let Some((start, _)) = line[..range.start].char_indices().rev().nth(11)
		&& start > 0
	{
		line.replace_range(..start, "…");
	}

	if term.contains(['\r', '\n']) { line } else { line.trim().replace(['\r', '\n'], " ") }
}

fn offer_search(local: &mut Vec<CommandItem>) {
	// Keep Return on the best title or command. One Down always reaches message
	// search, even with many matching titles. Start grouped results after this pair.
	if let Some(best) = local.first_mut() {
		best.group = None;
	}

	local.insert(local.len().min(1), CommandItem::new("messages", "Search chat messages"));
}

fn batch(rows: &mut Vec<Read>, total: usize, retry: bool) -> Vec<usize> {
	if rows.contains(&Read::Pending) {
		return Vec::new();
	}
	if retry {
		let failed: Vec<_> = rows
			.iter()
			.enumerate()
			.filter_map(|(i, r)| (*r == Read::Failed).then_some(i))
			.take(PAGE)
			.collect();

		for &slot in &failed {
			rows[slot] = Read::Pending;
		}

		failed
	} else {
		let start = rows.len();

		rows.resize(total.min(start + PAGE), Read::Pending);

		(start..rows.len()).collect()
	}
}

fn matches(chats: &[Target], reads: &[Read]) -> Vec<CommandItem> {
	let mut rows = Vec::new();
	let mut pending = 0;
	let mut failed = 0;

	for (chat, result) in chats.iter().zip(reads) {
		match result {
			Read::Pending => pending += 1,
			Read::Failed => failed += 1,
			Read::Miss => {},
			Read::Hit { message, preview } =>
				if message.thread_id == chat.thread {
					rows.push(
						search::entry(
							format!("message:{}", chat.work.as_str()),
							preview.clone(),
							chat.title.clone(),
						)
						.group("Messages"),
					);
				},
		}
	}

	if pending > 0 {
		let status = format!("Searching messages ({} of {})…", reads.len() - pending, chats.len());

		rows.push(CommandItem::new("messages-status", status).disabled(true));
	} else {
		if failed > 0 {
			let noun = if failed == 1 { "chat" } else { "chats" };

			rows.push(CommandItem::new(
				"messages-retry",
				format!("Retry message search ({failed} {noun} unavailable)"),
			));
		}
		if reads.len() < chats.len() {
			rows.push(CommandItem::new(
				"messages-more",
				format!("Search older chats ({} remaining)", chats.len() - reads.len()),
			));
		}
		if rows.is_empty() {
			rows.push(CommandItem::new("messages-status", "No matching messages.").disabled(true));
		}
	}

	rows
}

async fn read(scope: &Scope, slot: usize) -> Read {
	let target = &scope.chats[slot];
	let work = target.work.clone();
	let thread = target.thread.clone();
	let term = scope.term.clone();
	let profile = scope.profile.clone();
	let Ok(permit) = READS.acquire().await else { return Read::Failed };
	let result = crate::background(async move {
		let _permit = permit;

		AgentClient::new(profile).search_conversation(work, thread, term, None).await
	})
	.await
	.ok()
	.and_then(Result::ok)
	.flatten();

	Read::from_page(&target.thread, scope.term.as_str(), result)
}

#[cfg(test)]
mod tests {
	use nsh_core::element;

	use crate::{
		client::tests::{self},
		sidebar::{
			search,
			search::messages::{
				self, ClientProfile, ConversationMatch, ConversationMatches, EntityId, PAGE, Rc,
				Read, Search, WireText,
			},
		},
	};
	use decodex_core::{DecodexClientConfig, DecodexRoot};

	fn page(thread: &str, snippet: &str) -> ConversationMatches {
		ConversationMatches {
			data: vec![ConversationMatch {
				thread_id: EntityId::new(thread).expect("fixture thread"),
				turn_id: WireText::new("turn").expect("fixture turn"),
				item_id: WireText::new("reply").expect("fixture item"),
				snippet: snippet.into(),
			}],
			next_cursor: None,
		}
	}

	#[test]
	fn the_preview_and_find_anchor_follow_the_last_match_in_the_native_page() {
		let thread = EntityId::new("thread-a").unwrap();
		let mut result = page(thread.as_str(), "Saturday invitation");
		let mut edit = result.data[0].clone();

		edit.item_id = WireText::new("revised").unwrap();
		edit.snippet = "Sunday **invitation**".into();

		result.data.push(edit.clone());

		let Read::Hit { message, preview } =
			Read::from_page(&thread, "invitation", Some(result.clone()))
		else {
			panic!("missing revision")
		};

		assert_eq!(preview, "Sunday invitation");
		assert_eq!(*message, edit);

		result.data[0].thread_id = EntityId::new("other").unwrap();

		assert!(matches!(Read::from_page(&thread, "invitation", Some(result)), Read::Failed));
	}

	#[test]
	fn readable_previews_keep_the_native_message_and_literal_search_term() {
		let thread = EntityId::new("thread-a").unwrap();
		let raw = "The tidal range is **2.4 m** today.";
		let Read::Hit { message, preview: label } =
			Read::from_page(&thread, "TIDAL RANGE", Some(page(thread.as_str(), raw)))
		else {
			panic!("expected a saved message");
		};

		assert_eq!(label, "The tidal range is 2.4 m today.");
		assert_eq!(message.snippet, raw);
		assert_eq!(messages::preview("潮汐", "**潮汐**记录"), "潮汐记录");
		assert_eq!(messages::preview("chart", "[Chart](https://harbor.test)"), "Chart");

		for (term, text) in [
			("**2.4 m**", "Rise **2.4 m**"),
			("https://harbor.test", "[Chart](https://harbor.test)"),
			("`x + 1`", "Use `x + 1` here"),
		] {
			assert_eq!(messages::preview(term, text), text);
		}

		assert!(messages::preview("x  +  y", "Code `x  +  y`").contains("x  +  y"));
	}

	#[test]
	fn message_search_is_one_arrow_from_the_best_match_even_in_a_long_list() {
		let mut empty = vec![];

		messages::offer_search(&mut empty);

		assert_eq!(empty[0].id, "messages");

		for term in ["a", "潮", "tidal range", &"观察".repeat(80)] {
			let mut items = (0..50)
				.map(|i| {
					search::entry(format!("chat:{i}"), format!("{term} {i}"), "Chats")
						.group("Chats")
				})
				.collect::<Vec<_>>();

			items.push(search::entry("new", "New chat", term.to_owned()).group("Commands"));

			let mut items = super::super::filtered(term, items);
			let original = items.iter().map(|item| item.id.clone()).collect::<Vec<_>>();

			messages::offer_search(&mut items);

			assert_eq!(items[0].id, "chat:0");
			assert_eq!(items[1].id, "messages");
			assert_eq!(items[1].label, "Search chat messages");
			assert!(items[0].group.is_none() && items[1].group.is_none());
			assert_eq!(items[2].group.as_deref(), Some("Chats"));
			assert_eq!(items.last().unwrap().group.as_deref(), Some("Commands"));

			items.remove(1);

			assert!(items.iter().map(|item| &item.id).eq(original.iter()));
		}
	}

	#[test]
	fn only_visible_bound_chats_enter_the_newest_first_search() {
		let mut data = tests::snapshot(&[
			"first",
			"second",
			"archived",
			"side",
			"child",
			"assistant",
			"draft",
		]);

		data.work_items[1].updated_at_micros = 2;

		data.archived_work_ids.insert("archived".into());
		data.side_chat_sources.insert("side".into(), "first".into());

		data.work_items[4].parent_goal_id = Some("first".into());
		data.assistant.agent_id = Some("assistant".into());
		data.work_items[6].codex_thread_id = None;

		let eligible = messages::targets(&data);

		assert_eq!(
			eligible.iter().map(|t| t.thread.as_str()).collect::<Vec<_>>(),
			["thread-second", "thread-assistant", "thread-first"]
		);
	}

	#[test]
	fn another_page_or_retry_only_checks_the_requested_chats() {
		let mut rows = Vec::new();
		let total = PAGE + 2;

		assert_eq!(messages::batch(&mut rows, total, false), (0..PAGE).collect::<Vec<_>>());
		assert!(messages::batch(&mut rows, total, false).is_empty());

		rows.fill(Read::Miss);

		rows[3] = Read::Failed;

		assert_eq!(messages::batch(&mut rows, total, false), [PAGE, PAGE + 1]);

		rows[PAGE] = Read::Miss;
		rows[PAGE + 1] = Read::Failed;

		assert_eq!(messages::batch(&mut rows, total, true), [3, PAGE + 1]);
		assert!(messages::batch(&mut rows, total, true).is_empty());
	}

	#[test]
	fn a_slow_chat_does_not_hide_other_hits_or_reorder_the_final_list() {
		let chats = messages::targets(&tests::snapshot(&["a", "b"]));
		let read = |slot: usize| {
			let thread = &chats[slot].thread;

			Read::from_page(thread, "harbor", Some(page(thread.as_str(), "Harbor walk")))
		};
		let rows = messages::matches(&chats, &[Read::Pending, read(1)]);

		assert_eq!(rows[0].id, "message:b");
		assert_eq!(rows[1].id, "messages-status");
		assert!(rows[1].disabled);

		let rows = messages::matches(&chats, &[read(0), read(1)]);

		assert_eq!(rows[0].id, "message:a");
		assert_eq!(rows[1].id, "message:b");
	}

	#[test]
	fn a_failed_or_foreign_result_is_never_a_miss_or_a_visible_excerpt() {
		let chats = messages::targets(&tests::snapshot(&["a", "b", "c"]));
		let phrase = "观察记录";
		let message = page("thread-a", "I copied the pages of the field notebook.\n潮汐观察记录");
		let rows = vec![
			Read::from_page(&chats[0].thread, phrase, Some(message)),
			Read::from_page(&chats[1].thread, phrase, Some(page("foreign", "private"))),
			Read::from_page(&chats[2].thread, phrase, None),
		];
		let choices = messages::matches(&chats, &rows);

		assert_eq!(choices.len(), 2);
		assert_eq!(choices[0].id, "message:a");
		assert!(choices[0].label.ends_with("潮汐观察记录"));
		assert!(!choices[0].label.contains('\n'));
		assert_eq!(choices[1].id, "messages-retry");
		assert!(choices[1].label.contains("2 chats"));
		assert!(!format!("{choices:?}").contains("private"));

		let none = messages::matches(&chats, &vec![Read::Miss; chats.len()]);

		assert_eq!(none.len(), 1);
		assert!(none[0].disabled);
		assert_eq!(none[0].label, "No matching messages.");
	}

	#[test]
	fn typing_does_not_search_and_edits_or_rebinding_discard_old_results() {
		let home = tempfile::TempDir::new_in("/private/tmp").expect("fixture home");
		let root = DecodexRoot::from_home(home.path()).expect("fixture root");

		DecodexClientConfig::load_or_initialize_local(&root.paths()).expect("fixture config");

		let profile = ClientProfile::load(root.as_path(), None).expect("fixture profile");

		tests::run(|client| {
			let mut data = tests::snapshot(&["a"]);

			client.snapshot.set(Some(Rc::from(data.clone())));
			client.profile.set(Some(profile));
			client.connected.set(true);
			client.search.set(true);

			let (owner, search) = element::create_root(|| Search::new(client));

			client.search_query.set("Baixa".into());

			let choices = search.choices(Vec::new());

			assert_eq!(choices[0].id, "messages");
			assert_eq!(choices[1].id, "native-search");
			assert_eq!(
				search.choices(vec![search::entry("chat:a", "Baixa", "Chats")])[0].id,
				"chat:a"
			);
			assert!(search.task.with(|task| task.is_none()));

			let old = Read::from_page(
				&EntityId::new("thread-a").expect("thread"),
				"Baixa",
				Some(page("thread-a", "Baixa")),
			);

			search.reads.set(vec![old.clone()]);

			let matches = search.choices(Vec::new());

			assert_eq!(matches.len(), 1);
			assert_eq!(matches[0].id, "message:a");

			for state in [Read::Pending, Read::Failed] {
				search.reads.set(vec![state]);

				assert!(search.choices(Vec::new()).iter().all(|row| row.id != "native-search"));
			}

			search.reads.set(vec![Read::Miss]);

			assert_eq!(search.choices(Vec::new())[1].id, "native-search");
			assert!(
				search
					.choices(vec![search::entry("chat:a", "Baixa", "Chats")])
					.iter()
					.all(|row| row.id != "native-search")
			);

			client.search_query.set("潮汐观察记录".into());

			assert!(search.reads.get().is_empty());

			search.reads.set(vec![old.clone()]);

			data.runtime_source = Some(EntityId::new("other").expect("runtime"));

			client.snapshot.set(Some(Rc::from(data.clone())));

			assert!(search.reads.get().is_empty());

			search.reads.set(vec![old]);

			data.work_items[0].codex_thread_id = Some("new".into());

			client.snapshot.set(Some(Rc::from(data)));

			assert!(search.reads.get().is_empty());
			assert!(search.select(owner, "message:a"));
			assert!(client.selected.get().is_none());

			client.connected.set(false);

			assert!(search.choices(Vec::new()).iter().all(|item| item.disabled));

			owner.dispose();
		});
	}
}
