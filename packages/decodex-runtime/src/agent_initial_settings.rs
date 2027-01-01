//! Bootstrap the shared native connection from a real first user conversation.
use std::{
	env, fs,
	io::ErrorKind,
	time::{SystemTime, UNIX_EPOCH},
};

use crate::{
	agent::registration,
	agent_host::{
		AccountId, AgentConfig, AgentCoordinator, AgentDispatchState, AgentError, AgentHost,
		AgentStartup, ServerEvent, Value, mpsc::Receiver,
	},
	work_portfolio,
};
use decodex_core::work::ThreadRegistration;
use decodex_database::{AgentWorkItem, AgentWorkKind, SqliteStore};
use decodex_protocol::{
	AgentExecutionOverrides, AgentModelDto, ConversationWorkingDirectory,
	InitialModelCatalogRequest, InitialModelCatalogResult, ModelCatalogPurpose,
};

impl AgentHost {
	pub(super) async fn register_offline_thread(
		&self,
		thread: &str,
		relation: ThreadRegistration,
		active: &mut Option<(String, AgentCoordinator, Receiver<ServerEvent>)>,
	) -> Result<(), AgentError> {
		let root = self.store.agent_connection_root().await?;
		let bootstrap = root.as_ref().is_none_or(|item| {
			item.kind == AgentWorkKind::Goal
				&& item.dispatch_state == AgentDispatchState::Idle
				&& item.codex_thread_id.as_deref() == Some(thread)
		});
		let saved = match &root {
			Some(item) if bootstrap => self.store.read_agent_root_settings(&item.id).await?,
			_ => None,
		};
		let need_settings = bootstrap && saved.is_none();
		let admitted = self
			.runtime
			.visible_stored_thread(thread, need_settings)
			.await
			.map_err(|reason| AgentError::Rejected(reason.into()))?;

		// Snapshot reads can run while the actor is attaching the first connection.
		if bootstrap {
			self.startup.send_replace(AgentStartup::Initializing);
		}

		let result = async {
			let (connection, settings) = if let Some(config) = admitted.config {
				let mut encoded = serde_json::to_value(&config)
					.map_err(|_| AgentError::Invalid("Invalid conversation settings".into()))?;

				encoded["account_id"] = serde_json::json!(admitted.account.as_str());

				(Some((config, Some(admitted.account))), Some(encoded.to_string()))
			} else if let Some(encoded) = saved {
				let connection = super::decode_settings(&encoded).ok_or_else(|| {
					AgentError::Invalid("Invalid saved connection settings".into())
				})?;

				(Some(connection), None)
			} else {
				(None, None)
			};
			let item = registration::bind(
				&self.store,
				&admitted.row,
				admitted.candidate,
				relation,
				settings,
			)
			.await?;

			if let Some((config, account)) = connection {
				// Only attach the account process. Recovery resumes active native Goals
				// and can dispatch pending input, neither of which registration requests.
				*active = self
					.connect(&item.id, format!("register-{}", super::now()), config, account, None)
					.await
					.ok();
			}

			Ok(())
		}
		.await;

		if bootstrap {
			self.startup.send_replace(AgentStartup::Finished(None));
		}

		result
	}

	pub(super) async fn initial_agent_settings(
		&self,
		root: &AgentWorkItem,
	) -> Option<(AgentConfig, Option<AccountId>)> {
		let execution = pending_creation_input(&self.store, root).await?;

		self.initial_settings_for_execution(root, execution).await
	}

