//! Join native and streamed items by exact source. A position can name several boundaries.
//! The native pages are projected once. Token updates replace only the matching live rows.
use std::{
	collections::{HashMap, HashSet},
	mem,
	rc::Rc,
};

use crate::{
	composer::voice::history::{self, Conversation, Disposition, History},
	timeline::batches,
};
use decodex_protocol::{
	AgentActivityDto, AgentAnswerPair, AgentCollaborationDto, AgentHistoryEntryDto,
	AgentHistoryResult, AgentLiveMessageDto, AgentLiveMessageKind, AgentTimelineAttachment,
	AgentTimelineContent, AgentTimelinePage, AgentTurnTimingDto, AgentTurnUsageDto,
	work::WorkTurnLink,
};

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) struct Turn {
	pub thread: String,
	pub turn: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Metrics {
	pub started_at_micros: Option<i64>,
	pub completed_at_micros: Option<i64>,
	pub duration_ms: Option<u64>,
	pub usage: Option<AgentTurnUsageDto>,
	pub timing: Option<AgentTurnTimingDto>,
	pub work_links: Vec<WorkTurnLink>,
	pub status: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Item {
	pub key: Key,
	pub kind: Kind,
	pub text: String,
	pub truncated: bool,
	pub streaming: bool,
	pub label: String,
	pub attachments: Vec<AgentTimelineAttachment>,
	pub answers: Rc<[AgentAnswerPair]>,
	pub activity: Option<Box<AgentActivityDto>>,
	pub collaboration: Option<Rc<AgentCollaborationDto>>,
	pub separated: bool,
	pub metrics: Option<Box<Metrics>>,
	pub voice: Option<Rc<Conversation>>,
}
impl Item {
	pub(super) fn new(key: Key, kind: Kind, text: &str) -> Self {
		Self {
			key,
			kind,
			text: text.to_owned(),
			truncated: false,
			streaming: false,
			label: String::new(),
			attachments: Vec::new(),
			answers: Rc::default(),
			activity: None,
			collaboration: None,
			separated: false,
			metrics: None,
			voice: None,
		}
	}

	fn conversation(key: Key, call: Rc<Conversation>) -> Self {
		Self { voice: Some(call), ..Self::new(key, Kind::Notice, "") }
	}

	pub(super) fn native(thread: &str, content: &AgentTimelineContent) -> Option<Self> {
		let AgentTimelineContent::Item {
			answers,
			turn_id,
			item_id,
			kind,
			phase,
			text,
			truncated,
			attachments,
			activity,
			collaboration,
			..
		} = content
		else {
			return None;
		};
		let key =
			Key::Native(Turn { thread: thread.into(), turn: turn_id.clone() }, item_id.clone());
		let role = native_kind(kind, phase.as_deref(), activity.is_some());
		let mut item = Self::new(key, role, text);

		item.answers = Rc::from(answers.as_slice());

		if kind == "userMessage"
			&& attachments.is_empty()
			&& let Some(value) = history::handoff(text)
		{
			item.text = value;
		}
		if role == Kind::Notice {
			item.label.clone_from(kind);
		} else if kind == "workAssignment" {
			item.label = "Task".into();
		} else if kind == "sleep" {
			item.label = "Wait".into();
		}

		item.activity = activity.clone().map(Box::new);
		item.collaboration = collaboration.clone().map(Rc::new);
		item.truncated = *truncated;

		item.attachments.clone_from(attachments);

		if role == Kind::User {
			for part in &mut item.attachments {
				if matches!(part.kind.as_str(), "localImage" | "image")
					&& (part.label.trim().is_empty()
						|| part.label.contains(['/', '\\', ':'])
						|| part.label.chars().any(char::is_control))
				{
					part.label = "Image".into();
				}
			}
		}

		Some(item)
	}

	fn from_history(entry: &AgentHistoryEntryDto) -> Self {
		let key = match &entry.native_source {
			Some(source) => Key::Native(
				Turn { thread: source.thread_id.clone(), turn: source.turn_id.clone() },
				source.item_id.clone(),
			),
			None => Key::Local(entry.id),
		};
		let kind = match entry.kind.as_str() {
			"user" | "unsent_input" => Kind::User,
			"instruction" | "work_assignment" => Kind::Task,
			"assistant" | "partial_answer" => Kind::Answer,
			"partial_plan" => Kind::Plan,
			_ if entry.activity.is_some() => Kind::Tool,
			_ => Kind::Notice,
		};
		let mut item = Self::new(key, kind, &entry.text);

		item.answers = Rc::from(entry.answers.as_slice());
		item.activity = entry.activity.clone().map(Box::new);

		match entry.kind.as_str() {
			"assistant" => {
				item.metrics = Some(Box::new(Metrics {
					duration_ms: entry.duration_ms,
					usage: entry.usage.clone(),
					..Metrics::default()
				}));
			},
			"work_assignment" => item.label = "Task queued".into(),
			"capacity_retry_pending" => item.label = "Automatic retry".into(),
			"partial_answer" => item.label = "Unfinished response".into(),
			"partial_plan" => item.label = "Unfinished plan".into(),
			_ => {},
		}

		item
	}

	pub(super) fn step(&self) -> bool {
		matches!(self.kind, Kind::Tool | Kind::Plan | Kind::Reasoning | Kind::Comment)
	}

	pub(super) fn quiet_tool(&self) -> Option<&Turn> {
		let Key::Native(turn, _) = &self.key else { return None };
		let activity = self.activity.as_ref()?;

		(self.kind == Kind::Tool
			&& self.attachments.is_empty()
			&& matches!(activity.status.as_str(), "completed" | "exited")
			&& matches!(
				activity.kind.as_str(),
				"commandExecution" | "fileChange" | "mcpToolCall" | "dynamicToolCall" | "webSearch"
			))
		.then_some(turn)
	}
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Row {
	pub key: Key,
	pub body: Body,
	pub compact: bool,
}
impl Row {
	fn message(item: Rc<Item>, previous: Option<&Self>) -> Self {
		let compact = previous.is_some_and(|previous| match (&previous.body, &item.key) {
			(Body::Steps(_), _) => item.kind == Kind::Answer,
			(Body::Tools { .. }, _) => item.step(),
			(Body::Message(prior), Key::Outcome(turn)) if item.kind == Kind::Notice =>
				matches!(&prior.key, Key::Native(previous, _) if previous == turn && matches!(prior.kind, Kind::Answer | Kind::Plan)),
			(Body::Message(prior), Key::Native(turn, _)) if prior.step() =>
				matches!(&prior.key, Key::Native(previous, _) if previous == turn),
			_ => false,
		});

		Self { key: item.key.clone(), body: Body::Message(item), compact }
	}
}

#[derive(Debug, Default, PartialEq)]
pub(super) struct Saved {
	pub rows: Vec<Rc<Row>>,
	pub closed: HashSet<Turn>,
	local_answers: HashSet<String>,
	pub cursor: Option<String>,
	pub limited: bool,
}
impl Saved {
	pub fn read(
		pages: &[AgentTimelinePage],
		history: Option<&AgentHistoryResult>,
		active_session: Option<&str>,
	) -> Self {
		let mut native = Native::default();
		let voice = History::new(pages, history, active_session);

		for page in pages {
			native.read(page, &voice);
		}
		for page in pages {
			native.add_observations(page);
		}

		let mut saved = native.finish();

		saved.cursor = pages.first().and_then(|p| p.next_cursor.clone());

		if let Some(AgentHistoryResult::Available { entries, has_more, .. }) = history {
			let fallback = pages.is_empty();

			saved.limited = fallback && *has_more;

			for entry in entries {
				let unsent =
					entry.receipt.as_ref().and_then(|receipt| receipt.unsent_reason.as_deref());
				let item = match voice.saved(entry) {
					Disposition::Show(call) => Some(Item::conversation(Key::Local(entry.id), call)),
					Disposition::Normal
						if fallback
							|| unsent.is_some()
							|| entry.kind == "capacity_retry_pending" =>
					{
						// Local saved replies have a turn receipt but no native item ID.
						if fallback
							&& entry.kind == "assistant"
							&& let Some(turn) = &entry.turn_id
						{
							saved.local_answers.insert(turn.clone());
						}

						Some(Item::from_history(entry))
					},
					_ => None,
				};

				if let Some(item) = item {
					let item = Rc::new(item);

					saved.rows.push(Rc::new(Row::message(item, saved.rows.last().map(Rc::as_ref))));
				}
				if let Some(reason) = unsent {
					let item = Rc::new(Item::new(Key::Unsent(entry.id), Kind::Error, reason));

					saved.rows.push(Rc::new(Row {
						key: item.key.clone(),
						body: Body::Message(item),
						compact: true,
					}));
				}
			}
		}

		saved
	}

	pub fn project(
		&self,
		thread: &str,
		live: &[AgentLiveMessageDto],
		pending: Option<(&str, Option<&str>)>,
	) -> Vec<Rc<Row>> {
		let mut rows = self.rows.clone();

		for message in live {
			let turn = Turn { thread: thread.to_owned(), turn: message.turn_id.clone() };

			if self.closed.contains(&turn)
				|| self.local_answers.contains(&message.turn_id)
				|| (message.text.trim().is_empty() && !message.truncated)
			{
				continue;
			}

			let key = Key::Native(turn, message.item_id.clone());
			let role = match message.kind {
				AgentLiveMessageKind::AgentMessage => Kind::Answer,
				AgentLiveMessageKind::Plan => Kind::Plan,
				AgentLiveMessageKind::ReasoningSummary => Kind::Reasoning,
			};

			if let Some(index) = rows.iter().rposition(|row| row.key == key) {
				let Body::Message(previous) = &rows[index].body else { continue };

				if previous.metrics.is_some() {
					continue;
				}

				let mut item = previous.as_ref().clone();

				item.text.clone_from(&message.text);

				item.truncated = message.truncated;
				item.streaming = true;
				rows[index] = Rc::new(Row {
					key,
					body: Body::Message(Rc::new(item)),
					compact: rows[index].compact,
				});
			} else {
				let mut item = Item::new(key, role, &message.text);

				item.truncated = message.truncated;
				item.streaming = true;

				rows.push(Rc::new(Row::message(Rc::new(item), rows.last().map(Rc::as_ref))));
			}
		}

		if let Some((text, after_turn)) = pending.filter(|(text, _)| !text.is_empty()) {
			// Keep the preview after the reply already in progress, but before
			// any reply which started after the send and beat the next page.
			let tail = &rows[self.rows.len()..];
			let offset = after_turn
				.and_then(|id| {
					tail.iter().rposition(
						|row| matches!(&row.key, Key::Native(turn, _) if turn.turn == id),
					)
				})
				.map_or(0, |i| i + 1);
			let item = Rc::new(Item::new(Key::Pending, Kind::User, text));

			rows.insert(self.rows.len() + offset, Rc::new(Row::message(item, None)));
		}

		rows
	}
}

#[derive(Default)]
struct Outcome {
	unfinished: Vec<AgentLiveMessageDto>,
	metrics: Metrics,
	error: Option<String>,
}
impl Outcome {
	fn append_unfinished(
		&self,
		turn: &Turn,
		native: &HashMap<Key, usize>,
		rows: &mut Vec<Rc<Row>>,
	) {
		for part in &self.unfinished {
			let key = Key::Native(turn.clone(), part.item_id.clone());

			if part.turn_id != turn.turn || native.contains_key(&key) || part.text.trim().is_empty()
			{
				continue;
			}

			let (kind, label) = match part.kind {
				AgentLiveMessageKind::AgentMessage => (Kind::Answer, "Unfinished response"),
				AgentLiveMessageKind::Plan => (Kind::Plan, "Unfinished plan"),
				AgentLiveMessageKind::ReasoningSummary => continue,
			};
			let mut fragment = Item::new(key, kind, &part.text);

			fragment.label = label.into();
			fragment.truncated = part.truncated;

			rows.push(Rc::new(Row::message(Rc::new(fragment), rows.last().map(Rc::as_ref))));
		}
	}

	fn notice(&self) -> Option<(Kind, &str)> {
		if let Some(error) = self.error.as_deref().filter(|e| !e.trim().is_empty()) {
			return Some((Kind::Error, error));
		}

		match self.metrics.status.as_deref() {
			Some("failed") => Some((Kind::Error, "The response failed.")),
			Some("interrupted") => Some((Kind::Notice, "Response stopped")),
			_ => None,
		}
	}
}

#[derive(Default)]
struct Native {
	items: Vec<Rc<Item>>,
	// A repeat from the latest page updates the existing item without changing its position.
	indices: HashMap<Key, usize>,
	outcomes: HashMap<Turn, Outcome>,
	scheduled: HashSet<Turn>,
}
impl Native {
	fn put(&mut self, item: Item) {
		let position = self.indices.entry(item.key.clone()).or_insert(self.items.len());

		if *position == self.items.len() {
			self.items.push(Rc::new(item));
		} else {
			self.items[*position] = Rc::new(item);
		}
	}

	fn read(&mut self, page: &AgentTimelinePage, voice: &History) {
		let turn =
			|id: &str| Some(Turn { thread: page.turn_source(id)?.to_owned(), turn: id.to_owned() });

		self.scheduled.extend(page.scheduled_followup_turns.iter().filter_map(|id| turn(id)));

		for (id, outcome) in &page.terminal_turns {
			let Some(source) = turn(id) else { continue };

			self.outcomes.entry(source).or_insert_with(|| Outcome {
				unfinished: Vec::new(),
				metrics: Metrics { status: Some(outcome.status.clone()), ..Metrics::default() },
				error: outcome.error.as_ref().map(|e| e.message.clone()),
			});
		}
		for entry in &page.entries {
			let thread = page.source_threads.get(&entry.position).unwrap_or(&page.thread_id);
			let turn = |id: &str| Turn { thread: thread.clone(), turn: id.to_owned() };

			match voice.native(thread, entry) {
				Disposition::Skip => continue,
				Disposition::Show(call) => {
					let id = match &entry.content {
						AgentTimelineContent::VoiceBoundary { item_id, .. }
						| AgentTimelineContent::Speech { item_id, .. }
						| AgentTimelineContent::Item { item_id, .. } => item_id,
						_ => continue,
					};

					self.put(Item::conversation(Key::Voice(thread.clone(), id.clone()), call));

					continue;
				},
				Disposition::Normal => {},
			}
			match &entry.content {
				AgentTimelineContent::TurnBoundary {
					turn_id,
					completed: true,
					status,
					started_at_micros,
					completed_at_micros,
					duration_ms,
					usage,
					timing,
					work_links,
					unfinished,
					error,
					..
				} => {
					let turn = turn(turn_id);
					let outcome = Outcome {
						unfinished: unfinished.clone(),
						metrics: Metrics {
							started_at_micros: *started_at_micros,
							completed_at_micros: *completed_at_micros,
							duration_ms: *duration_ms,
							usage: usage.clone(),
							timing: timing.clone(),
							work_links: work_links.clone(),
							status: status.clone(),
						},
						error: error.as_ref().map(|e| e.message.clone()),
					};

					if let Some((kind, text)) = outcome.notice() {
						self.put(Item::new(Key::Outcome(turn.clone()), kind, text));
					}

					self.outcomes.insert(turn, outcome);
				},
				AgentTimelineContent::TurnBoundary { .. } => {},
				AgentTimelineContent::Item { .. } => {
					if let Some(item) = Item::native(thread, &entry.content) {
						self.put(item);
					}
				},
				AgentTimelineContent::VoiceBoundary { .. }
				| AgentTimelineContent::Speech { .. } => {},
				AgentTimelineContent::Promotion { item_id, resolved, .. } => {
					let key = Key::Voice(thread.clone(), item_id.clone());
					let mut item =
						Item::new(key, Kind::Notice, "The referenced item is unavailable.");

					if let Some(source) = resolved {
						item.text.clone_from(&source.text);

						item.truncated = source.truncated;
						item.activity = source.activity.clone().map(Box::new);
						item.kind = if item.activity.is_some() { Kind::Tool } else { Kind::Answer };

						item.attachments.clone_from(&source.attachments);
					}

					self.put(item);
				},
			}
		}
	}

	fn add_observations(&mut self, page: &AgentTimelinePage) {
		for activity in &page.observed_activities {
			let Some(thread) = page.turn_source(&activity.turn_id) else { continue };
			let turn = Turn { thread: thread.to_owned(), turn: activity.turn_id.clone() };
			let key = Key::Native(turn.clone(), activity.item_id.clone());

			if self.indices.contains_key(&key) || !self.outcomes.contains_key(&turn) {
				continue;
			}

			let mut item = Item::new(key, Kind::Tool, "");

			item.activity = Some(Box::new(activity.clone()));

			self.put(item);
		}
	}

	fn sections(&self) -> HashMap<Turn, Section> {
		// An input-free wake can finish a process that has no answer yet.
		// A completed reply keeps its own text, actions and usage across later wakes.
		let mut current: Option<Turn> = None;
		let mut owners = HashMap::<Turn, Turn>::new();
		let mut sections = HashMap::<Turn, Section>::new();

		for (index, item) in self.items.iter().enumerate() {
			let Key::Native(turn, _) = &item.key else {
				current = None;

				continue;
			};
			let input = matches!(item.kind, Kind::User | Kind::Task);
			let Some(outcome) = self.outcomes.get(turn) else {
				current = None;

				continue;
			};
			let stopped = outcome.notice().is_some();
			let owner = owners.entry(turn.clone()).or_insert_with(|| {
				if input
					|| stopped
					|| self.scheduled.contains(turn)
					|| !outcome.metrics.work_links.is_empty()
					|| current.as_ref().is_none_or(|t| {
						t.thread != turn.thread || !self.outcomes[t].metrics.work_links.is_empty()
					}) {
					current = Some(turn.clone());
				}

				current.get_or_insert_with(|| turn.clone()).clone()
			});
			let section = sections.entry(owner.clone()).or_default();

			section.stopped |= stopped;

			if item.kind == Kind::Answer
				&& (!item.text.trim().is_empty() || item.truncated || !item.attachments.is_empty())
			{
				if let Some(previous) = section.answer.replace(index)
					&& self.items[previous].attachments.is_empty()
				{
					section.steps.push(previous);
				}
			} else if item.step()
				&& item.attachments.is_empty()
				&& !(item.kind == Kind::Reasoning && item.text.trim().is_empty() && !item.truncated)
			{
				section.steps.push(index);
			}
			if (stopped || section.answer.is_some()) && current.as_ref() == Some(owner) {
				current = None;
			}
		}

		sections
	}

	fn finish(mut self) -> Saved {
		let mut folded = HashSet::new();
		let mut headers = HashMap::new();

		// Live rows and the saved process use the same native boundaries.
		for (range, row) in batches::batches(&self.items) {
			if let Key::Tools(turn, ..) = &row.key
				&& !self.outcomes.contains_key(turn)
			{
				headers.insert(range.start, row);
				folded.extend(range);
			}
		}

		self.fold_sections(&mut headers, &mut folded);

		// A tool can save a version before the answer is interrupted. Keep that
		// version on the original turn, without replaying any proposed actions.
		for (turn, outcome) in &mut self.outcomes {
			if !outcome.metrics.work_links.is_empty()
				&& let Some(&i) = self.indices.get(&Key::Outcome(turn.clone()))
			{
				let mut work_links = mem::take(&mut outcome.metrics.work_links);

				work_links.retain(|link| matches!(link, WorkTurnLink::Review { .. }));

				if !work_links.is_empty() {
					Rc::make_mut(&mut self.items[i]).metrics =
						Some(Box::new(Metrics { work_links, ..Metrics::default() }));
				}
			}
		}

		let mut rows = Vec::new();
		let mut notices = HashMap::new();
		let mut scheduled = self.scheduled;
		let mut labels = HashMap::new();

		for (index, item) in self.items.iter().enumerate() {
			if let Key::Native(turn, _) = &item.key {
				if scheduled.remove(turn) {
					let label = Item::new(
						Key::Scheduled(turn.clone()),
						Kind::Notice,
						"Scheduled follow-up",
					);

					labels.insert(index, Rc::new(Row::message(Rc::new(label), None)));
				}
				if !self.indices.contains_key(&Key::Outcome(turn.clone()))
					&& let Some(notice) = self.outcomes.get(turn).and_then(Outcome::notice)
				{
					notices.insert(turn.clone(), (index, notice));
				}
			}
		}

		let mut notices: HashMap<_, _> = notices
			.into_iter()
			.map(|(turn, (i, (kind, text)))| {
				(i, Rc::new(Item::new(Key::Outcome(turn), kind, text)))
			})
			.collect();

		for (index, item) in self.items.into_iter().enumerate() {
			if let Key::Outcome(turn) = &item.key
				&& let Some(outcome) = self.outcomes.get(turn)
			{
				outcome.append_unfinished(turn, &self.indices, &mut rows);
			}
			if let Some(label) = labels.remove(&index) {
				rows.push(label);
			}
			if let Some(header) = headers.remove(&index) {
				rows.push(Rc::new(header));
			}

			let blank = matches!(item.kind, Kind::Reasoning | Kind::Answer | Kind::Comment)
				&& item.text.trim().is_empty()
				&& !item.truncated
				&& item.attachments.is_empty();

			if !folded.contains(&index) && !blank {
				rows.push(Rc::new(Row::message(item, rows.last().map(Rc::as_ref))));
			}

			if let Some(notice) = notices.remove(&index) {
				rows.push(Rc::new(Row::message(notice, rows.last().map(Rc::as_ref))));
			}
		}

		Saved { rows, closed: self.outcomes.into_keys().collect(), ..Saved::default() }
	}

	fn fold_sections(&mut self, headers: &mut HashMap<usize, Row>, folded: &mut HashSet<usize>) {
		for (owner, mut section) in self.sections() {
			if let Some(answer) = section.answer {
				let item = Rc::make_mut(&mut self.items[answer]);

				if let Key::Native(turn, _) = &item.key
					&& let Some(outcome) = self.outcomes.get_mut(turn)
				{
					item.metrics = Some(Box::new(outcome.metrics.clone()));

					outcome.metrics.work_links.clear();
				}
			}

			if section.steps.is_empty() || (section.answer.is_none() && !section.stopped) {
				continue;
			}

			section.steps.sort_unstable();

			let first = section.steps[0];
			let anchor = section.answer.map_or(first, |i| i.min(first));
			let mut previous = None;
			let steps = section
				.steps
				.iter()
				.map(|&i| {
					let mut item = self.items[i].clone();

					if let Some(prev) = previous
						&& prev + 1 != i
					{
						// A steer, attachment or other visible row must break a run,
						// even though only the process items appear inside the header.
						Rc::make_mut(&mut item).separated = true;
					}

					previous = Some(i);

					item
				})
				.collect();

			headers.insert(
				anchor,
				Row { key: Key::Process(owner), body: Body::Steps(steps), compact: false },
			);
			folded.extend(section.steps);
		}
	}
}

#[derive(Default)]
struct Section {
	steps: Vec<usize>,
	answer: Option<usize>,
	stopped: bool,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) enum Key {
	Native(Turn, String),
	Technical(Turn, String),
	Files(String),
	Voice(String, String),
	Local(i64),
	Unsent(i64),
	Process(Turn),
	Tools(Turn, String),
	Outcome(Turn),
	Scheduled(Turn),
	Pending,
	LiveStatus,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Kind {
	User,
	Task,
	Answer,
	Comment,
	Plan,
	Reasoning,
	Tool,
	Notice,
	Error,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Body {
	Message(Rc<Item>),
	Steps(Vec<Rc<Item>>),
	Tools { label: String, items: Vec<Rc<Item>> },
}

fn native_kind(kind: &str, phase: Option<&str>, has_activity: bool) -> Kind {
	match kind {
		"userMessage" => Kind::User,
		"agentInput" | "workAssignment" => Kind::Task,
		"agentMessage" if phase == Some("commentary") => Kind::Comment,
		"agentMessage" => Kind::Answer,
		"plan" => Kind::Plan,
		"reasoning" => Kind::Reasoning,
		"sleep" | "functionCallOutput" => Kind::Tool,
		_ if has_activity => Kind::Tool,
		_ => Kind::Notice,
	}
}
