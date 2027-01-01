//! Typed local service client. Reads run independently of the window and command replies.
mod actor;
mod mutation;
mod view;

pub(crate) use actor::{SnapshotFailure, WorkspaceIssue, connection_error};

use std::{
	cell::RefCell,
	io,
	sync::{
		Arc, Mutex, mpsc,
		mpsc::{Receiver, Sender},
	},
	thread,
};

use tokio::sync::{Notify, mpsc::UnboundedSender};

use decodex_protocol::{
	AgentActionDto, AgentAttachmentDto, AgentExecutionOverrides, AgentHistoryResult,
	AgentLiveMessageDto, AgentRequestResult, AgentSnapshotDto, AgentTaskReferenceDto,
	AgentTimelineResult, ClientProfile, ConversationWorkingDirectory, DesktopMessage, EntityId,
	HistoryText, IdempotencyKey, WireText,
};

type LiveOutput = Arc<Mutex<Option<Delivery>>>;

pub enum Event {
	Snapshot(Box<AgentSnapshotDto>),
	SnapshotFailed(SnapshotFailure),
	Timeline {
		work: String,
		thread: String,
		cursor: Option<String>,
		result: Box<AgentTimelineResult>,
	},
	History {
		work: String,
		result: Box<AgentHistoryResult>,
	},
	Output {
		work: String,
		messages: Vec<AgentLiveMessageDto>,
	},
	Request {
		event_id: i64,
		result: Box<AgentRequestResult>,
	},
	Accepted {
		key: String,
		work: String,
	},
	Rejected {
		key: String,
		message: String,
	},
	Unknown {
		key: String,
		message: String,
	},
	Checked {
		key: String,
		work: Option<String>,
	},
	Error(String),
}

enum Command {
	Select(Option<String>, u64),
	Refresh,
	Older(String),
	Request(i64),
	Execute(Box<AgentActionDto>, IdempotencyKey, Option<Destination>),
	Check(mutation::Receipt, IdempotencyKey),
}

/// Only explicit choices override the native conversation defaults.
#[derive(Default)]
pub struct Message {
	pub work: Option<String>,
	pub project: Option<String>,
	pub cwd: Option<String>,
	pub text: String,
	pub steer_turn: Option<String>,
	pub execution: AgentExecutionOverrides,
	pub attachments: Vec<AgentAttachmentDto>,
	pub task_references: Vec<AgentTaskReferenceDto>,
}
impl Message {
	pub(crate) fn into_action(self) -> Result<AgentActionDto, String> {
		if self.text.trim().is_empty()
			&& self.attachments.is_empty()
			&& self.task_references.is_empty()
		{
			return Err("Enter a message or add an attachment.".into());
		}

		let text = HistoryText::new(self.text)
			.map_err(|_| "This message is too long. Shorten it and try again.")?;
		let attachments = self.attachments;
		let task_references = self.task_references;

		match (self.work, self.steer_turn) {
			(None, None) => Ok(AgentActionDto::NewConversation {
				project_id: self.project.as_deref().map(entity_id).transpose()?,
				cwd: self
					.cwd
					.map(ConversationWorkingDirectory::new)
					.transpose()
					.map_err(|_| "Choose a valid working folder.")?,
				work_id: entity_id(&format!("conversation-{}", crate::request_id()))?,
				text,
				permission_mode: self.execution.permission_mode,
				execution: self.execution,
				attachments,
				task_references,
			}),
			(Some(work), None) => Ok(AgentActionDto::SendConfigured {
				root_id: entity_id(&work)?,
				text,
				execution: self.execution,
				attachments,
				task_references,
			}),
			(Some(work), Some(turn)) => Ok(AgentActionDto::Steer {
				work_id: entity_id(&work)?,
				turn_id: turn_id(&turn)?,
				next_turn_thread: None,
				text,
				attachments,
				task_references,
			}),
			(None, Some(_)) => Err("Select the running conversation before steering.".into()),
		}
	}
}