	pub(super) async fn initial_settings_for_execution(
		&self,
		root: &AgentWorkItem,
		execution: AgentExecutionOverrides,
	) -> Option<(AgentConfig, Option<AccountId>)> {
		if root.codex_thread_id.is_some() || root.dispatch_state != AgentDispatchState::Idle {
			return None;
		}

		let selected = self.store.work_directory(root.id.clone()).await.ok()?;
		let catalog_cwd = selected
			.clone()
			.or_else(|| env::var_os("HOME").map(|home| home.to_string_lossy().into_owned()))?;
		let directory = ConversationWorkingDirectory::new(catalog_cwd).ok()?;
		let mut effort = execution.reasoning_effort.clone();
		let catalog = self
			.runtime
			.initial_execution_catalog(
				&format!("agent-initial-{}", root.id),
				InitialModelCatalogRequest {
					working_directory: directory,
					purpose: ModelCatalogPurpose::Agent,
					account_id: None,
				},
			)
			.await;
		let model =
			if let InitialModelCatalogResult::Available {
				defaults: Some(defaults), models, ..
			} = catalog
			{
				let managed = execution
					.reasoning_effort
					.is_none()
					.then(|| defaults.managed.model.clone())
					.flatten();
				let selected = execution
					.model
					.or(managed)
					.or(defaults.configured.model)
					.or_else(|| defaults.catalog_model.clone())?;
				let now = SystemTime::now()
					.duration_since(UNIX_EPOCH)
					.ok()
					.and_then(|time| i64::try_from(time.as_secs()).ok());

				if let Some((target, _)) = now.and_then(|now| {
					AgentModelDto::unavailable_default(
						selected.as_str(),
						&models,
						defaults.catalog_model.as_ref(),
						now,
					)
				}) {
					if effort.as_ref().is_some_and(|value| !target.efforts.contains(value)) {
						effort = target.default_effort.clone();
					}

					target.model.clone()
				} else {
					selected
				}
			} else {
				execution.model?
			};
		let effort = effort.map(|effort| effort.as_str().to_owned());
		let mut config = AgentConfig::with_optional_effort(model.as_str().into(), effort, selected);

		config.worker_effort.clone_from(&config.agent_effort);

		let encoded = serde_json::to_string(&config).ok()?;

		self.store.bind_agent_root_settings(&root.id, &encoded).await.ok()?;

		Some((config, None))
	}
}

/// A removed project must not prevent the shared read connection from starting.
/// This changes only the process directory, never the saved thread configuration.
pub(super) fn restore_process_directory(cwd: &str) -> Option<String> {
	if fs::metadata(cwd).is_err_and(|error| error.kind() == ErrorKind::NotFound) {
		env::var("HOME").ok()
	} else {
		None
	}
}

pub(super) async fn restore_candidate(
	store: &SqliteStore,
) -> Option<(AgentWorkItem, Option<String>)> {
	let root = store.agent_connection_root().await.ok()??;
	let saved = store.read_agent_root_settings(&root.id).await.ok()?;

	Some((root, saved))
}

async fn pending_creation_input(
	store: &SqliteStore,
	root: &AgentWorkItem,
) -> Option<AgentExecutionOverrides> {
	// Never reconstruct creation settings for an admitted or uncertain native effect.
	if root.codex_thread_id.is_some() || root.dispatch_state != AgentDispatchState::Idle {
		return None;
	}

	let events = store.list_agent_wake_events(root.id.clone(), 100).await.ok()?;
	let Some(input) = events.iter().find(|e| {
		matches!(e.event_kind.as_str(), "user_message" | "assistant_instruction")
			&& e.delivered_turn_id.is_none()
	}) else {
		// The first request can be an explicit Work assignment. Keep its original
		// tool authority and use the same native defaults as a new conversation.
		return events
			.iter()
			.any(|event| {
				event.work_item_id == root.id
					&& event.delivered_turn_id.is_none()
					&& event.event_kind == "followup_due"
					&& serde_json::from_str(&event.payload)
						.is_ok_and(|value| work_portfolio::assigned_goal(event, &value).is_some())
			})
			.then(AgentExecutionOverrides::default);
	};
	let payload: Value = serde_json::from_str(&input.payload).ok()?;

	if payload["source"] != "user"
		&& !(input.event_kind == "assistant_instruction" && payload["source"] == "assistant")
	{
		return None;
	}

	let execution: AgentExecutionOverrides = payload
		.pointer("/options/execution")
		.map(|value| serde_json::from_value(value.clone()))
		.transpose()
		.ok()?
		.unwrap_or_default();

	Some(execution)
}

#[cfg(test)]
mod tests {
	use std::{env, fs};

