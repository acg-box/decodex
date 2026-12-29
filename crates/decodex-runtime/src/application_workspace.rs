//! Route user changes to the local store or the native execution host.
use super::{ProductStore, ServiceApplication, application_unix_micros};
use crate::{agent::AgentCoordinator, agent_host::AgentHostError, work_portfolio};
use decodex_core::assistant::AssistantCommand;
use decodex_database::{
	AgentDispatchState, AgentWorkItem, AgentWorkKind, AgentWorkStatus, StoreError,
};
use decodex_protocol::AgentActionDto;

impl ServiceApplication {
	pub(super) async fn submit_agent_action(
		&self,
		key: String,
		action: AgentActionDto,
	) -> Result<String, AgentHostError> {
		let ProductStore::Available(store) = &self.store else {
			return Err("Local product storage is unavailable".into());
		};
		match action {
			AgentActionDto::CreateAssistant { agent_id } => {
				let now = application_unix_micros().ok_or("Clock is unavailable")?;
				let assistant = store.create_assistant(AgentWorkItem {
					id: agent_id.as_str().into(), parent_goal_id: None,
					kind: AgentWorkKind::Goal, title: "Assistant".into(),
					instructions: "Help the user manage their Agents and teams. Keep continuing responsibilities only when the user delegates them.".into(),
					codex_thread_id: None, status: AgentWorkStatus::Wait,
					dispatch_state: AgentDispatchState::Idle, active_turn_id: None,
					next_check_at_micros: None, created_at_micros: now, updated_at_micros: now,
				}).await.map_err(|_| "Assistant could not be set up")?;

				Ok(assistant.id)
			},
			AgentActionDto::DiscardEmptyWork { work_id } => {
				store.discard_empty_agent_work(work_id.as_str().into()).await.map_err(|error| {
					match error {
						StoreError::InvalidInput(_) => AgentHostError::Rejected(
							"This draft contains work and cannot be deleted.",
						),
						_ => AgentHostError::Unknown(
							"Draft deletion could not be confirmed. Refresh before trying again.",
						),
					}
				})?;

				Ok(work_id.as_str().into())
			},

			AgentActionDto::AddProject { project_id, directory } =>
				AgentCoordinator::register_project(store, project_id.as_str(), directory.as_str())
					.await
					.map_err(|_| {
						AgentHostError::Rejected(
							"Workspace folder could not be added. Check that the folder is available.",
						)
					}),
			AgentActionDto::SetProjectLead { project_id, agent_id } => {
				store
					.set_project_lead(project_id.as_str().into(), agent_id.as_str().into())
					.await
					.map_err(|_| {
						AgentHostError::Rejected("Select an existing Project and Agent")
					})?;

				Ok(project_id.as_str().into())
			},
			// When Codex is unavailable, only an unbound project can be removed.
			// A native binding still requires a confirmed deletion through the host.
			AgentActionDto::DeleteProject { project_id } if self.agent.is_none() => {
				AgentCoordinator::delete_project(store, None, project_id.as_str()).await.map_err(
					|error| match error {
						crate::AgentError::Rejected(_) => AgentHostError::Rejected(
							"Connect to Codex before removing this project.",
						),
						_ => AgentHostError::Unknown(
							"Project deletion could not be confirmed. Refresh before trying again.",
						),
					},
				)?;
				Ok(project_id.as_str().into())
			},
			AgentActionDto::ScheduleWake { agent_id, wake } => {
				store.schedule_agent_wake(agent_id.as_str().into(), key, wake).await.map_err(
					|_| {
						AgentHostError::Rejected(
							"Could not save the duty. Select an existing Agent and a future time.",
						)
					},
				)?;

				Ok(agent_id.as_str().into())
			},
			AgentActionDto::CancelWake { agent_id, wake_id } => {
				store
					.cancel_agent_wake(agent_id.as_str().into(), key, wake_id.as_str().into())
					.await
					.map_err(|_| {
						AgentHostError::Rejected("Could not cancel the scheduled duty.")
					})?;

				Ok(agent_id.as_str().into())
			},
			AgentActionDto::SetReviewDetails { settings_id, expected_revision, review_details } => {
				if settings_id.as_str() != "guardian-global" {
					return Err("Invalid global settings identity".into());
				}

				store.set_review_details(expected_revision, review_details).await.map_err(
					|_| {
						AgentHostError::Rejected(
							"Review record settings changed. Refresh before saving.",
						)
					},
				)?;

				Ok("guardian-global".into())
			},
			// Only delegated Agent creation admits new work through a live coordinator.
			AgentActionDto::ManageAssistant { agent_id, command }
				if !matches!(command, AssistantCommand::CreateAgent { .. }) =>
			{
				AgentCoordinator::save_assistant_command(
					store,
					agent_id.as_str(),
					&key,
					command,
					true,
				)
				.await
				.map_err(|_| {
					AgentHostError::Rejected(
						"Assistant settings could not be saved. Check the current Assistant and selected scopes.",
					)
				})?;
				Ok(agent_id.as_str().into())
			},
			AgentActionDto::ManageWork { agent_id, command } if work_portfolio::local(&command) =>
				work_portfolio::save(store, agent_id.as_str(), key, command).await,
			action => {
				let Some(agent) = &self.agent else {
					return Err(offline(&action));
				};
				agent.submit(key, action).await
			},
		}
	}
}