pub struct Service {
	commands: UnboundedSender<Command>,
	events: Receiver<Delivery>,
	output: LiveOutput,
	updates: Arc<Notify>,
	selection: RefCell<(Option<String>, u64)>,
}
impl Service {
	pub fn start(profile: ClientProfile) -> io::Result<Self> {
		let (commands, receiver) = tokio::sync::mpsc::unbounded_channel();
		let (sender, events) = mpsc::channel();
		let output = LiveOutput::default();
		let updates = Arc::new(Notify::new());
		let closed = updates.clone();
		let sender = Publisher { events: sender, output: output.clone(), updates: updates.clone() };

		thread::Builder::new().name("decodex-client".into()).spawn(move || {
			match tokio::runtime::Builder::new_current_thread().enable_all().build() {
				Ok(runtime) => runtime.block_on(actor::run(profile, receiver, sender)),
				Err(_) => {
					sender.publish(Event::Error("Could not start the service client.".into()));

					drop(sender);
				},
			}

			closed.notify_one();
		})?;

		Ok(Self { commands, events, output, updates, selection: RefCell::default() })
	}

	/// One permit covers all queued events. Drain try_recv before waiting again.
	pub fn updates(&self) -> Arc<Notify> {
		self.updates.clone()
	}

	pub fn try_recv(&self) -> Result<Event, mpsc::TryRecvError> {
		loop {
			let delivery = match self.events.try_recv() {
				Ok(delivery) => delivery,
				Err(mpsc::TryRecvError::Empty) => {
					let mut slot = self.output.try_lock().map_err(|_| mpsc::TryRecvError::Empty)?;

					if slot.is_none() {
						return Err(mpsc::TryRecvError::Empty);
					}

					// A snapshot can arrive between the first receive and taking the lock.
					// Apply it before displaying live output from the new thread.
					self.events.try_recv().or_else(|error| slot.take().ok_or(error))?
				},
				Err(error) => return Err(error),
			};

			if delivery.generation.is_none_or(|generation| generation == self.selection.borrow().1)
			{
				return Ok(delivery.event);
			}
		}
	}

	pub fn select(&self, work: Option<&str>) {
		let mut selected = self.selection.borrow_mut();

		if selected.0.as_deref() == work {
			return;
		}

		selected.0 = work.map(str::to_owned);
		selected.1 = selected.1.wrapping_add(1);

		let _ = self.commands.send(Command::Select(selected.0.clone(), selected.1));
	}

	pub fn refresh(&self) {
		let _ = self.commands.send(Command::Refresh);
	}

	pub fn older(&self, cursor: &str) {
		let _ = self.commands.send(Command::Older(cursor.into()));
	}

	pub fn request(&self, event_id: i64) {
		let _ = self.commands.send(Command::Request(event_id));
	}

	/// A returned key identifies a queued command. Only a matching reply confirms acceptance.
	pub fn execute(&self, action: AgentActionDto) -> Result<String, String> {
		let key =
			IdempotencyKey::new(crate::request_id()).map_err(|_| "Invalid command identity.")?;
		let id = key.as_str().to_owned();

		self.commands
			.send(Command::Execute(Box::new(action), key, None))
			.map_err(|_| "The service client stopped. Reconnect before trying again.")?;

		Ok(id)
	}

	pub(crate) fn deliver(
		&self,
		message: &DesktopMessage,
		key: IdempotencyKey,
		runtime: Option<EntityId>,
	) -> Result<(), String> {
		let destination = Destination { runtime, thread: message.thread_id.clone() };

		self.commands
			.send(Command::Execute(Box::new(message.action.clone()), key, Some(destination)))
			.map_err(|_| "The service client stopped. Reconnect before trying again.".into())
	}

	pub(crate) fn check(
		&self,
		message: &DesktopMessage,
		key: IdempotencyKey,
	) -> Result<(), String> {
		let receipt = mutation::Receipt::saved(message, &key);

		self.commands
			.send(Command::Check(receipt, key))
			.map_err(|_| "Reconnect to check delivery.".into())
	}