	use crate::{
		AgentCoordinator,
		agent_host::initial_settings::{self, AgentDispatchState},
		work_portfolio,
	};
	use decodex_core::{
		DecodexRoot,
		work::{Work, WorkCommand, WorkRequirements, WorkState},
	};
	use decodex_database::{EnqueueAgentEvent, SqliteStore};

	#[test]
	fn a_removed_project_only_changes_the_shared_connection_directory() {
		let directory = tempfile::tempdir().unwrap();
		let removed = directory.path().join("removed-project");
		let cwd = removed.to_str().unwrap();

		assert_eq!(initial_settings::restore_process_directory(cwd), env::var("HOME").ok());

		fs::create_dir(&removed).unwrap();

		assert_eq!(initial_settings::restore_process_directory(cwd), None);

		fs::remove_dir(&removed).unwrap();
		fs::write(&removed, "Not a directory").unwrap();

		assert_eq!(
			initial_settings::restore_process_directory(cwd),
			None,
			"invalid existing targets still pass through native directory admission"
		);
	}

	#[tokio::test]
	async fn the_first_work_assignment_can_connect_without_a_chat_message() {
		let temporary = tempfile::tempdir().unwrap();
		let root = DecodexRoot::new(temporary.path().canonicalize().unwrap()).unwrap();
		let store = SqliteStore::open(&root.paths()).unwrap();
		let item =
			AgentCoordinator::reserve_root(&store, "sage", "Check an exhibit").await.unwrap();
		let work = Work {
			id: "label".into(),
			project_id: None,
			owner_agent_id: item.id.clone(),
			title: "Exhibit".into(),
			requirements: WorkRequirements {
				id: "r1".into(),
				goal: "Prepare an exhibit label".into(),
				criteria: "Give the date and station".into(),
				source: "user".into(),
			},
			state: WorkState::Open,
			reason: None,
			resume_condition: None,
			user_hold: false,
			assessment: None,
		};
		let local = WorkCommand::Create { work: Work { id: "saved".into(), ..work.clone() } };

		assert!(!work_portfolio::starts_work(&local));

		store.apply_work_command(item.id.clone(), "save".into(), local, true).await.unwrap();

		assert!(initial_settings::restore_candidate(&store).await.is_none());

		let start = WorkCommand::Assign { work };

		assert!(work_portfolio::starts_work(&start));

		store.apply_work_command(item.id.clone(), "start".into(), start, true).await.unwrap();

		drop(store);

		let store = SqliteStore::open(&root.paths()).unwrap();
		let (owner, settings) = initial_settings::restore_candidate(&store).await.unwrap();

		assert_eq!(owner.id, item.id);
		assert!(settings.is_none());
		assert_eq!(
			initial_settings::pending_creation_input(&store, &owner).await,
			Some(Default::default())
		);

		let hold = |held| WorkCommand::SetHold {
			work_id: "label".into(),
			expected_requirements: "r1".into(),
			held,
		};

		store.apply_work_command(item.id.clone(), "pause".into(), hold(true), true).await.unwrap();

		assert!(initial_settings::restore_candidate(&store).await.is_none());
		assert!(initial_settings::pending_creation_input(&store, &owner).await.is_none());

		store
			.apply_work_command(item.id.clone(), "resume".into(), hold(false), true)
			.await
			.unwrap();

		let events = store.list_agent_wake_events(item.id.clone(), 100).await.unwrap();

		assert_eq!(events.len(), 1);
		assert_eq!(events[0].event_kind, "followup_due");
		assert_eq!(
			work_portfolio::assigned_goal(
				&events[0],
				&serde_json::from_str(&events[0].payload).unwrap()
			),
			Some("Prepare an exhibit label")
		);
		assert!(initial_settings::restore_candidate(&store).await.is_some());
	}