fn offline(action: &AgentActionDto) -> AgentHostError {
	AgentHostError::Rejected(match action {
		AgentActionDto::ManageWork {
			command: decodex_core::work::WorkCommand::Assign { .. },
			..
		} =>
			"Work was not saved or started. Check Accounts and Components in Settings, then try again.",
		AgentActionDto::ManageWork {
			command: decodex_core::work::WorkCommand::Start { reply: Some(_), .. },
			..
		} =>
			"Your answer was not saved or sent. Check Accounts and Components in Settings, or save the answer only.",
		AgentActionDto::ManageWork {
			command: decodex_core::work::WorkCommand::Start { .. },
			..
		} =>
			"This task is still saved. Check Accounts and Components in Settings, then start it again.",
		AgentActionDto::ManageWork {
			command:
				decodex_core::work::WorkCommand::StartPlan { .. }
				| decodex_core::work::WorkCommand::ResolvePlan {
					choice: decodex_core::work::PlanChoice::Start,
					..
				},
			..
		} => "The plan has not started. Check Accounts and Components in Settings, then try again.",
		_ =>
			"The Agent service is unavailable. Check Accounts and Components in Settings, then try again.",
	})
}

#[cfg(test)]
mod tests {
	use super::ProductStore;
	use decodex_core::DecodexRoot;
	use decodex_database::SqliteStore;
	use std::fs;

	fn local_workspace() -> (tempfile::TempDir, SqliteStore, super::ServiceApplication) {
		use crate::conversation::ConversationCapability;
		use decodex_protocol::{
			CURRENT_VERSION, ConversationUnavailableReason, DoctorCheck, DoctorComponent,
			DoctorIssue, DoctorReport, DoctorStatus, ServerId,
		};

		let directory = tempfile::tempdir().unwrap();
		let root = DecodexRoot::new(directory.path().canonicalize().unwrap()).unwrap();
		let store = SqliteStore::open(&root.paths()).unwrap();
		let report = DoctorReport::new(
			ServerId::new("20000000-0000-4000-8000-000000000002").unwrap(),
			CURRENT_VERSION,
			DoctorComponent::ALL
				.into_iter()
				.map(|component| {
					DoctorCheck::new(component, DoctorStatus::Unavailable(DoctorIssue::NotProbed))
				})
				.collect(),
		)
		.unwrap();
		let app = super::ServiceApplication::new(
			ProductStore::Available(store.clone()),
			None,
			None,
			None,
			ConversationCapability::Unavailable(ConversationUnavailableReason::AccountService),
			report,
		);

		(directory, store, app)
	}

	#[tokio::test]
	async fn local_settings_keep_their_owner_and_validation_without_a_codex_process() {
		use decodex_core::assistant::{AssistantCommand, AssistantSettings, RagflowConnection};
		use decodex_protocol::{AgentActionDto as Action, EntityId};

		let (_directory, store, app) = local_workspace();
		let id = |name: &str| EntityId::new(name).unwrap();
		app.submit_agent_action(
			"init".into(),
			Action::CreateAssistant { agent_id: id("assistant") },
		)
		.await
		.unwrap();
		let configure = |name: &str, credential: &str| Action::ManageAssistant {
			agent_id: id(name),
			command: AssistantCommand::Configure {
				settings: AssistantSettings {
					ragflow: Some(RagflowConnection {
						url: "http://127.0.0.1:9180".into(),
						credential_id: credential.into(),
						user_id: "local".into(),
						dataset_ids: Vec::new(),
						memory_id: Some("private".into()),
						ingest_chats: false,
					}),
					..Default::default()
				},
			},
		};
		let credential = "a".repeat(64);
		assert!(
			app.submit_agent_action("other".into(), configure("other", &credential)).await.is_err()
		);
		assert!(
			app.submit_agent_action("invalid".into(), configure("assistant", "unknown"))
				.await
				.is_err()
		);
		for _ in 0..2 {
			app.submit_agent_action("save".into(), configure("assistant", &credential))
				.await
				.unwrap();
		}
		let saved = store.assistant_settings("assistant".into()).await.unwrap().unwrap();
		assert_eq!(saved.ragflow.unwrap().credential_id, credential);
		let work = store.get_agent_work_item("assistant".into()).await.unwrap();
		assert!(work.codex_thread_id.is_none());
		assert!(work.active_turn_id.is_none());
	}