	pub fn stop(&self, work: &str, turn: &str) -> Result<String, String> {
		self.execute(AgentActionDto::Interrupt {
			work_id: entity_id(work)?,
			turn_id: turn_id(turn)?,
		})
	}

	pub fn add_project(&self, directory: &str) -> Result<String, String> {
		self.execute(AgentActionDto::AddProject {
			project_id: entity_id(&format!("project-{}", crate::request_id()))?,
			directory: WireText::new(directory).map_err(|_| "The folder path is too long.")?,
		})
	}
}

/// Validate the original target a second time after the draft write.
struct Destination {
	runtime: Option<EntityId>,
	thread: Option<WireText>,
}
impl Destination {
	fn matches(&self, action: &AgentActionDto, snapshot: &AgentSnapshotDto) -> bool {
		self.runtime == snapshot.runtime_source
			&& target_matches(action, self.thread.as_ref(), snapshot)
	}
}

struct Delivery {
	generation: Option<u64>,
	event: Event,
}

#[derive(Clone)]
struct Publisher {
	events: Sender<Delivery>,
	output: LiveOutput,
	updates: Arc<Notify>,
}
impl Publisher {
	fn publish(&self, event: Event) {
		let _ = self.events.send(Delivery { generation: None, event });

		self.updates.notify_one();
	}

	fn selected(&self, generation: u64, event: Event) {
		let delivery = Delivery { generation: Some(generation), event };

		if matches!(delivery.event, Event::Output { .. }) {
			// The service returns complete live rows. Keep just the latest paint.
			if let Ok(mut slot) = self.output.lock() {
				*slot = Some(delivery);
			}
		} else {
			let _ = self.events.send(delivery);
		}

		self.updates.notify_one();
	}

	fn clear_output(&self) {
		if let Ok(mut slot) = self.output.lock() {
			*slot = None;
		}
	}
}

pub(crate) fn target_matches(
	action: &AgentActionDto,
	thread: Option<&WireText>,
	snapshot: &AgentSnapshotDto,
) -> bool {
	if snapshot.connection_initializing {
		return false;
	}

	let (work, turn) = match action {
		AgentActionDto::NewConversation { project_id, work_id, .. } =>
			return thread.is_none()
				&& !snapshot.work_items.iter().any(|w| w.id == work_id.as_str())
				&& project_id
					.as_ref()
					.is_none_or(|id| snapshot.projects.iter().any(|p| p.id == id.as_str())),
		AgentActionDto::SendConfigured { root_id, .. } => (root_id, None),
		AgentActionDto::Steer { work_id, next_turn_thread: Some(original), .. } => {
			if thread != Some(original) || !snapshot.assistant.is_conversation(work_id.as_str()) {
				return false;
			}

			(work_id, None)
		},
		AgentActionDto::Steer { work_id, turn_id, .. } => (work_id, Some(turn_id)),
		_ => return false,
	};

	!snapshot.archived_work_ids.contains(work.as_str())
		&& snapshot.work_items.iter().any(|item| {
			item.id == work.as_str()
				&& item.codex_thread_id.as_deref() == thread.map(WireText::as_str)
				&& turn.is_none_or(|id| item.active_turn_id.as_deref() == Some(id.as_str()))
		})
}

fn entity_id(id: &str) -> Result<EntityId, String> {
	if id.trim().is_empty() {
		return Err("Select a conversation or project.".into());
	}

	EntityId::new(id).map_err(|_| "The selected item is unavailable. Refresh and try again.".into())
}

fn turn_id(turn: &str) -> Result<WireText, String> {
	if turn.is_empty() {
		return Err("Select a running turn.".into());
	}

	WireText::new(turn).map_err(|_| "The selected turn is unavailable.".into())
}

#[cfg(test)] mod tests;
