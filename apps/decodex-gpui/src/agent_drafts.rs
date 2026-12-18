//! Keep editable input and uncertain submission state with its exact service profile.
#[path = "agent_draft_storage.rs"] mod storage;

use std::{collections::BTreeMap, mem};

#[cfg(test)] use gpui::px;

#[cfg(test)] use crate::shell::agent_surface::ConversationReasoningEffort;
#[cfg(test)] use crate::shell::agent_surface::ConversationWorkingDirectory;
#[cfg(test)] use crate::shell::agent_surface::Entity;
#[cfg(test)] use crate::shell::agent_surface::IntoElement;
#[cfg(test)] use crate::shell::agent_surface::LoadState;
#[cfg(test)] use crate::shell::agent_surface::Render;
#[cfg(test)] use crate::shell::agent_surface::Window;
use crate::{
	shell::agent_surface::{
		AgentSurface, ClientProfile, Context, EntityId, IdempotencyKey, PendingCommand,
		QueuedCommand, Task, WireText,
		execution_intent::{self, Intents},
		send_preview::Preview,
	},
	ui_feedback::Feedback,
};
use decodex_protocol::{
	AgentAttachmentDto, AgentSnapshotDto, AgentTaskReferenceDto, AgentWorkKindDto,
	DesktopCreationSetup, DesktopQuestionDraft, PermissionMode,
};
use storage::Storage;

#[derive(Default)]
pub(super) struct SubmissionState {
	pub(super) previews: Vec<Preview>,
	pub(super) waiting: Option<QueuedCommand>,
	pub(super) unconfirmed: Vec<IdempotencyKey>,
	pub(super) command: Option<Task<()>>,
	pub(super) receipt_task: Option<Task<()>>,
	pub(super) pending: Option<PendingCommand>,
}

#[derive(Default)]
pub(super) struct Profiles {
	storage: Storage,
	threads: BTreeMap<String, String>,
	pub(super) execution: Intents,
	pub(super) texts: BTreeMap<String, String>,
	pub(super) chat_folders: BTreeMap<String, decodex_protocol::ConversationWorkingDirectory>,
	pub(super) files: BTreeMap<String, Vec<AgentAttachmentDto>>,
	pub(super) tasks: BTreeMap<String, Vec<AgentTaskReferenceDto>>,
	active: Option<ClientProfile>,
	saved: Vec<(ClientProfile, Drafts)>,
}

#[derive(Default)]
struct Drafts {
	new_conversation: Option<String>,
	new_conversation_workspace: Option<String>,
	chat_folders: BTreeMap<String, decodex_protocol::ConversationWorkingDirectory>,
	new_conversation_permissions: Option<PermissionMode>,
	creation: Option<DesktopCreationSetup>,
	unconfirmed: Vec<IdempotencyKey>,
	threads: BTreeMap<String, String>,
	restored_questions: Vec<DesktopQuestionDraft>,
	execution: Intents,
	text: String,
	manager: Option<String>,
	attachments: Vec<AgentAttachmentDto>,
	references: Vec<AgentTaskReferenceDto>,
	texts: BTreeMap<String, String>,
	files: BTreeMap<String, Vec<AgentAttachmentDto>>,
	tasks: BTreeMap<String, Vec<AgentTaskReferenceDto>>,
	uncertain: bool,
	steer_pending: Option<PendingCommand>,
	feedback: Feedback,
}

impl AgentSurface {
	pub(super) fn visible_composer_owner(&self) -> Option<String> {
		self.composer_manager.clone().or_else(|| {
			// Before the first explicit binding the visible input can belong to
			// the root. After deletion its existing parked editor must be restored.
			self.root_id().filter(|root| !self.draft_profiles.texts.contains_key(root))
		})
	}

	pub(super) fn renew_assistant_draft_binding(&mut self, snapshot: &AgentSnapshotDto) {
		let Some(owner) = &snapshot.assistant.agent_id else {
			return;
		};

		if let Some(thread) = self.draft_profiles.threads.get_mut(owner)
			&& snapshot.assistant.previous_thread_ids.contains(thread)
			&& let Some(current) = snapshot
				.work_items
				.iter()
				.find(|work| &work.id == owner)
				.and_then(|work| work.codex_thread_id.as_ref())
		{
			// Only the editable draft follows an acknowledged Assistant continuation.
			// Submitted commands and referenced history keep their exact native identities.
			*thread = current.clone();
		}
	}