	#[tokio::test]
	async fn first_project_input_restores_past_an_idle_assistant_without_native_replay() {
		let temporary = tempfile::tempdir().unwrap();
		let root = DecodexRoot::new(temporary.path().canonicalize().unwrap()).unwrap();
		let store = SqliteStore::open(&root.paths()).unwrap();

		store
			.create_assistant(decodex_database::AgentWorkItem {
				id: "assistant".into(),
				parent_goal_id: None,
				kind: decodex_database::AgentWorkKind::Goal,
				title: "Assistant".into(),
				instructions: "Help the user.".into(),
				codex_thread_id: None,
				dispatch_state: AgentDispatchState::Idle,
				active_turn_id: None,
				status: decodex_database::AgentWorkStatus::Wait,
				next_check_at_micros: None,
				created_at_micros: 1,
				updated_at_micros: 1,
			})
			.await
			.unwrap();

		assert!(initial_settings::restore_candidate(&store).await.is_none());
		assert!(store.list_agent_wake_events("assistant".into(), 100).await.unwrap().is_empty());

		store
			.register_project(
				"market".into(),
				"Market".into(),
				temporary.path().display().to_string(),
			)
			.await
			.unwrap();

		let input = EnqueueAgentEvent {
   source_event_id: "first-input".into(), work_item_id: "sage".into(), event_kind: "user_message".into(),
   payload: serde_json::json!({"source":"user","options":{"execution":{"model":"selected-model","reasoning_effort":"high"}}}).to_string(),
  };
		let item =
			AgentCoordinator::create_conversation(&store, "sage", input, Some("market".into()))
				.await
				.unwrap();
		let selected = initial_settings::pending_creation_input(&store, &item).await.unwrap();

		assert_eq!(initial_settings::restore_candidate(&store).await.unwrap().0.id, "sage");
		assert_eq!(selected.model.as_ref().unwrap().as_str(), "selected-model");
		assert_eq!(selected.reasoning_effort.as_ref().unwrap().as_str(), "high");
		assert_eq!(store.list_agent_work_items().await.unwrap().len(), 2);

		drop(store);

		let store = SqliteStore::open(&root.paths()).unwrap();

		assert_eq!(initial_settings::pending_creation_input(&store, &item).await, Some(selected));
		assert_eq!(initial_settings::restore_candidate(&store).await.unwrap().0.id, "sage");

		let mut admitted = item.clone();

		admitted.codex_thread_id = Some("native-thread".into());

		assert!(initial_settings::pending_creation_input(&store, &admitted).await.is_none());

		let mut uncertain = item;

		uncertain.dispatch_state = AgentDispatchState::Unknown;

		assert!(initial_settings::pending_creation_input(&store, &uncertain).await.is_none());
	}

	#[tokio::test]
	async fn live_only_threads_do_not_replace_the_saved_connection_owner_after_restart() {
		let temporary = tempfile::tempdir().unwrap();
		let root = DecodexRoot::new(temporary.path().canonicalize().unwrap()).unwrap();
		let store = SqliteStore::open(&root.paths()).unwrap();
		let mut owner = AgentCoordinator::reserve_root(&store, "live-only", "Voice").await.unwrap();

		store.bind_agent_thread("live-only".into(), "live-thread".into()).await.unwrap();

		owner.id = "connection-owner".into();
		owner.created_at_micros += 1;
		owner.updated_at_micros += 1;

		store.create_agent_work_item(owner).await.unwrap();

		let config = crate::AgentConfig::new("fixture-model".into(), "high".into(), "/tmp".into());
		let encoded = serde_json::to_string(&config).unwrap();

		store.bind_agent_root_settings("connection-owner", &encoded).await.unwrap();

		drop(store);

		let store = SqliteStore::open(&root.paths()).unwrap();
		let (owner, saved) = initial_settings::restore_candidate(&store).await.unwrap();

		assert_eq!(owner.id, "connection-owner");
		assert_eq!(saved.as_deref(), Some(encoded.as_str()));
		assert_eq!(
			store.get_agent_work_item("live-only".into()).await.unwrap().codex_thread_id.as_deref(),
			Some("live-thread")
		);
		assert!(store.read_agent_root_settings("live-only").await.unwrap().is_none());
		assert!(store.list_agent_wake_events("live-only".into(), 100).await.unwrap().is_empty());
	}
}