	#[tokio::test]
	async fn local_settings_allow_schedule_changes_and_preserve_revision_checks_offline() {
		use decodex_core::agent_schedule::AgentWake;
		use decodex_protocol::{AgentActionDto as Action, EntityId};

		let (_directory, store, app) = local_workspace();
		let id = |name: &str| EntityId::new(name).unwrap();
		app.submit_agent_action(
			"init".into(),
			Action::CreateAssistant { agent_id: id("assistant") },
		)
		.await
		.unwrap();
		let update = || Action::SetReviewDetails {
			settings_id: id("guardian-global"),
			expected_revision: 1,
			review_details: true,
		};
		app.submit_agent_action("show".into(), update()).await.unwrap();
		assert!(app.submit_agent_action("stale".into(), update()).await.is_err());
		assert!(store.guardian_state().await.unwrap().settings.review_details);
		let wake = AgentWake {
			watch_thread_ids: Vec::new(),
			watch_work_id: None,
			id: "check".into(),
			instruction: "Review this forecast.".into(),
			authority_event_id: 0,
			due_at_micros: Some(super::application_unix_micros().unwrap() + 300_000_000),
			interval_seconds: None,
		};
		let plan = Action::ScheduleWake { agent_id: id("assistant"), wake };
		let cancel = Action::CancelWake { agent_id: id("assistant"), wake_id: id("check") };
		app.submit_agent_action("plan".into(), plan).await.unwrap();
		app.submit_agent_action("cancel".into(), cancel).await.unwrap();
		assert!(
			store.get_agent_work_item("assistant".into()).await.unwrap().codex_thread_id.is_none()
		);
	}

	#[tokio::test]
	async fn local_workspace_changes_do_not_need_a_codex_process_or_touch_native_bindings() {
		use crate::agent::AgentCoordinator;
		use decodex_protocol::{AgentActionDto as Action, EntityId, WireText};

		let (directory, store, app) = local_workspace();
		let id = |value: &str| EntityId::new(value).unwrap();
		let discard = |key: &str| Action::DiscardEmptyWork { work_id: id(key) };
		store
			.create_assistant(AgentCoordinator::new_conversation_work("assistant").unwrap())
			.await
			.unwrap();
		for owner in ["empty", "bound"] {
			store
				.reserve_agent_voice_draft(
					AgentCoordinator::new_conversation_work(owner).unwrap(),
					None,
					None,
				)
				.await
				.unwrap();
		}
		store.bind_agent_thread("bound".into(), "native-thread".into()).await.unwrap();
		assert_eq!(
			app.submit_agent_action("remove".into(), discard("empty")).await.unwrap(),
			"empty"
		);
		assert!(store.get_agent_work_item("empty".into()).await.is_err());
		for owner in ["assistant", "bound"] {
			assert!(
				app.submit_agent_action(format!("keep-{owner}"), discard(owner)).await.is_err()
			);
			assert!(store.get_agent_work_item(owner.into()).await.is_ok());
		}
		let path = directory.path().join("trips");
		fs::create_dir(&path).unwrap();
		let add = |name: &str| Action::AddProject {
			project_id: id(name),
			directory: WireText::new(path.to_str().unwrap()).unwrap(),
		};
		let remove = |name: &str| Action::DeleteProject { project_id: id(name) };
		assert_eq!(app.submit_agent_action("add".into(), add("trips")).await.unwrap(), "trips");
		app.submit_agent_action(
			"lead".into(),
			Action::SetProjectLead { project_id: id("trips"), agent_id: id("assistant") },
		)
		.await
		.unwrap();
		assert_eq!(store.projects().await.unwrap()[0].lead_agent_id.as_deref(), Some("assistant"));
		assert_eq!(
			app.submit_agent_action("delete".into(), remove("trips")).await.unwrap(),
			"trips"
		);
		assert!(store.projects().await.unwrap().is_empty());
		assert!(path.exists());
		app.submit_agent_action("linked".into(), add("linked")).await.unwrap();
		store
			.bind_native_project("linked".into(), "native-project".into(), "Trips".into())
			.await
			.unwrap();
		assert!(app.submit_agent_action("preserve".into(), remove("linked")).await.is_err());
		assert_eq!(
			store.projects().await.unwrap()[0].native_project_id.as_deref(),
			Some("native-project")
		);
	}
}