	pub(super) fn draft_owner_available(&self) -> bool {
		self.is_new_conversation()
			|| self.composer_manager.as_ref().is_none_or(|owner| {
				self.snapshot.as_ref().is_some_and(|snapshot| {
					snapshot.work_items.iter().any(|work| {
						&work.id == owner
							&& self
								.draft_profiles
								.threads
								.get(owner)
								.is_none_or(|thread| work.codex_thread_id.as_ref() == Some(thread))
							&& (work.parent_goal_id.is_none()
								|| work.kind == AgentWorkKindDto::Manager)
					})
				})
			})
	}

	pub(super) fn bind_drafts(&mut self, profile: Option<&ClientProfile>, cx: &mut Context<Self>) {
		self.remember_draft_document(cx);

		let Some(profile) = profile else {
			return;
		};
		let previous = self.draft_profiles.active.replace(profile.clone());

		if previous.as_ref() == Some(profile) {
			return;
		}
		if previous.is_none() {
			self.adopt_unbound_ordinary(&profile.draft_scope_key());
		}

		let restored = self
			.draft_profiles
			.saved
			.iter()
			.position(|(owner, _)| owner == profile)
			.map(|index| self.draft_profiles.saved.remove(index).1)
			.or_else(|| {
				self.draft_profiles.storage.restore(&profile.draft_scope_key(), self.command_epoch)
			});

		if previous.is_none() {
			let Some(restored) = restored else {
				self.draft_profiles.storage.clear_unbound();

				return;
			};

			if !self.composer.read(cx).content().is_empty()
				|| !self.attachments.is_empty()
				|| !self.task_references.is_empty()
				|| self.creation_setup(cx).is_some()
			{
				self.draft_profiles.storage.seed_conflict();

				return;
			}

			self.apply_drafts(restored, cx);
			self.draft_profiles.storage.clear_unbound();

			return;
		}

		let saved = self.take_drafts(cx);

		self.draft_profiles.saved.push((previous.expect("existing profile"), saved));
		self.apply_drafts(restored.unwrap_or_default(), cx);
	}

	fn take_drafts(&mut self, cx: &Context<Self>) -> Drafts {
		self.submission.previews.clear();
		Drafts {
			new_conversation: self.workspace.new_conversation.take(),
			new_conversation_workspace: self.workspace.new_conversation_workspace.take(),
			chat_folders: mem::take(&mut self.draft_profiles.chat_folders),
			new_conversation_permissions: self.workspace.new_conversation_permissions.take(),
			creation: self.creation_setup(cx),
			unconfirmed: mem::take(&mut self.submission.unconfirmed),
			threads: mem::take(&mut self.draft_profiles.threads),
			restored_questions: mem::take(&mut self.restored_question_drafts),
			execution: mem::take(&mut self.draft_profiles.execution),
			text: self.composer.read(cx).content().into(),
			manager: mem::take(&mut self.composer_manager),
			attachments: mem::take(&mut self.attachments),
			references: mem::take(&mut self.task_references),
			texts: mem::take(&mut self.draft_profiles.texts),
			files: mem::take(&mut self.draft_profiles.files),
			tasks: mem::take(&mut self.draft_profiles.tasks),
			uncertain: self.uncertain,
			steer_pending: self.submission.pending.take(),
			feedback: if self.uncertain { self.feedback.clone() } else { Default::default() },
		}
	}

	fn apply_drafts(&mut self, restored: Drafts, cx: &mut Context<Self>) {
		self.async_question_editor = None;

		self.composer.update(cx, |input, cx| input.set_content(&restored.text, cx));

		self.draft_profiles.threads = restored.threads;
		self.restored_question_drafts = restored.restored_questions;
		self.workspace.new_conversation = restored.new_conversation;
		self.workspace.new_conversation_workspace = restored.new_conversation_workspace;
		self.draft_profiles.chat_folders = restored.chat_folders;
		self.workspace.new_conversation_permissions = restored.new_conversation_permissions;
		self.composer_manager = restored.manager;

		if self.composer_manager.is_none() {
			self.restore_creation_setup(restored.creation.as_ref(), cx);
		}

		self.attachments = restored.attachments;
		self.task_references = restored.references;
		self.draft_profiles.texts = restored.texts;
		self.draft_profiles.files = restored.files;
		self.draft_profiles.tasks = restored.tasks;
		self.draft_profiles.execution = restored.execution;
		self.uncertain = restored.uncertain;
		self.submission.pending = restored.steer_pending;
		self.submission.unconfirmed = restored.unconfirmed;
		self.feedback = restored.feedback;
		self.composer_menu = None;
	}
}

#[cfg(test)]
pub(super) mod tests {
	use std::{
		fs,
		os::unix::fs::{MetadataExt as _, PermissionsExt as _},
	};

	#[cfg(not(test))]
	use crate::shell::agent_surface::drafts::{
		AgentAttachmentDto, AgentTaskReferenceDto, composer, execution_intent,
	};
	use crate::shell::agent_surface::drafts::{
		AgentSurface, ClientProfile, ConversationReasoningEffort, ConversationWorkingDirectory,
		DesktopQuestionDraft, EntityId, IdempotencyKey, PendingCommand, WireText,
	};

	pub(in super::super) fn profiles() -> (tempfile::TempDir, ClientProfile, ClientProfile) {
		let root = tempfile::tempdir_in("/tmp").unwrap();
		let path = root.path().canonicalize().unwrap();

		fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
		fs::create_dir(path.join("server")).unwrap();
		fs::set_permissions(path.join("server"), std::fs::Permissions::from_mode(0o700)).unwrap();

		let uid = fs::metadata(&path).unwrap().uid();
		let config = path.join("config.toml");

		fs::write(&config, format!("version = 1\nactive_profile = \"local\"\ncache = {{}}\n[profiles.local]\nkind = \"local\"\npolicy = \"same_uid\"\nservice_owner_uid = {uid}\nexpected_server_identity = \"018f0f9e-7b6e-4a31-8f4c-1d2e3f405162\"\n")).unwrap();
		fs::set_permissions(config, std::fs::Permissions::from_mode(0o600)).unwrap();

		let first = ClientProfile::load(&path, None).unwrap();
		let second = first.clone().with_expected_server_id(
			decodex_protocol::ServerId::new("018f0f9e-7b6e-4a31-8f4c-1d2e3f405163").unwrap(),
		);

		(root, first, second)
	}

	#[gpui::test]
	fn startup_restores_the_saved_conversation_and_keeps_its_draft(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);

			let mut snapshot = s.snapshot.clone().unwrap();
			let work =
				snapshot.work_items.iter_mut().find(|work| work.parent_goal_id.is_some()).unwrap();

			work.parent_goal_id = None;

			let saved = work.id.clone();

			s.apply_drafts(
				super::Drafts {
					manager: Some(saved.clone()),
					text: "Saved conversation draft".into(),
					..Default::default()
				},
				cx,
			);

			s.selected = None;

			s.apply_refreshed_snapshot(
				Ok(decodex_protocol::AgentSnapshotResult::Available(snapshot)),
				cx,
			);

			assert_eq!(s.selected.as_ref(), Some(&saved));
			assert_eq!(s.composer_manager.as_ref(), Some(&saved));
			assert_eq!(s.composer.read(cx).content(), "Saved conversation draft");
		});
	}

	#[gpui::test]
	fn assistant_renewal_keeps_the_open_draft_editable(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);

			s.selected = Some("agent".into());

			s.apply_drafts(
				super::Drafts {
					manager: Some("agent".into()),
					threads: [("agent".into(), "old".into())].into(),
					text: "Keep my unsent correction".into(),
					..Default::default()
				},
				cx,
			);

			let reference = decodex_protocol::AgentTaskReferenceDto {
				work_id: EntityId::new("agent").unwrap(),
				thread_id: WireText::new("old").unwrap(),
				title: WireText::new("Original context").unwrap(),
			};

			s.task_references = vec![reference.clone()];

			let mut next = s.snapshot.clone().unwrap();

			next.work_items.iter_mut().find(|w| w.id == "agent").unwrap().codex_thread_id =
				Some("new".into());
			next.assistant.agent_id = Some("agent".into());

			next.assistant.previous_thread_ids.clear();
			s.apply_refreshed_snapshot(
				Ok(decodex_protocol::AgentSnapshotResult::Available(next.clone())),
				cx,
			);

			assert!(!s.draft_owner_available(), "an arbitrary replacement is not a continuation");

			next.assistant.previous_thread_ids = vec!["old".into()];
			next.assistant.agent_id = Some("other".into());

			s.apply_result(Ok(decodex_protocol::AgentSnapshotResult::Available(next.clone())));

			assert!(!s.draft_owner_available(), "another Assistant cannot adopt this draft");

			next.assistant.agent_id = Some("agent".into());

			s.apply_refreshed_snapshot(
				Ok(decodex_protocol::AgentSnapshotResult::Available(next.clone())),
				cx,
			);

			assert!(s.draft_owner_available());
			assert!(s.composer_unavailable_reason().is_none());
			assert_eq!(s.composer.read(cx).content(), "Keep my unsent correction");
			assert_eq!(s.draft_profiles.threads["agent"], "new");
			assert_eq!(s.task_references, vec![reference]);
			assert!(matches!(
				s.build_submission("Continue from this draft", cx).unwrap(),
				decodex_protocol::AgentActionDto::Send { root_id, .. } if root_id.as_str() == "agent"
			));

			next.assistant.agent_id = None;

			next.assistant.previous_thread_ids.clear();
			s.apply_result(Ok(decodex_protocol::AgentSnapshotResult::Available(next)));

			assert!(
				s.draft_owner_available(),
				"removing the role keeps the continued draft usable"
			);
		});
	}

	#[gpui::test]
	fn restored_assistant_draft_follows_acknowledged_contexts_after_restart(
		cx: &mut gpui::TestAppContext,
	) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);

			let mut next = s.snapshot.take().unwrap();

			s.apply_drafts(
				super::Drafts {
					manager: Some("agent".into()),
					threads: [("agent".into(), "first".into())].into(),
					text: "Saved before renewal".into(),
					..Default::default()
				},
				cx,
			);

			next.assistant.agent_id = Some("agent".into());
			next.assistant.previous_thread_ids = vec!["second".into(), "first".into()];
			next.work_items.iter_mut().find(|w| w.id == "agent").unwrap().codex_thread_id =
				Some("third".into());

			s.apply_refreshed_snapshot(
				Ok(decodex_protocol::AgentSnapshotResult::Available(next)),
				cx,
			);

			assert!(s.draft_owner_available());
			assert_eq!(s.draft_profiles.threads["agent"], "third");
			assert_eq!(s.composer.read(cx).content(), "Saved before renewal");
		});
	}

	#[gpui::test]
	fn startup_with_an_empty_editor_for_a_missing_chat_can_start_a_new_chat(
		cx: &mut gpui::TestAppContext,
	) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);

			let mut empty = s.snapshot.take().unwrap();

			empty.work_items.clear();
			empty.dependencies.clear();

			s.composer_manager = Some("agent".into());
			s.selected = s.composer_manager.clone();

			s.apply_refreshed_snapshot(
				Ok(decodex_protocol::AgentSnapshotResult::Available(empty)),
				cx,
			);

			assert!(s.is_new_conversation());
			assert!(s.composer_unavailable_reason().is_none());
			assert!(s.composer.read(cx).content().is_empty());
			assert!(s.conversation_work().is_none());
		});
	}

	#[gpui::test]
	fn startup_skips_an_archived_saved_owner_without_moving_its_draft(
		cx: &mut gpui::TestAppContext,
	) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);

			let mut snapshot = s.snapshot.take().unwrap();

			snapshot.archived_work_ids.insert("agent".into());

			snapshot
				.work_items
				.iter_mut()
				.find(|work| work.id == "release")
				.unwrap()
				.parent_goal_id = None;

			s.apply_drafts(
				super::Drafts {
					manager: Some("agent".into()),
					text: "Keep with archived owner".into(),
					..Default::default()
				},
				cx,
			);

			s.selected = s.composer_manager.clone();

			s.apply_refreshed_snapshot(
				Ok(decodex_protocol::AgentSnapshotResult::Available(snapshot)),
				cx,
			);

			assert!(s.is_new_conversation());
			assert!(s.composer_unavailable_reason().is_none());
			assert!(s.composer.read(cx).content().is_empty());
			assert_eq!(s.draft_profiles.texts["agent"], "Keep with archived owner");
		});
	}

	#[gpui::test]
	fn profile_round_trip_restores_drafts_without_cross_service_input(
		cx: &mut gpui::TestAppContext,
	) {
		let (_root, first, second) = profiles();
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |s, cx| {
			s.composer.update(cx, |input, cx| input.set_content("seed", cx));
			s.bind_profile(Some(first.clone()), cx);

			assert_eq!(s.composer.read(cx).content(), "seed");

			s.composer_manager = Some("root".into());
			s.effort = ConversationReasoningEffort::High;

			s.mark_effort_intent(cx);

			let file = decodex_protocol::AgentAttachmentDto {
				path: ConversationWorkingDirectory::new("/tmp/first.png").unwrap(),
				image: true,
				skill_name: None,
			};
			let reference = decodex_protocol::AgentTaskReferenceDto {
				work_id: EntityId::new("task").unwrap(),
				thread_id: WireText::new("thread").unwrap(),
				title: WireText::new("First service task").unwrap(),
			};

			s.attachments = vec![file.clone()];
			s.task_references = vec![reference.clone()];

			s.draft_profiles.texts.insert("manager".into(), "manager draft".into());
			s.draft_profiles.files.insert("manager".into(), vec![file.clone()]);
			s.draft_profiles.tasks.insert("manager".into(), vec![reference.clone()]);

			s.sending = true;

			s.bind_profile(None, cx);

			assert!(s.uncertain);

			s.composer.update(cx, |input, cx| input.set_content("edited offline", cx));
			s.bind_profile(Some(first.clone()), cx);

			assert_eq!(s.composer.read(cx).content(), "edited offline");
			assert_eq!(s.attachments, vec![file.clone()]);
			assert!(s.uncertain);

			s.submission.pending = Some(PendingCommand {
				key: Some(IdempotencyKey::new("first-service-steer").unwrap()),
				steer: Some(decodex_protocol::AgentSteerIdentity {
					work_id: EntityId::new("root").unwrap(),
					thread_id: WireText::new("thread").unwrap(),
					turn_id: WireText::new("turn").unwrap(),
					submission_id: IdempotencyKey::new("first-service-steer").unwrap(),
				}),
				epoch: s.command_epoch,
				execution_intent: None,
				speed_fallback: None,
				draft: Some("seed".into()),
				owner: Some("root".into()),
				attachments: None,
				references: None,
			});

			s.bind_profile(Some(second.clone()), cx);

			assert!(s.submission.pending.is_none());
			assert!(s.draft_profiles.execution.choice("root").is_empty());
			assert_eq!(s.composer.read(cx).content(), "");
			assert!(s.attachments.is_empty() && s.task_references.is_empty());
			assert!(s.draft_profiles.texts.is_empty() && s.draft_profiles.files.is_empty());
			assert!(s.draft_profiles.tasks.is_empty());
			assert!(!s.uncertain);

			s.composer_manager = Some("root".into());

			s.composer.update(cx, |input, cx| input.set_content("second draft", cx));
			s.bind_profile(Some(first), cx);

			assert_eq!(
				s.draft_profiles.execution.choice("root").reasoning_effort,
				Some(ConversationReasoningEffort::High)
			);
			assert_eq!(s.composer.read(cx).content(), "edited offline");
			assert_eq!(s.selected.as_deref(), Some("root"));
			assert!(!s.draft_owner_available(), "missing owner cannot retarget the restored draft");
			assert_eq!(s.composer_manager.as_deref(), Some("root"));
			assert_eq!(s.attachments, vec![file.clone()]);
			assert_eq!(s.task_references, vec![reference.clone()]);
			assert_eq!(s.draft_profiles.texts["manager"], "manager draft");
			assert_eq!(s.draft_profiles.files["manager"], vec![file]);
			assert_eq!(s.draft_profiles.tasks["manager"], vec![reference]);
			assert!(s.uncertain && s.feedback.contains("Delivery unconfirmed"));
			assert_eq!(
				s.submission
					.pending
					.as_ref()
					.unwrap()
					.steer
					.as_ref()
					.unwrap()
					.submission_id
					.as_str(),
				"first-service-steer"
			);
			assert!(s.submission.command.is_none() && !s.sending);

			s.bind_profile(Some(second), cx);

			assert_eq!(s.composer.read(cx).content(), "second draft");
			assert!(s.submission.command.is_none() && !s.uncertain);
		});
	}

	#[gpui::test]
	fn legacy_answers_survive_disconnect_and_profile_round_trip(cx: &mut gpui::TestAppContext) {
		let (_root, first, second) = profiles();
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |s, cx| {
			s.bind_profile(Some(first.clone()), cx);
			s.restored_question_drafts.push(DesktopQuestionDraft {
				work_id: EntityId::new("work").unwrap(),
				thread_id: WireText::new("thread").unwrap(),
				question_id: WireText::new("question").unwrap(),
				text: "Unsent answer".into(),
				selected: None,
				custom: None,
				collapsed: true,
			});
			s.bind_profile(None, cx);

			assert_eq!(s.restored_question_drafts[0].text, "Unsent answer");

			s.bind_profile(Some(first.clone()), cx);

			assert_eq!(s.restored_question_drafts[0].text, "Unsent answer");

			s.bind_profile(Some(second), cx);

			assert!(s.restored_question_drafts.is_empty());

			s.bind_profile(Some(first), cx);

			assert_eq!(s.restored_question_drafts[0].text, "Unsent answer");
			assert!(s.composer.read(cx).content().is_empty());
			assert!(!s.sending);
		});
	}
}
