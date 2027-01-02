//! Single service-owned Agent actor. The existing Conversation runtime owns its account process.

#[path = "agent_conversation_search.rs"] mod conversation_search;
#[path = "agent_initial_settings.rs"] mod initial_settings;
#[path = "agent_prompt_edit_host.rs"] mod prompt_edit;
#[path = "agent_prompt_upload_host.rs"] mod prompt_upload;
#[path = "agent_recap/host.rs"] mod recap;
#[path = "agent_sample_host.rs"] mod sample;
#[path = "agent_spend.rs"] mod spend;
#[path = "agent_titles/host.rs"] mod titles;
#[path = "agent_voice_presentation.rs"] mod voice_presentation;
#[path = "agent_weather.rs"] mod weather;

use std::{
	env,
	fmt::{Display, Formatter},
	future::{self, Future},
	path::Path,
	sync::Arc,
	time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde_json::Value;
use sha2::{Digest, Sha256};
use timeline::side_chat::SideChatHistory;
use tokio::{
	sync::{Mutex, mpsc, oneshot, watch},
	time::{self, MissedTickBehavior},
};

use crate::{
	AgentConfig, AgentCoordinator, AgentError,
	account_observation::AccountObservationService,
	agent::{
		self, AgentInputExtras,
		managed_tools::Input,
		misalignment, native_subagents, registration,
		research::{self, Events},
		task_history, timeline,
		timeline::{MAX_TIMELINE_BYTES, media::Transfers, metrics},
		workspace,
	},
	agent_api_pricing::{self, speed::Catalog},
	agent_app_exposure, agent_capabilities, agent_context_settings, agent_detail, agent_hooks,
	agent_integrations, agent_item_context, agent_live_settings, agent_memory,
	agent_model_settings, agent_models, agent_native_goal, agent_permissions, agent_read_state,
	agent_recap::Recaps,
	agent_resources,
	agent_sample::Samples,
	agent_search_settings, agent_skills, agent_slots,
	agent_titles::Titles,
	agent_transcript::Transcripts,
	agent_usage_estimate::{self, SourceKey},
	agent_visibility, agent_voice, agent_voice_settings,
	conversation::{AgentLaunchError, AgentRouteBlock, ConversationRuntime, StartAgentProcess},
	dictation::DictationGateway,
	mcp_login::{self, McpLoginGateway},
	native_agents, native_board, native_config_warning,
	startup_trace::Phase,
	work_portfolio,
};
use decodex_codex::app_server_client::{
	AppServerClient, ClientError, ServerEvent, ThreadArchiveState,
};
use decodex_core::{
	AccountId, AccountSelectionRecovery, PermissionMode,
	work::{ThreadRegistration, WorkCommand},
};
use decodex_database::{
	AgentAutomationOutcome, AgentAutomationRunReceipt, AgentDispatchState, AgentMisalignment,
	AgentRecoveryKind, AgentScheduledFollowupKind, AgentScheduledFollowupReceipt, AgentWorkStatus,
	EnqueueAgentEvent, SqliteStore, StoreError,
};
use decodex_protocol::{
	AgentAccountQuotaRecovery, AgentActionDto, AgentActivityDetailCursor, AgentAppExposureResult,
	AgentArchiveResult, AgentAttachmentDto, AgentAutomationHistoryResult, AgentAutomationRun,
	AgentAutomationRunStatus, AgentAutomationSchedule, AgentCapabilitiesResult,
	AgentContextFeature, AgentContextSettingsResult, AgentHookSettingsState,
	AgentIntegrationsResult, AgentLiveReviewerState, AgentMediaRequest, AgentMediaResult,
	AgentMemoryResult, AgentModelSelectionState, AgentModelSettingsResult, AgentNativeGoalResult,
	AgentPermissionState, AgentQuestionAnswer, AgentReadStateResult, AgentRequestedDecision,
	AgentResourcesResult, AgentScheduledFollowupOccurrence, AgentScheduledFollowupOrigin,
	AgentScheduledFollowupResult, AgentSearchSettingsResult, AgentSkillsResult, AgentSnapshotDto,
	AgentStartDto, AgentTimelinePage, AgentTimelineResult, AgentToolExposureSurface,
	AgentTranscriptRequest, AgentTranscriptResult, AgentUsageEstimateResult, AgentVoicePhase,
	AgentVoiceRequest, AgentVoiceSettingsResult, AgentVoiceStatus, ConversationMatches,
	ConversationSearchMatcher, ConversationSearchOptions, ConversationWorkingDirectory,
	DictationRequest, DictationStatus, EntityId, HistoryText, ItemContextRequest,
	ItemContextResult, MAX_AUTOMATION_HISTORY_RUNS, MAX_SCHEDULED_FOLLOWUP_OCCURRENCES,
	MAX_WIRE_TEXT_BYTES, McpLoginPhase, McpLoginRequest, McpLoginStatus, NativeBoardPage,
	NativeThreadPage, ResourceOwnersRequest, WireText,
};
use prompt_edit::Reviews;
use weather::CachedWeather;

type Reply = oneshot::Sender<Result<String, AgentHostError>>;

const COMMAND_DEADLINE: Duration = Duration::from_secs(60);
const RECOVERY_MIN_DELAY: Duration = Duration::from_secs(15);
const RECOVERY_MAX_DELAY: Duration = Duration::from_secs(60);

#[derive(Debug)]
pub(crate) enum AgentHostError {
	Registration(String),
	Rejected(&'static str),
	Unknown(&'static str),
}
impl Display for AgentHostError {
	fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
		match self {
			Self::Rejected(message) | Self::Unknown(message) => formatter.write_str(message),
			Self::Registration(message) => formatter.write_str(message),
		}
	}
}

impl From<&'static str> for AgentHostError {
	fn from(message: &'static str) -> Self {
		Self::Rejected(message)
	}
}

#[derive(Clone, Copy)]
enum AgentStartup {
	Initializing,
	Finished(Option<AgentAccountQuotaRecovery>),
}

#[derive(Clone)]
pub(crate) struct AgentHost {
	startup: watch::Sender<AgentStartup>,
	skill_roots: Result<crate::agent_skill_roots::RuntimeSkillRoots, &'static str>,
	observations: Option<AccountObservationService>,
	recovery_cursor: Arc<Mutex<Option<String>>>,
	prompt_edits: Reviews,
	side_chats: SideChatHistory,
	recaps: Recaps,
	titles: Titles,
	samples: Samples,
	transcripts: Transcripts,
	media: Transfers,
	weather_cache: Arc<Mutex<Option<CachedWeather>>>,
	api_prices: crate::agent_api_pricing::Prices,
	pub(crate) speed_rates: crate::agent_api_pricing::Prices<Catalog>,
	archive_visibility: Arc<Mutex<crate::agent_visibility::ArchiveVisibility>>,
	voice: crate::agent_voice::VoiceGateway,
	dictation: DictationGateway,
	mcp_login: McpLoginGateway,
	store: SqliteStore,
	runtime: ConversationRuntime,
	sender: mpsc::Sender<Request>,
	receiver: Arc<Mutex<Option<mpsc::Receiver<Request>>>>,
}
impl AgentHost {
	pub(crate) fn new(store: SqliteStore, runtime: ConversationRuntime) -> Self {
		let (sender, receiver) = mpsc::channel(32);

		Self {
			speed_rates: crate::agent_api_pricing::Prices::new(
				store.path().with_file_name("speed-rates-cache.json"),
			),
			api_prices: crate::agent_api_pricing::Prices::new(
				store.path().with_file_name("api-pricing-cache.json"),
			),
			startup: watch::channel(AgentStartup::Initializing).0,
			observations: None,
			skill_roots: crate::agent_skill_roots::RuntimeSkillRoots::from_environment(),
			recovery_cursor: Default::default(),
			voice: crate::agent_voice::VoiceGateway::new(),
			recaps: Default::default(),
			titles: Default::default(),
			samples: Default::default(),
			transcripts: Default::default(),
			media: Default::default(),
			prompt_edits: Default::default(),
			side_chats: Default::default(),
			weather_cache: Arc::new(Mutex::new(None)),
			archive_visibility: Default::default(),
			dictation: Default::default(),
			mcp_login: Default::default(),
			store,
			runtime,
			sender,
			receiver: Arc::new(Mutex::new(Some(receiver))),
		}
	}

	pub(crate) fn with_observations(
		mut self,
		observations: Option<AccountObservationService>,
	) -> Self {
		self.observations = observations;

		self
	}

	async fn recover_models(
		&self,
		agent: &AgentCoordinator,
		events: &mpsc::Receiver<ServerEvent>,
	) -> Result<(), AgentError> {
		let Some(observations) = &self.observations else {
			return Ok(());
		};

		if !events.is_empty() {
			return Ok(());
		}

		let mut items: Vec<_> = self
			.store
			.list_agent_work_items()
			.await?
			.into_iter()
			.filter(|work| {
				work.status != AgentWorkStatus::Resolved
					&& work.dispatch_state == AgentDispatchState::Idle
					&& work.codex_thread_id.is_some()
			})
			.collect();

		items.sort_by(|a, b| a.id.cmp(&b.id));

		let previous = self.recovery_cursor.lock().await.clone();
		let next = items
			.iter()
			.position(|work| previous.as_ref().is_none_or(|last| work.id > *last))
			.unwrap_or(0);

		if !items.is_empty() {
			items.rotate_left(next);
		}

		if let Some(work) = items.first() {
			*self.recovery_cursor.lock().await = Some(work.id.clone());

			let thread = work.codex_thread_id.as_deref().expect("filtered native thread");
			let result = time::timeout(
				Duration::from_secs(12),
				agent_models::recover_ordinary_model(
					&self.store,
					|| async {
						let source = self.timeline_source(&work.id, thread).await?;

						(agent.native_generation() == Some(&source.key.generation))
							.then_some(source)
					},
					|account, revision| async move { observations.recovery(&account, revision).await },
					events,
				),
			)
			.await
			.map_err(|_| AgentError::Invalid("model recovery observation timed out".into()))
			.and_then(std::convert::identity);

			self.store
				.record_agent_recovery(
					work.id.clone(),
					AgentRecoveryKind::Model,
					result.err().as_ref().map(diagnostic),
				)
				.await?;
		}

		Ok(())
	}

	pub(crate) fn voice(&self, request: &AgentVoiceRequest) -> AgentVoiceStatus {
		self.voice.exchange(request)
	}

	pub(crate) fn misalignment_review_token(&self, review: &AgentMisalignment) -> Option<String> {
		let (_, client) = self.runtime.agent_catalog_client()?;

		client.live_misalignment_review(&review.thread_id, &review.turn_id).and_then(
			|(error, guard)| {
				(misalignment::details(&error) == review.details_json)
					.then(|| misalignment::review_token(review, &guard))
					.flatten()
			},
		)
	}

	pub(crate) async fn dictation(&self, request: &DictationRequest) -> DictationStatus {
		self.dictation.exchange(request, self.runtime.agent_client()).await
	}

	pub(crate) async fn mcp_login(&self, request: &McpLoginRequest) -> McpLoginStatus {
		let unavailable = || {
			mcp_login::status(
				request,
				McpLoginPhase::Disconnected,
				"The selected task connection is unavailable.",
			)
		};
		let Some((generation, client)) = self.runtime.agent_catalog_client() else {
			return unavailable();
		};
		let Ok(work) = self.store.get_agent_work_item(request.work_id().as_str().into()).await
		else {
			return unavailable();
		};
		let Some(thread) = work.codex_thread_id else {
			return unavailable();
		};
		let result = self
			.mcp_login
			.exchange(
				request,
				Some(crate::mcp_login::Source {
					generation: generation.clone(),
					thread: thread.clone(),
					client,
				}),
			)
			.await;
		let still_owned = self
			.store
			.get_agent_work_item(request.work_id().as_str().into())
			.await
			.ok()
			.is_some_and(|work| work.codex_thread_id.as_deref() == Some(thread.as_str()));

		if still_owned
			&& self.runtime.agent_catalog_client().is_some_and(|(current, _)| current == generation)
		{
			result
		} else {
			unavailable()
		}
	}

	async fn native_catalog_request(&self, method: &'static str, params: Value) -> Option<Value> {
		if let Some((generation, client)) = self.runtime.agent_catalog_client() {
			let raw = client.request(method, params).await.ok()?;

			(self.runtime.agent_catalog_client()?.0 == generation).then_some(raw)
		} else {
			self.runtime.offline_catalog_request(method, params).await
		}
	}

	pub(crate) async fn native_threads(
		&self,
		cursor: Option<&str>,
		search: Option<&str>,
	) -> Option<NativeThreadPage> {
		let params = registration::list_params(cursor, search, 25);
		let mut page =
			registration::page(&self.native_catalog_request("thread/list", params).await?)?;

		registration::name_projects(&mut page, |cursor| {
			self.native_catalog_request(
				"project/list",
				serde_json::json!({"cursor":cursor, "limit":100}),
			)
		})
		.await;

		Some(page)
	}

	/// The actor serializes adoption with management. Check visibility and mutate on one native
	/// connection.
	async fn manage_catalog_thread(
		&self,
		thread: &str,
		method: &'static str,
	) -> Result<String, AgentHostError> {
		if self
			.store
			.agent_work_item_for_thread(thread.into())
			.await
			.map_err(|_| "Could not verify the conversation owner.")?
			.is_some()
		{
			return Err(
				"This conversation is now managed in Decodex. Open it there to manage it.".into()
			);
		}

		let mut filter = registration::list_params(None, None, 1);

		filter["includedThreadIds"] = serde_json::json!([thread]);

		let target = serde_json::json!({"threadId":thread});
		let eligible = |raw: &Value, thread: &str| {
			raw["data"].as_array().and_then(|rows| rows.first()).is_some_and(|r| {
				registration::candidate(r).is_some_and(|c| c.thread_id == thread)
					&& r["status"]["type"] != "active"
			})
		};
		let unavailable = AgentHostError::Rejected(
			"The conversation is running or is no longer available in this list.",
		);
		let uncertain = AgentHostError::Unknown(
			"Codex did not confirm the change. Refresh the conversation list before retrying.",
		);

		if let Some((_, client)) = self.runtime.agent_catalog_client() {
			let raw = client
				.request("thread/list", filter)
				.await
				.map_err(|_| "Could not verify the current conversation.")?;

			if !eligible(&raw, thread) {
				return Err(unavailable);
			}

			let result = if method == "thread/delete" {
				client.thread_delete(thread).await
			} else {
				client.request(method, target).await.map(|_| ())
			};

			result.map_err(|e| {
				if matches!(
					agent::thread_mutation_error(e, thread),
					AgentError::ThreadOwnedElsewhere { .. }
				) {
					lifecycle_writer_conflict()
				} else {
					uncertain
				}
			})?;
		} else {
			let id = thread.to_owned();

			self.runtime
				.thread_metadata(move |child, _| {
					let raw = child.catalog_request("thread/list", filter)?;

					Some(if eligible(&raw, &id) {
						child.catalog_request(method, target).map(|_| ()).ok_or(uncertain)
					} else {
						Err(unavailable)
					})
				})
				.await
				.ok_or("Could not verify the current conversation.")?
				.1?;
		}

		Ok(thread.into())
	}

	pub(crate) async fn pinned_threads(&self, cursor: Option<&str>) -> Option<NativeThreadPage> {
		let raw =
			self.native_catalog_request("thread/list", registration::pinned_params(cursor)).await?;

		registration::catalog_page(&raw, crate::agent::registration::thread_summary)
	}

	pub(crate) async fn search_conversation(
		&self,
		work: &str,
		thread: &str,
		term: &str,
		options: ConversationSearchOptions,
		cursor: Option<&str>,
	) -> Option<ConversationMatches> {
		let matcher =
			(!options.is_default()).then(|| ConversationSearchMatcher::new(term, options));

		time::timeout(
			Duration::from_secs(25),
			self.search_conversation_pages(work, thread, term, matcher.as_ref(), cursor),
		)
		.await
		.ok()?
	}

	async fn search_conversation_pages(
		&self,
		work: &str,
		thread: &str,
		term: &str,
		matcher: Option<&ConversationSearchMatcher>,
		cursor: Option<&str>,
	) -> Option<ConversationMatches> {
		// A selective match can discard every occurrence in a native page. Carry a continuation
		// instead of scanning arbitrary history in a single request.
		const MAX_NATIVE_PAGES: usize = 3;

		let (mut native, mut native_cursor) = self.history_context(work, thread, cursor).await?;

		for page_number in 1..=MAX_NATIVE_PAGES {
			let source = self.timeline_source(work, &native).await?;
			let args = serde_json::json!({"searchTerm":term, "cursor":native_cursor});
			let mut value =
				task_history::native_history_search(&source.client, &args, &native).await.ok()?;
			let after = self.timeline_source(work, &native).await?;

			if !agent_usage_estimate::same_owner(&source, &after) {
				return None;
			}

			if let Some(matcher) = matcher {
				conversation_search::retain_matching(&mut value, matcher)?;
			}

			let mut page: ConversationMatches = serde_json::from_value(value).ok()?;
			let next = match page.next_cursor.take() {
				Some(cursor) => Some((native.clone(), Some(cursor.as_str().to_owned()))),
				None => self
					.store
					.previous_agent_context(work.into(), native.clone())
					.await
					.ok()?
					.map(|id| (id, None)),
			};

			if !page.data.is_empty() || next.is_none() || page_number == MAX_NATIVE_PAGES {
				page.next_cursor = next
					.map(|(n, c)| {
						WireText::new(AgentTimelinePage::assistant_cursor(thread, &n, c.as_deref()))
					})
					.transpose()
					.ok()?;

				return Some(page);
			}

			(native, native_cursor) = next?;
		}

		None
	}

	pub(crate) async fn item_context(&self, request: &ItemContextRequest) -> ItemContextResult {
		agent_item_context::read(
			|| self.timeline_source(request.work_id.as_str(), request.thread_id.as_str()),
			request,
		)
		.await
	}

	pub(crate) async fn resource_owners(
		&self,
		request: &ResourceOwnersRequest,
	) -> decodex_protocol::ResourceOwnersResult {
		let unavailable = decodex_protocol::ResourceOwnersResult::Unavailable;
		let Some((generation, client)) = self.runtime.agent_catalog_client() else {
			return unavailable;
		};
		let result = time::timeout(
			Duration::from_secs(20),
			agent_resources::owners(&self.store, &client, request, generation.as_str()),
		)
		.await
		.unwrap_or(unavailable);

		if self.runtime.agent_catalog_client().is_some_and(|(current, _)| current == generation) {
			result
		} else {
			decodex_protocol::ResourceOwnersResult::Unavailable
		}
	}

	pub(crate) async fn resources(&self, work: &str) -> AgentResourcesResult {
		let Some((generation, client)) = self.runtime.agent_catalog_client() else {
			return AgentResourcesResult::Unavailable;
		};
		let Ok(owner) = self.store.get_agent_work_item(work.into()).await else {
			return AgentResourcesResult::Unavailable;
		};
		let Some(thread) = owner.codex_thread_id else {
			return AgentResourcesResult::Unavailable;
		};
		let result = agent_resources::read(&client, &thread).await;
		let still_owned = self
			.store
			.get_agent_work_item(work.into())
			.await
			.ok()
			.is_some_and(|owner| owner.codex_thread_id.as_deref() == Some(thread.as_str()));

		if still_owned
			&& self.runtime.agent_catalog_client().is_some_and(|(current, _)| current == generation)
		{
			result
		} else {
			AgentResourcesResult::Unavailable
		}
	}

	pub(crate) async fn project_work(
		&self,
		snapshot: &mut AgentSnapshotDto,
		include_archived: bool,
	) {
		let Ok(deleted) = self.store.deleted_agent_thread_ids().await else {
			snapshot.connection_initializing = true;

			return;
		};

		agent_visibility::retain_active(snapshot, &deleted);

		let Some((generation, client)) = self.runtime.agent_catalog_client() else {
			// No native connection is not evidence that retained threads are active.
			self.archive_visibility.lock().await.project_view(snapshot, include_archived);

			return;
		};
		let Ok(slots) = self.store.agent_slots().await else {
			snapshot.connection_initializing = true;

			return;
		};

		if !include_archived {
			// Track roots before archive filtering can promote their children.
			*snapshot.unread_threads = client.observe_unread_threads(snapshot.read_state_threads());

			// The native first line can identify an otherwise untitled root even when
			// automatic naming is unavailable. Never replace a saved or project name.
			for item in &snapshot.work_items {
				if item.parent_goal_id.is_none()
					&& (item.title == "New Agent" || snapshot.assistant.is_conversation(&item.id))
					&& let Some(id) = &item.codex_thread_id
					&& !snapshot.conversation_titles.contains_key(id)
					&& let Some(title) = client.observed_directory_title(id)
				{
					snapshot.conversation_titles.insert(id.clone(), title);
				}
			}
		}

		crate::agent_visibility::ArchiveVisibility::refresh(
			&self.archive_visibility,
			generation.as_str(),
			client,
			snapshot
				.work_items
				.iter()
				.filter_map(|work| work.codex_thread_id.clone())
				.chain(
					slots
						.iter()
						.filter_map(|slot| slot.thread_id.clone())
						.filter(|id| !deleted.contains(id)),
				)
				.collect(),
		)
		.await;

		let mut cache = self.archive_visibility.lock().await;

		if self.runtime.agent_catalog_client().is_some_and(|(current, _)| current == generation) {
			let archived: Vec<_> = cache.archived.difference(&cache.retired).cloned().collect();

			if self.store.retire_archived_agent_threads(archived.clone()).await.is_ok() {
				cache.retired.extend(archived);
			} else {
				snapshot.connection_initializing = true;
			}

			cache.project_view(snapshot, include_archived);

			if agent_slots::synchronize(&self.store, snapshot, slots, &cache.archived)
				.await
				.is_err()
			{
				snapshot.connection_initializing = true;
			}
		} else {
			snapshot.connection_initializing = true;
		}
	}

	pub(crate) async fn archive_state(&self, work: &str) -> AgentArchiveResult {
		let Some((generation, client)) = self.runtime.agent_catalog_client() else {
			return AgentArchiveResult::Unavailable;
		};
		let Ok(owner) = self.store.get_agent_work_item(work.into()).await else {
			return AgentArchiveResult::Unavailable;
		};
		let Some(thread) = owner.codex_thread_id else {
			return AgentArchiveResult::Unbound;
		};
		// Archive membership is a read-only observation of the shared native catalog.
		// A subordinate manager need not run in the root's process to be inspected.
		// Mutations still require exact process ownership in the coordinator.
		let observed = client.thread_archive_state(&thread).await;

		if !self
			.store
			.get_agent_work_item(work.into())
			.await
			.is_ok_and(|current| current.codex_thread_id.as_deref() == Some(thread.as_str()))
			|| !self
				.runtime
				.agent_catalog_client()
				.is_some_and(|(current, _)| current == generation)
		{
			return AgentArchiveResult::Unavailable;
		}

		match observed {
			Ok(ThreadArchiveState::Active) => AgentArchiveResult::Active { thread_id: thread },
			Ok(ThreadArchiveState::Archived) => AgentArchiveResult::Archived { thread_id: thread },
			Ok(ThreadArchiveState::NotFound | ThreadArchiveState::Changed) =>
				AgentArchiveResult::Unconfirmed,
			Err(ClientError::Remote(e)) if e.code == -32_601 => AgentArchiveResult::Unsupported,
			Err(ClientError::CapacityExceeded) => AgentArchiveResult::CapacityExceeded,
			Err(_) => AgentArchiveResult::Unavailable,
		}
	}

	pub(crate) fn guardian_generation(&self) -> Option<String> {
		self.runtime.agent_catalog_client().map(|(generation, _)| generation.as_str().to_owned())
	}

	pub(crate) fn connection_initializing(&self) -> bool {
		matches!(*self.startup.borrow(), AgentStartup::Initializing)
	}

	pub(crate) fn account_quota_recovery(&self) -> Option<AgentAccountQuotaRecovery> {
		match *self.startup.borrow() {
			AgentStartup::Initializing => None,
			AgentStartup::Finished(recovery) => recovery,
		}
	}

	pub(crate) async fn runtime_source(&self) -> Option<EntityId> {
		self.snapshot_source().await.map(|(source, _)| source)
	}

	pub(crate) async fn snapshot_source(&self) -> Option<(EntityId, u32)> {
		let (generation, account, revision, client) = self.runtime.agent_usage_source().await?;

		if !self.archive_visibility.lock().await.ready_for(generation.as_str()) {
			return None;
		}

		let value = serde_json::to_vec(&(
			generation.as_str(),
			account.as_str(),
			revision,
			client.history_revision(),
		))
		.ok()?;
		let digest =
			Sha256::digest(value).iter().map(|byte| format!("{byte:02x}")).collect::<String>();

		Some((EntityId::new(digest).ok()?, client.model_catalog_revision()))
	}

	pub(crate) async fn usage_estimate(&self, work: &str) -> AgentUsageEstimateResult {
		let source = || async {
			let (generation, account, revision, client) = self.runtime.agent_usage_source().await?;
			let owner = self.store.get_agent_work_item(work.into()).await.ok()?;

			Some(crate::agent_usage_estimate::Source {
				key: SourceKey {
					history_revision: client.history_revision(),
					generation,
					account,
					revision,
					thread: owner.codex_thread_id?,
					work: work.into(),
				},
				client,
			})
		};
		let native = agent_usage_estimate::read(&source).await;

		if matches!(&native, AgentUsageEstimateResult::Available { estimate, .. }
			if estimate.reported_usd_micros().is_some())
		{
			return native;
		}

		let Some(before) = source().await else { return native };
		let Ok((rows, truncated)) =
			self.store.read_agent_cost_observations(work.into(), before.key.thread.clone()).await
		else {
			return native;
		};
		let catalog = self.api_prices.snapshot().await;
		let Some(estimate) =
			agent_api_pricing::calculate(&catalog, &before.key.thread, &rows, truncated)
		else {
			return native;
		};

		if source().await.is_none_or(|after| before.key != after.key) {
			return AgentUsageEstimateResult::Unavailable;
		}

		let (Ok(work_id), Ok(account_id)) =
			(EntityId::new(work), EntityId::new(before.key.account.as_str()))
		else {
			return AgentUsageEstimateResult::Unavailable;
		};

		AgentUsageEstimateResult::ApiEstimate {
			work_id,
			account_id,
			observed_at_micros: agent_api_pricing::now(),
			estimate,
		}
	}

	async fn read_state_source(
		&self,
		work: &str,
		thread: &str,
	) -> Option<crate::agent_usage_estimate::Source> {
		let owner = self.store.get_agent_work_item(work.into()).await.ok()?;

		if owner.parent_goal_id.is_some() || owner.codex_thread_id.as_deref() != Some(thread) {
			return None;
		}

		self.timeline_source(work, thread).await
	}

	pub(crate) async fn read_state(&self, work: &str, thread: &str) -> AgentReadStateResult {
		agent_read_state::read(|| async { self.read_state_source(work, thread).await }, thread)
			.await
	}

	pub(crate) async fn native_goal(&self, work: &str, thread: &str) -> AgentNativeGoalResult {
		agent_native_goal::read(
			&self.store,
			|| async {
				let owner = self.store.get_agent_work_item(work.into()).await.ok()?;

				self.timeline_source(work, &owner.codex_thread_id?).await
			},
			thread,
		)
		.await
	}

	pub(crate) async fn hook_settings(&self, work: &str) -> AgentHookSettingsState {
		agent_hooks::read(&self.store, || async {
			let owner = self.store.get_agent_work_item(work.into()).await.ok()?;

			self.timeline_source(work, &owner.codex_thread_id?).await
		})
		.await
	}

	async fn set_hook_setting(
		&self,
		work: &str,
		change: crate::agent_hooks::Selection<'_>,
	) -> Result<String, AgentHostError> {
		agent_hooks::write(
			&self.store,
			|| async {
				let owner = self.store.get_agent_work_item(work.into()).await.ok()?;

				self.timeline_source(work, &owner.codex_thread_id?).await
			},
			change,
		)
		.await?;

		Ok(work.into())
	}

	pub(crate) async fn model_selection(&self, work: &str) -> AgentModelSelectionState {
		agent_models::read(&self.store, || async {
			let owner = self.store.get_agent_work_item(work.into()).await.ok()?;

			self.timeline_source(work, &owner.codex_thread_id?).await
		})
		.await
	}

	async fn set_task_model(
		&self,
		work: &str,
		change: crate::agent_models::Change<'_>,
	) -> Result<String, AgentHostError> {
		agent_models::write(
			&self.store,
			|| async {
				let owner = self.store.get_agent_work_item(work.into()).await.ok()?;

				self.timeline_source(work, &owner.codex_thread_id?).await
			},
			change,
		)
		.await?;

		Ok(work.into())
	}

	pub(crate) async fn permission_profiles(&self, work: &str) -> AgentPermissionState {
		agent_permissions::read(&self.store, || async {
			let owner = self.store.get_agent_work_item(work.into()).await.ok()?;

			self.timeline_source(work, &owner.codex_thread_id?).await
		})
		.await
	}

	async fn select_permissions(
		&self,
		work: &str,
		thread: &str,
		review: &str,
		profile: &str,
		mode: Option<PermissionMode>,
		key: &str,
	) -> Result<String, AgentHostError> {
		agent_permissions::write(
			&self.store,
			|| async {
				let owner = self.store.get_agent_work_item(work.into()).await.ok()?;

				self.timeline_source(work, &owner.codex_thread_id?).await
			},
			thread,
			review,
			profile,
			mode,
			key,
		)
		.await?;

		Ok(work.into())
	}

	pub(crate) async fn app_tool_exposure(
		&self,
		work: &str,
		connector: &str,
	) -> AgentAppExposureResult {
		agent_app_exposure::read(
			&self.store,
			|| async {
				let owner = self.store.get_agent_work_item(work.into()).await.ok()?;

				self.timeline_source(work, &owner.codex_thread_id?).await
			},
			connector,
		)
		.await
	}

	async fn set_app_tool_exposure(
		&self,
		identity: (&EntityId, &WireText, &WireText),
		omit: Option<Vec<AgentToolExposureSurface>>,
		attempt: &str,
	) -> Result<String, AgentHostError> {
		let (work, connector, review) =
			(identity.0.as_str(), identity.1.as_str(), identity.2.as_str());
		let change = crate::agent_app_exposure::Change { connector, review, omit, attempt };

		agent_app_exposure::write(
			&self.store,
			|| async {
				let owner = self.store.get_agent_work_item(work.into()).await.ok()?;

				self.timeline_source(work, &owner.codex_thread_id?).await
			},
			change,
		)
		.await?;

		Ok(work.into())
	}

	pub(crate) async fn live_reviewer(
		&self,
		work: &str,
		include_models: bool,
	) -> AgentLiveReviewerState {
		agent_live_settings::read_options(&self.store, include_models, || async {
			let owner = self.store.get_agent_work_item(work.into()).await.ok()?;

			self.timeline_source(work, &owner.codex_thread_id?).await
		})
		.await
	}

	async fn set_live_settings(
		&self,
		ids: (&EntityId, &EntityId, &WireText),
		edit: crate::agent_live_settings::LiveEdit,
		key: &str,
	) -> Result<String, AgentHostError> {
		let (work, turn, review) = (ids.0.as_str(), ids.1.as_str(), ids.2.as_str());

		agent_live_settings::write(
			&self.store,
			|| async {
				let owner = self.store.get_agent_work_item(work.into()).await.ok()?;

				self.timeline_source(work, &owner.codex_thread_id?).await
			},
			turn,
			review,
			edit,
			key,
		)
		.await?;

		Ok(work.into())
	}

	pub(crate) async fn prompt_input_directory(
		&self,
		work: &str,
		thread: &str,
	) -> Option<WireText> {
		let before = self.timeline_source(work, thread).await?;
		let directory = self.runtime.agent_input_directory(&before.key.generation)?;

		if !self
			.store
			.agent_thread_is_owned(
				work.into(),
				thread.into(),
				Some(before.key.generation.as_str().into()),
			)
			.await
			.ok()?
		{
			return None;
		}

		let after = self.timeline_source(work, thread).await?;

		if before.key != after.key || !Path::new(&directory).is_absolute() {
			return None;
		}

		WireText::new(directory).ok()
	}

	pub(crate) async fn model_settings(&self, work: &str) -> AgentModelSettingsResult {
		agent_model_settings::read(&self.store, || async {
			let owner = self.store.get_agent_work_item(work.into()).await.ok()?;

			self.timeline_source(work, owner.codex_thread_id.as_deref()?).await
		})
		.await
	}

	pub(crate) async fn owned_timeline_source(
		&self,
		work: &str,
		thread: &str,
	) -> Option<crate::agent_usage_estimate::Source> {
		let source = self.timeline_source(work, thread).await?;

		self.store
			.agent_thread_is_owned(
				work.into(),
				thread.into(),
				Some(source.key.generation.as_str().into()),
			)
			.await
			.ok()?
			.then_some(source)
	}

	async fn timeline_source(
		&self,
		work: &str,
		thread: &str,
	) -> Option<crate::agent_usage_estimate::Source> {
		if self.store.agent_thread_is_deleted(work.into(), thread.into()).await.ok()? {
			return None;
		}

		let (generation, account, revision, client) = self.runtime.agent_usage_source().await?;
		let owner = self.store.get_agent_work_item(work.into()).await.ok()?;

		if owner.codex_thread_id.as_deref() != Some(thread)
			&& !self
				.store
				.agent_previous_threads(work.into())
				.await
				.ok()?
				.iter()
				.any(|id| id == thread)
			&& native_subagents::request_owner(&self.store, &client, thread).await.ok()?.id
				!= owner.id
		{
			return None;
		}

		Some(crate::agent_usage_estimate::Source {
			key: SourceKey {
				history_revision: client.history_revision(),
				generation,
				account,
				revision,
				thread: thread.into(),
				work: work.into(),
			},
			client,
		})
	}

	pub(crate) async fn missing_chat_folder(
		&self,
		work: &str,
	) -> Option<decodex_protocol::MissingChatFolder> {
		let thread = self.store.get_agent_work_item(work.into()).await.ok()?.codex_thread_id?;
		let (generation, client) = self.runtime.agent_catalog_client()?;
		let cwd = workspace::missing_folder(&client, &thread, true).await?;

		if self.runtime.agent_catalog_client()?.0 != generation {
			return None;
		}

		Some(decodex_protocol::MissingChatFolder {
			thread_id: EntityId::new(thread).ok()?,
			cwd: ConversationWorkingDirectory::new(cwd).ok()?,
		})
	}

	pub(crate) async fn timeline(
		&self,
		work: &str,
		thread: &str,
		cursor: Option<&str>,
	) -> AgentTimelineResult {
		let mut result = if let Some(page) = self.side_chats.page(thread, cursor) {
			let (Ok(mut page), Some(source)) = (page, self.timeline_source(work, thread).await)
			else {
				return AgentTimelineResult::Unavailable;
			};

			if metrics::enrich_contents(&self.store, work, thread, page.items.iter_mut())
				.await
				.is_err()
			{
				return AgentTimelineResult::Unavailable;
			}

			AgentTimelineResult::Saved {
				work_id: EntityId::new(work).expect("validated Work identity"),
				account_id: EntityId::new(source.key.account.as_str())
					.expect("validated account identity"),
				thread_id: thread.into(),
				items: page.items,
				observed_activities: vec![],
				scheduled_followup_turns: Default::default(),
				next_cursor: page.next,
			}
		} else {
			self.assistant_timeline(work, thread, cursor).await
		};

		if let AgentTimelineResult::Available { page, .. } = &mut result {
			self.enrich_timeline_weather(page).await;
		}

		self.enrich_timeline_spend(work, &mut result).await;

		result
	}

	pub(crate) async fn scheduled_followup(
		&self,
		work_id: &EntityId,
		thread_id: &EntityId,
		turn_id: &EntityId,
		after: Option<i64>,
	) -> AgentScheduledFollowupResult {
		let (work, thread) = (work_id.as_str(), thread_id.as_str());
		let Some(before) = self.timeline_source(work, thread).await else {
			return AgentScheduledFollowupResult::Unavailable;
		};
		let metadata = time::timeout(
			Duration::from_secs(5),
			before.client.thread_read(serde_json::json!({"threadId":thread})),
		)
		.await;

		if !matches!(metadata, Ok(Ok(value)) if value["thread"]["id"] == thread) {
			return AgentScheduledFollowupResult::Unavailable;
		}

		let rows = self
			.store
			.read_agent_scheduled_followup_occurrences(
				work.into(),
				thread.into(),
				turn_id.as_str().into(),
				after,
				MAX_SCHEDULED_FOLLOWUP_OCCURRENCES + 1,
			)
			.await;

		if self.timeline_source(work, thread).await.is_none_or(|after| after.key != before.key) {
			return AgentScheduledFollowupResult::Unavailable;
		}

		let Ok(rows) = rows else {
			return AgentScheduledFollowupResult::Unavailable;
		};

		if rows.is_empty() && after.is_none() {
			return AgentScheduledFollowupResult::Unavailable;
		}

		let next_after = (rows.len() > MAX_SCHEDULED_FOLLOWUP_OCCURRENCES)
			.then(|| rows[MAX_SCHEDULED_FOLLOWUP_OCCURRENCES - 1].occurrence_id);
		let Some(occurrences) = rows
			.into_iter()
			.take(MAX_SCHEDULED_FOLLOWUP_OCCURRENCES)
			.map(scheduled_occurrence)
			.collect()
		else {
			return AgentScheduledFollowupResult::Unavailable;
		};
		let mut result = AgentScheduledFollowupResult::Available {
			work_id: work_id.clone(),
			thread_id: thread_id.clone(),
			turn_id: turn_id.clone(),
			occurrences,
			next_after,
		};

		while !serde_json::to_vec(&result).is_ok_and(|bytes| bytes.len() <= MAX_TIMELINE_BYTES) {
			let AgentScheduledFollowupResult::Available { occurrences, next_after, .. } =
				&mut result
			else {
				return AgentScheduledFollowupResult::Unavailable;
			};

			occurrences.pop();

			let Some(last) = occurrences.last() else {
				return AgentScheduledFollowupResult::Unavailable;
			};

			*next_after = Some(last.occurrence_id);
		}

		result
	}

	pub(crate) async fn automation_history(
		store: &SqliteStore,
		before: Option<i64>,
	) -> AgentAutomationHistoryResult {
		let Ok(rows) =
			store.read_agent_automation_history(before, MAX_AUTOMATION_HISTORY_RUNS + 1).await
		else {
			return AgentAutomationHistoryResult::Unavailable;
		};

		Self::automation_history_page(rows)
	}

	pub(crate) async fn automation_schedule_history(
		store: &SqliteStore,
		schedule: &AgentAutomationSchedule,
		before: Option<i64>,
	) -> AgentAutomationHistoryResult {
		if !schedule.is_valid() {
			return AgentAutomationHistoryResult::Unavailable;
		}

		let kind = match &schedule.origin {
			AgentScheduledFollowupOrigin::Agent { .. } => AgentScheduledFollowupKind::Agent,
			AgentScheduledFollowupOrigin::Assistant { .. } => AgentScheduledFollowupKind::Assistant,
			AgentScheduledFollowupOrigin::WorkCheck { .. } => AgentScheduledFollowupKind::WorkCheck,
		};
		let Ok(rows) = store
			.read_agent_automation_schedule_history(
				kind,
				schedule.origin.owner_id().as_str().to_owned(),
				schedule.task_id.as_ref().map(|id| id.as_str().to_owned()),
				before,
				MAX_AUTOMATION_HISTORY_RUNS + 1,
			)
			.await
		else {
			return AgentAutomationHistoryResult::Unavailable;
		};

		Self::automation_history_page(rows)
	}

	fn automation_history_page(
		rows: Vec<AgentAutomationRunReceipt>,
	) -> AgentAutomationHistoryResult {
		let next_before = (rows.len() > MAX_AUTOMATION_HISTORY_RUNS)
			.then(|| rows[MAX_AUTOMATION_HISTORY_RUNS - 1].occurrence.occurrence_id);
		let Some(runs) = rows
			.into_iter()
			.take(MAX_AUTOMATION_HISTORY_RUNS)
			.map(|row| {
				let status = match row.status {
					AgentAutomationOutcome::Delivered => AgentAutomationRunStatus::Delivered,
					AgentAutomationOutcome::Completed => AgentAutomationRunStatus::Completed,
					AgentAutomationOutcome::Failed => AgentAutomationRunStatus::Failed,
					AgentAutomationOutcome::Interrupted => AgentAutomationRunStatus::Interrupted,
				};

				Some(AgentAutomationRun {
					work_id: EntityId::new(row.work_id).ok()?,
					thread_id: EntityId::new(row.thread_id).ok()?,
					turn_id: EntityId::new(row.turn_id).ok()?,
					occurrence: scheduled_occurrence(row.occurrence)?,
					status,
				})
			})
			.collect()
		else {
			return AgentAutomationHistoryResult::Unavailable;
		};
		let mut result = AgentAutomationHistoryResult::Available { runs, next_before };

		while !serde_json::to_vec(&result).is_ok_and(|bytes| bytes.len() <= MAX_TIMELINE_BYTES) {
			let AgentAutomationHistoryResult::Available { runs, next_before } = &mut result else {
				return AgentAutomationHistoryResult::Unavailable;
			};

			runs.pop();

			let Some(last) = runs.last() else { return AgentAutomationHistoryResult::Unavailable };

			*next_before = Some(last.occurrence.occurrence_id);
		}

		result
	}

	/// Decode a native continuation for the same conversation, including retired contexts.
	async fn history_context(
		&self,
		work: &str,
		thread: &str,
		cursor: Option<&str>,
	) -> Option<(String, Option<String>)> {
		let (native, cursor) = AgentTimelinePage::cursor_source(thread, cursor)?;

		if native != thread
			&& !self.store.agent_previous_threads(work.into()).await.ok()?.contains(&native)
		{
			return None;
		}

		Some((native, cursor))
	}

	/// Read native pages across retired contexts without copying their history into a new model.
	async fn assistant_timeline(
		&self,
		work: &str,
		thread: &str,
		cursor: Option<&str>,
	) -> AgentTimelineResult {
		if self
			.store
			.previous_agent_context(work.into(), thread.into())
			.await
			.ok()
			.flatten()
			.is_none()
			&& !cursor.is_some_and(|c| c.starts_with("assistant:"))
		{
			return timeline::read(
				Some(&self.store),
				|| self.timeline_source(work, thread),
				cursor,
			)
			.await;
		}

		let Some((mut native, mut native_cursor)) =
			self.history_context(work, thread, cursor).await
		else {
			return AgentTimelineResult::Unavailable;
		};
		let mut combined: Option<AgentTimelinePage> = None;

		loop {
			let result = timeline::read(
				Some(&self.store),
				|| self.timeline_source(work, &native),
				native_cursor.as_deref(),
			)
			.await;
			let AgentTimelineResult::Available { work_id, account_id, mut page } = result else {
				return result;
			};
			let metadata =
				match self.store.assistant_context_metadata(work.into(), native.clone()).await {
					Ok(m) => m,
					Err(_) => return AgentTimelineResult::Unavailable,
				};
			let offset = metadata.and_then(|m| m["timelineOffset"].as_u64()).unwrap_or(0);

			for entry in &mut page.entries {
				let Some(position) = entry.position.checked_add(offset) else {
					return AgentTimelineResult::Unavailable;
				};

				entry.position = position;

				page.source_threads.insert(position, native.clone());
			}

			page.thread_id = thread.into();

			let previous =
				match self.store.previous_agent_context(work.into(), native.clone()).await {
					Ok(p) => p,
					Err(_) => return AgentTimelineResult::Unavailable,
				};
			let next = page
				.next_cursor
				.as_ref()
				.map(|c| (native.clone(), Some(c.clone())))
				.or_else(|| previous.map(|p| (p, None)));

			page.next_cursor = next
				.as_ref()
				.map(|(n, c)| AgentTimelinePage::assistant_cursor(thread, n, c.as_deref()));

			if let Some(newer) = combined.as_mut() {
				page.entries.append(&mut newer.entries);
				page.observed_activities.append(&mut newer.observed_activities);
				page.weather.append(&mut newer.weather);
				page.source_threads.append(&mut newer.source_threads);
				page.terminal_turns.append(&mut newer.terminal_turns);
				page.scheduled_followup_turns.append(&mut newer.scheduled_followup_turns);

				page.safety_buffering_turn_id = newer.safety_buffering_turn_id.take();
				page.thread_token_total = newer.thread_token_total;
				page.thread_token_breakdown = newer.thread_token_breakdown;
				page.thread_metrics = newer.thread_metrics.take();
			}

			// Preserve the existing bounded wire-page contract after joining contexts.
			if !timeline::timeline_page_fits(&page) {
				if page.terminal_turns.is_empty() && page.scheduled_followup_turns.is_empty() {
					return AgentTimelineResult::CapacityExceeded;
				}

				page.terminal_turns.clear();
				page.scheduled_followup_turns.clear();

				if !timeline::timeline_page_fits(&page) {
					return AgentTimelineResult::CapacityExceeded;
				}
			}

			let fill = page.entries.len() < 30
				&& native_cursor.is_none()
				&& next.as_ref().is_some_and(|(_, c)| c.is_none());

			if !fill {
				return AgentTimelineResult::Available { work_id, account_id, page };
			}

			let Some((n, c)) = next else {
				return AgentTimelineResult::Available { work_id, account_id, page };
			};

			combined = Some(page);
			native = n;
			native_cursor = c;
		}
	}

	async fn acknowledge_app_ui_call(
		&self,
		work: &str,
		operation: &str,
		reservation: i64,
	) -> Result<String, AgentHostError> {
		let receipt = self
			.store
			.agent_app_ui_call_receipt(work.into(), operation.into())
			.await
			.map_err(|_| AgentHostError::Unknown("App call receipt could not be read."))?
			.ok_or(AgentHostError::Rejected("App call receipt is unavailable."))?;

		if receipt.id != reservation || receipt.state != "unknown" {
			return Err(AgentHostError::Rejected("Review the exact unknown app call first."));
		}
		if !receipt.uncertainty_acknowledged
			&& !self
				.store
				.acknowledge_agent_app_ui_uncertainty(work.into(), reservation, operation.into())
				.await
				.map_err(|_| AgentHostError::Unknown("App call acknowledgment is unconfirmed."))?
		{
			return Err(AgentHostError::Unknown("Read the saved app call acknowledgment."));
		}

		Ok(work.into())
	}

	pub(crate) async fn transcript(
		&self,
		request: &AgentTranscriptRequest,
	) -> AgentTranscriptResult {
		self.transcripts
			.read(
				|| async {
					let work = request.work_id.as_str();
					let thread = request.thread_id.as_str();
					let owner = self.store.get_agent_work_item(work.into()).await.ok()?;
					let mut source =
						self.timeline_source(work, owner.codex_thread_id.as_deref()?).await?;

					if source.key.thread != thread {
						let child_owner =
							native_subagents::request_owner(&self.store, &source.client, thread)
								.await
								.ok()?;

						if child_owner.id != work {
							return None;
						}

						source.key.thread = thread.into();
					}

					Some(source)
				},
				request,
			)
			.await
	}

	pub(crate) async fn media(&self, request: &AgentMediaRequest) -> AgentMediaResult {
		self.media
			.read(
				|| self.timeline_source(request.work_id.as_str(), request.thread_id.as_str()),
				|key| self.runtime.agent_input_directory(&key.generation),
				request,
			)
			.await
	}

	pub(crate) async fn integrations(&self, work: &str) -> AgentIntegrationsResult {
		let Some((generation, client)) = self.runtime.agent_catalog_client() else {
			return AgentIntegrationsResult::Unavailable;
		};
		let Ok(owner) = self.store.get_agent_work_item(work.into()).await else {
			return AgentIntegrationsResult::Unavailable;
		};
		let Some(thread) = owner.codex_thread_id else {
			return AgentIntegrationsResult::Unavailable;
		};
		let result = agent_integrations::read(&client, &thread).await;
		let still_owned = self
			.store
			.get_agent_work_item(work.into())
			.await
			.ok()
			.is_some_and(|owner| owner.codex_thread_id.as_deref() == Some(thread.as_str()));

		if still_owned
			&& self.runtime.agent_catalog_client().is_some_and(|(current, _)| current == generation)
		{
			result
		} else {
			AgentIntegrationsResult::Unavailable
		}
	}

	pub(crate) async fn native_board(
		&self,
		work: &str,
		root: &str,
		after: i64,
	) -> Option<NativeBoardPage> {
		let (generation, client) = self.runtime.agent_catalog_client()?;
		let owns_tree = async || {
			self.store
				.get_agent_work_item(work.into())
				.await
				.is_ok_and(|item| item.codex_thread_id.as_deref() == Some(root))
		};

		if after < 0 || !owns_tree().await {
			return None;
		}

		let page = native_board::read(&client, root, after).await?;

		(owns_tree().await && self.runtime.agent_catalog_client()?.0 == generation).then_some(page)
	}

	pub(crate) async fn native_agents(
		&self,
		work: &str,
		thread: Option<&str>,
		cursor: Option<&str>,
	) -> decodex_protocol::NativeAgentsResult {
		let Some((generation, client)) = self.runtime.agent_catalog_client() else {
			return decodex_protocol::NativeAgentsResult::Unavailable;
		};
		let result = native_agents::read(&self.store, &client, work, thread, cursor).await;

		if self.runtime.agent_catalog_client().is_some_and(|(current, _)| current == generation) {
			if let decodex_protocol::NativeAgentsResult::Available { agents, .. } = &result {
				let active = agents
					.iter()
					.filter(|agent| {
						matches!(
							agent.status.as_str(),
							"active" | "idle" | "waitingOnApproval" | "waitingOnUserInput"
						)
					})
					.map(|agent| {
						(
							agent.display_slot_key(work),
							work.to_owned(),
							Some(agent.thread_id.clone()),
						)
					})
					.collect();

				if self.store.reconcile_agent_slots(active, vec![]).await.is_err() {
					return decodex_protocol::NativeAgentsResult::Unavailable;
				}
			}

			result
		} else {
			decodex_protocol::NativeAgentsResult::Unavailable
		}
	}

	pub(crate) async fn activity_detail(
		&self,
		work: &str,
		turn: &str,
		item: &str,
		cursor: Option<&AgentActivityDetailCursor>,
	) -> decodex_protocol::AgentActivityDetailResult {
		agent_detail::read_bound(
			|| async {
				let owner = self.store.get_agent_work_item(work.into()).await.ok()?;

				self.timeline_source(work, owner.codex_thread_id.as_deref()?).await
			},
			turn,
			item,
			cursor,
		)
		.await
	}

	pub(crate) async fn file_approval_detail(
		&self,
		thread: &str,
		turn: &str,
		item: &str,
	) -> decodex_protocol::AgentActivityDetailResult {
		let Some(client) = self.runtime.agent_client() else {
			return decodex_protocol::AgentActivityDetailResult::Unavailable;
		};

		agent_detail::read_file_changes(&client, thread, turn, item).await
	}

	pub(crate) fn request_is_live(&self, payload: &Value) -> bool {
		self.runtime.agent_client().is_some_and(|client| request_is_live_on(&client, payload))
	}

	pub(crate) async fn capabilities(&self) -> AgentCapabilitiesResult {
		agent_capabilities::read_scoped(|| async {
			let (generation, account, revision, client) = self.runtime.agent_usage_source().await?;

			if !self.store.account_is_ready_at_revision(&account, revision).await.ok()? {
				return None;
			}

			Some(((generation, account, revision), client))
		})
		.await
	}

	pub(crate) async fn submit(
		&self,
		key: String,
		action: AgentActionDto,
	) -> Result<String, AgentHostError> {
		let (reply, result) = oneshot::channel();

		time::timeout(COMMAND_DEADLINE, self.sender.send(Request { key, action, reply }))
			.await
			.map_err(|_| AgentHostError::Rejected("Agent command queue is full"))?
			.map_err(|_| AgentHostError::Rejected("Agent service is stopped"))?;

		await_acceptance(result, COMMAND_DEADLINE).await
	}

	pub(crate) async fn serve(self, mut stop: watch::Receiver<bool>) {
		let Some(mut requests) = self.receiver.lock().await.take() else {
			return;
		};
		let Some(mut voice_requests) = self.voice.take_receiver().await else {
			return;
		};
		let research_directory = research::directory();
		let mut active = None;
		let mut research_events = Events::new(research_directory.clone());
		let mut quota_changes = self.runtime.account_quota_changes();
		// The stop receiver must remain polled while attach, recovery, and RPCs await.
		let drive = async {
			if let Err(error) = self.store.retire_expired_side_chats(None).await {
				eprintln!("Could not retire expired side chats: {error}");
			}

			let _ = self.store.retire_unstarted_assistant_configuration_notice().await;

			active = self.restore().await;

			self.research_update(research_directory.as_deref(), None, true, &mut active).await;

			let mut recovery = RecoverySchedule::new();
			let mut tick = time::interval(Duration::from_secs(15));

			tick.set_missed_tick_behavior(MissedTickBehavior::Skip);

			loop {
				let review_due = active.as_ref().and_then(|(_, agent, _)| agent.review_due);

				tokio::select! {
									_ = async {if let Some(until)=review_due {time::sleep_until(until).await;}}, if review_due.is_some()=>{
										if let Some((root,agent,_))=active.as_mut() {
											self.record_delivery(root,agent.wake_pending().await).await;
										}
									},
									_ = quota_changes.changed() => self.quota_changed(&mut active, &mut recovery).await,

				id = research_events.next() => {
										self.research_update(research_directory.as_deref(), id.clone(), id.is_none(), &mut active).await;
									},
									voice_request=voice_requests.recv()=> {
										if let Some(request)=voice_request {self.handle_voice(request,&mut active).await;}
									},
									request = requests.recv() => {
										let Some(request) = request else {break;};
										let defer_dispatch = matches!(&request.action,AgentActionDto::ManageWork{command:WorkCommand::Complete{..}|WorkCommand::CheckInput{..},..}|AgentActionDto::RestoreChatFolder{..}|AgentActionDto::RegisterNativeThread{..}|AgentActionDto::SetThreadPinned{..}|AgentActionDto::ArchiveNativeThread{..}|AgentActionDto::DeleteNativeThread{..}|AgentActionDto::PreparePromptEdit{..}|AgentActionDto::ConfirmPromptEdit{..}|AgentActionDto::CloseSideChat{..}|AgentActionDto::OpenSideChat{..}|AgentActionDto::ForkPromptEdit{..}|AgentActionDto::RecoverPromptFork{..}|AgentActionDto::RecoverPromptEdit{..}|AgentActionDto::AcknowledgePromptEditDraft{..}|AgentActionDto::UploadPromptInput{..}|AgentActionDto::CompletePromptInputUpload{..}|AgentActionDto::DeleteProject{..}|AgentActionDto::GenerateSample{..}|AgentActionDto::CancelSample{..});

										if !defer_dispatch && !matches!(&request.action, AgentActionDto::SendPromptInput { .. }) { self.rotate_blocked_account(&mut active).await; }

										let suppress_wake = defer_dispatch || matches!(&request.action,AgentActionDto::GenerateRecap{..}|AgentActionDto::CancelRecap{..});

										self.recaps.note_input(&request.action);

										let first_assignment = active.is_none() && matches!(&request.action,
											AgentActionDto::ManageWork { command, .. } if crate::work_portfolio::starts_work(command));
										let outcome = self.handle(request.key,request.action,&mut active).await;
										let connect = first_assignment && outcome.is_ok();
										let _ = request.reply.send(outcome);

										if connect {
											// Restore dispatches the same persisted inbox, including on restart.
											active = self.restore().await;
										} else if !suppress_wake && let Some((root,agent,_)) = active.as_mut() {
											self.record_delivery(root, agent.wake_pending().await).await;
										}
									},
									input = receive(&mut active) => {
										self.handle_agent_input(input, &mut active, &mut recovery).await;
									},
									_ = tick.tick() => {
										self.dictation.expire().await;
										self.mcp_login.expire().await;

										if let Some(request)=self.voice.expire() {self.handle_voice(request,&mut active).await;}
										if let Some((root, agent, events)) = active.as_mut()
											&& let Err(error) = self.recover_models(agent, events).await {
											let _ = self.store.record_agent_event_failure(root.clone(), diagnostic(&error)).await;
										}

										self.rotate_blocked_account(&mut active).await;
										recovery.restore_if_due(
											&mut active, tokio::time::Instant::now(), self.restore()
										).await;

										if let Some((root,agent,_)) = active.as_mut() {
											self.record_delivery(root, agent.check_due_followups(now()).await).await;
										}
									},
								}
			}
		};

		tokio::select! {
			biased;

			_ = stopped(&mut stop) => {},
			_ = drive => {},
		}

		self.close_agent_sessions(requests, active).await;
	}

	async fn quota_changed(
		&self,
		active: &mut Option<(String, AgentCoordinator, mpsc::Receiver<ServerEvent>)>,
		recovery: &mut RecoverySchedule,
	) {
		if active.is_none() {
			// A newly available account ends quota backoff immediately.
			recovery.next = tokio::time::Instant::now();

			recovery.restore_if_due(active, tokio::time::Instant::now(), self.restore()).await;
		} else {
			self.rotate_blocked_account(active).await;
		}
	}

	async fn close_agent_sessions(
		self,
		mut requests: mpsc::Receiver<Request>,
		active: Option<(String, AgentCoordinator, mpsc::Receiver<ServerEvent>)>,
	) {
		self.recaps.stop();
		self.titles.stop();
		requests.close();

		while let Ok(request) = requests.try_recv() {
			let _ = request.reply.send(Err(AgentHostError::Rejected("Agent service is stopped")));
		}

		// Attach can be cancelled before `active` is assigned. Close the persisted
		// root as well so its admitted process cannot escape the actor lifecycle.
		let root = match active {
			Some((root, _, _)) => Some(root),
			None => self.store.agent_connection_root().await.ok().flatten().map(|item| item.id),
		};

		if let Some(root) = root {
			let _ = self.runtime.close_agent_connection(&root).await;
		}
	}

	async fn research_update(
		&self,
		directory: Option<&Path>,
		id: Option<String>,
		recover: bool,
		active: &mut Option<(String, AgentCoordinator, mpsc::Receiver<ServerEvent>)>,
	) {
		let Some(directory) = directory else { return };
		let result = research::reconcile(&self.store, directory, id, recover).await;

		if let Some((root, agent, _)) = active.as_mut() {
			self.record_delivery(root, result).await;
			self.record_delivery(root, agent.wake_pending().await).await;
		}
	}

	async fn handle_agent_input(
		&self,
		input: Input,
		active: &mut Option<(String, AgentCoordinator, mpsc::Receiver<ServerEvent>)>,
		recovery: &mut RecoverySchedule,
	) {
		let Some((root, agent, _)) = active.as_mut() else { return };

		match input {
			Input::Tool(call) => agent.finish_managed_tool(call).await,
			Input::Evidence(Ok(false)) => {},
			Input::Evidence(Err(error)) => self.record_delivery(root, Err(error)).await,
			Input::Evidence(Ok(true)) => {
				agent.pause_dispatch(self.runtime.agent_route_block(root).await.is_some());
				self.record_delivery(root, agent.wake_pending().await).await;
			},
			Input::Native(event) => {
				let terminal = matches!(&event, ServerEvent::Notification { method, .. } if method == "turn/completed");

				self.handle_native_event(Some(event), active, recovery).await;

				if terminal {
					self.rotate_blocked_account(active).await;
				}

				recovery.restore_if_due(active, tokio::time::Instant::now(), self.restore()).await;
			},
		}
	}

	async fn handle_native_event(
		&self,
		event: Option<ServerEvent>,
		active: &mut Option<(String, AgentCoordinator, mpsc::Receiver<ServerEvent>)>,
		recovery: &mut RecoverySchedule,
	) {
		if let Some((root, agent, _)) = active.as_mut() {
			agent.pause_dispatch(self.runtime.agent_route_block(root).await.is_some());

			let quota_refresh = agent.quota_refresh_after();
			let closed = event.is_none() || matches!(&event, Some(ServerEvent::Closed(_)));

			if closed {
				self.recaps.stop();
				self.titles.stop();
			}

			if let Some(event) = &event {
				self.recaps.observe(event);
				self.titles.observe(event);
			}
			if let Some(event) = event.as_ref()
				&& let Some(generation) = agent.native_generation()
			{
				self.mcp_login.observe(generation, event).await;

				if let ServerEvent::Notification { method, params } = event
					&& matches!(
						method.as_str(),
						"configWarning" | "warning" | "mcpServer/startupStatus/updated"
					)
					&& native_config_warning::record_notification(
						&self.store,
						root,
						generation,
						method,
						params,
					)
					.await
					.is_err()
				{
					let _ = self
						.store
						.record_agent_event_failure(
							root.clone(),
							"Native configuration observation could not be saved.".into(),
						)
						.await;
				}
			}

			if closed && let Some(generation) = agent.native_generation() {
				self.mcp_login.disconnect(Some(generation)).await;
			}

			if let Some(event) = event {
				let method = match &event {
					ServerEvent::Notification { method, .. }
					| ServerEvent::Request { method, .. } => method.clone(),
					ServerEvent::Closed(_) => "connection closed".into(),
					ServerEvent::UnmatchedResponse { .. } => "unmatched response".into(),
				};

				if let Err(error) = agent.handle_event(event).await
					&& event_failure_needs_attention(closed, &error)
				{
					let detail = format!("{method}: {}", diagnostic(&error));
					let _ = self
						.store
						.record_agent_event_failure(
							root.clone(),
							detail.chars().take(1_024).collect(),
						)
						.await;
				}
			}

			if agent.quota_refresh_after() != quota_refresh
				&& let Some(observations) = &self.observations
			{
				observations.request_refresh();
			}

			for (work, thread, turn) in agent.take_completed_chats() {
				self.schedule_title(work, thread, turn);
			}

			if closed {
				let root = root.clone();
				let _ = self.runtime.close_agent_connection(&root).await;

				*active = None;
				*recovery = RecoverySchedule::new();
				recovery.next = tokio::time::Instant::now();
			}
		}
	}

	async fn handle_voice(
		&self,
		request: AgentVoiceRequest,
		active: &mut Option<(String, AgentCoordinator, mpsc::Receiver<ServerEvent>)>,
	) {
		let id = request.session_id().as_str().to_owned();
		let speech = matches!(&request, AgentVoiceRequest::Speak { .. });
		let result = time::timeout(Duration::from_secs(30), async {
			if let AgentVoiceRequest::Start { work_id, options, .. } = &request
				&& let Some(draft) = &options.draft
			{
				self.store
					.reserve_agent_voice_draft(
						AgentCoordinator::new_conversation_work(work_id.as_str())?,
						draft.project_id.as_ref().map(|id| id.as_str().into()),
						draft.cwd.as_ref().map(|cwd| cwd.as_str().to_owned()),
					)
					.await?;
			}

			if active.is_none() {
				let AgentVoiceRequest::Start { work_id, options, .. } = &request else {
					return Err(AgentError::Invalid("Agent is reconnecting".into()));
				};
				let root = self.store.get_agent_work_item(work_id.as_str().into()).await?;
				let execution = options.execution.as_deref().cloned().unwrap_or_default();
				let saved = self.store.read_agent_root_settings(&root.id).await?;
				let settings = match saved {
					Some(saved) => decode_settings(&saved),
					None => self.initial_settings_for_execution(&root, execution).await,
				};
				let (config, account) = settings.ok_or_else(|| {
					AgentError::Invalid("Voice could not load this conversation's settings.".into())
				})?;

				*active = Some(
					self.connect(&root.id, format!("voice-{id}"), config, account, None)
						.await
						.map_err(|error| AgentError::Invalid(error.message.into()))?,
				);
			}

			let (_, agent, _) = active.as_mut().expect("voice connection prepared");

			agent.voice_request(request).await
		})
		.await
		.unwrap_or_else(|_| {
			Err(AgentError::Invalid("voice signaling timed out; do not replay input".into()))
		});

		if let Err(error) = result {
			if let Some((_, agent, _)) = active {
				let _ = agent.discard_empty_conversation_drafts().await;
			}

			if speech {
				self.voice.notice(&id, "Read-aloud could not be confirmed. It was not retried.");

				return;
			}

			let detail = match error {
				AgentError::ThreadOwnedElsewhere { .. } => {
					// Resume records the shared conversation lock. The composer renders it;
					// do not add a second, misleading voice connection error.
					self.voice.update(&id, AgentVoicePhase::Failed, None, None);

					return;
				},
				AgentError::MissingChatFolder =>
					"Choose a working folder for this conversation before starting Live.".into(),
				AgentError::ThreadArchived =>
					"This conversation is archived. Restore it before starting Live.".into(),
				AgentError::Transport(ClientError::Remote(error)) =>
					agent_voice::provider_error_message(&error.message).into(),
				AgentError::Invalid(message) => message,
				AgentError::Store(_) => "Voice session state could not be saved.".into(),
				_ => "Voice could not connect to this Agent. Check connection status.".into(),
			};

			self.voice.update(&id, AgentVoicePhase::Failed, None, Some(&detail));
		}
	}

	async fn rotate_blocked_account(
		&self,
		active: &mut Option<(String, AgentCoordinator, mpsc::Receiver<ServerEvent>)>,
	) {
		let Some((root, agent, _)) = active.as_mut() else {
			return;
		};
		let blocked = self.runtime.agent_route_block(root).await;
		let mut refreshed = false;

		if let Some(after) = agent.quota_refresh_after()
			&& self.runtime.agent_quota_observed_after(root, after).await
		{
			agent.quota_refreshed();

			refreshed = true;
		}

		agent.pause_dispatch(blocked.is_some());

		if blocked.is_none() {
			if refreshed {
				self.record_delivery(root, agent.wake_pending().await).await;
			}

			return;
		}
		// A disabled account cannot supply the pending quota update. Do not interrupt
		// its active work, but do not wait for another observation before switching.
		if (matches!(blocked, Some(AgentRouteBlock::Quota))
			&& agent.quota_refresh_after().is_some())
			|| self.dictation.active().await
			|| self.store.open_agent_voice_calls().await.map_or(true, |calls| !calls.is_empty())
		{
			return;
		}

		let Ok(work) = self.store.list_agent_work_items().await else {
			return;
		};

		if work.iter().any(|item| item.dispatch_state != AgentDispatchState::Idle) {
			return;
		}

		let root = root.clone();

		*active = None;

		// Existing process death must be positively established before the store permits
		// another account. No uncertain or active turn is replayed during this handover.
		if self.runtime.close_agent_connection(&root).await.is_ok() {
			*active = self.restore().await;
		}
	}

	async fn accept_message(
		&self,
		root_id: &EntityId,
		text: &HistoryText,
		key: &str,
		input_options: Option<&Value>,
		active: &mut Option<(String, AgentCoordinator, mpsc::Receiver<ServerEvent>)>,
	) -> Result<String, AgentHostError> {
		let root = self
			.store
			.get_agent_work_item(root_id.as_str().into())
			.await
			.map_err(|_| "Agent root is unavailable")?;
		let managers =
			self.store.agent_manager_ids().await.map_err(|_| "Manager state unavailable")?;

		if root.parent_goal_id.is_some() && !managers.contains(&root.id) {
			return Err("Agent identity differs".into());
		}

		persist_input(&self.store, &root.id, key, text.as_str(), input_options).await?;

		if active.is_none() {
			*active = self.restore().await;
		}

		Ok(root.id)
	}

	async fn cancel_capacity_retry(
		&self,
		work_id: EntityId,
		event_id: i64,
	) -> Result<String, AgentHostError> {
		self.store
			.cancel_agent_capacity_retry(work_id.as_str().into(), event_id)
			.await
			.map_err(|_| "capacity retry is no longer pending; refresh state")?;

		Ok(work_id.as_str().into())
	}

	async fn native_agent_input(
		&self,
		key: &str,
		ids: (&str, &str),
		text: &str,
		expected_turn: Option<&str>,
	) -> Result<String, AgentHostError> {
		let (work, thread) = ids;
		let client = self.runtime.agent_client().ok_or("Agent connection unavailable")?;
		let result = native_agents::read(&self.store, &client, work, Some(thread), None).await;
		let active_turn = match result {
			decodex_protocol::NativeAgentsResult::Conversation { can_input: Some(false), .. } =>
				return Err("This native agent does not accept direct input. Ask its parent agent to follow up.".into()),
			decodex_protocol::NativeAgentsResult::Conversation { can_input: Some(true), active_turn, .. }
				if active_turn.as_deref() == expected_turn => active_turn,
			_ => return Err("Agent state changed. Review the conversation before sending.".into()),
		};
		let input = serde_json::json!([{"type":"text","text":text}]);
		let result = if let Some(turn) = active_turn {
			client
				.request(
					"turn/steer",
					serde_json::json!({"threadId":thread,"expectedTurnId":turn,"clientUserMessageId":key,"input":input}),
				)
				.await
		} else {
			client
				.request(
					"turn/start",
					serde_json::json!({"threadId":thread,"clientUserMessageId":key,"input":input,"turnTrigger":"user"}),
				)
				.await
		};

		result.map_err(|error| match error {
			ClientError::RequestTooLarge | ClientError::RequestQueueFull =>
				AgentHostError::Rejected(
					"Message was not sent: the local connection refused this request. Your draft is preserved.",
				),
			_ => AgentHostError::Unknown(
				"Native message delivery could not be confirmed. Inspect history before sending again.",
			),
		})?;

		Ok(work.into())
	}

	async fn continue_reviewed_misalignment(
		&self,
		work_id: EntityId,
		review_id: WireText,
		key: &str,
		active: &mut Option<(String, AgentCoordinator, mpsc::Receiver<ServerEvent>)>,
	) -> Result<String, AgentHostError> {
		let review = self
			.store
			.agent_misalignment(work_id.as_str().into())
			.await
			.map_err(|_| "Provider findings unavailable")?
			.ok_or("Provider precaution is no longer current")?;

		if self.misalignment_review_token(&review).as_deref() != Some(review_id.as_str()) {
			return Err("Provider findings changed; review them again".into());
		}

		let (_, agent, _) = active.as_mut().ok_or("Agent is not connected")?;

		agent.continue_misalignment(work_id.as_str(),review,key,review_id.as_str()).await.map_err(|error| match error { AgentError::Rejected(_) => AgentHostError::Rejected("Continuation was rejected or the findings changed. Review the latest findings before trying again."), _ => AgentHostError::Unknown("Continuation was not confirmed. Inspect the latest conversation state before trying again.") })?;

		Ok(work_id.as_str().into())
	}

	pub(crate) async fn voice_settings(&self, work: &str) -> AgentVoiceSettingsResult {
		agent_voice_settings::read(|| async {
			let owner = self.store.get_agent_work_item(work.into()).await.ok()?;

			self.timeline_source(work, owner.codex_thread_id.as_deref()?).await
		})
		.await
	}

	async fn set_voice_preference(
		&self,
		work: &str,
		review: &str,
		voice: &str,
	) -> Result<String, AgentHostError> {
		agent_voice_settings::write(
			|| async {
				let owner = self.store.get_agent_work_item(work.into()).await.ok()?;

				self.timeline_source(work, owner.codex_thread_id.as_deref()?).await
			},
			review,
			voice,
		)
		.await?;

		Ok(work.into())
	}

	pub(crate) fn skill_roots(&self) -> Option<crate::agent_skill_roots::RuntimeSkillRoots> {
		self.skill_roots.as_ref().ok().cloned()
	}

	pub(crate) async fn skills(&self, work: &str, filter: &str) -> AgentSkillsResult {
		agent_skills::read(
			|| async {
				let owner = self.store.get_agent_work_item(work.into()).await.ok()?;

				self.timeline_source(work, owner.codex_thread_id.as_deref()?).await
			},
			filter,
		)
		.await
	}

	pub(crate) async fn search_settings(&self, work: &str) -> AgentSearchSettingsResult {
		agent_search_settings::read(|| async {
			let owner = self.store.get_agent_work_item(work.into()).await.ok()?;

			self.timeline_source(work, owner.codex_thread_id.as_deref()?).await
		})
		.await
	}

	async fn set_search_preference(
		&self,
		work: &str,
		review: &str,
		mode: &str,
	) -> Result<String, AgentHostError> {
		agent_search_settings::write(
			|| async {
				let owner = self.store.get_agent_work_item(work.into()).await.ok()?;

				self.timeline_source(work, owner.codex_thread_id.as_deref()?).await
			},
			review,
			mode,
		)
		.await?;

		Ok(work.into())
	}

	pub(crate) async fn memory_summary(
		&self,
		work: &str,
		thread: &str,
		digest: Option<&str>,
		offset: usize,
	) -> AgentMemoryResult {
		agent_memory::read(|| self.timeline_source(work, thread), digest, offset).await
	}

	pub(crate) async fn context_settings(&self, work: &str) -> AgentContextSettingsResult {
		agent_context_settings::read(|| async {
			let owner = self.store.get_agent_work_item(work.into()).await.ok()?;

			self.timeline_source(work, owner.codex_thread_id.as_deref()?).await
		})
		.await
	}

	async fn set_context_preference(
		&self,
		work: &str,
		review: &str,
		feature: AgentContextFeature,
		enabled: bool,
	) -> Result<String, AgentHostError> {
		agent_context_settings::write(
			|| async {
				let owner = self.store.get_agent_work_item(work.into()).await.ok()?;

				self.timeline_source(work, owner.codex_thread_id.as_deref()?).await
			},
			review,
			feature,
			enabled,
		)
		.await?;

		Ok(work.into())
	}

	async fn handle_settings(
		&self,
		key: &str,
		action: AgentActionDto,
	) -> Result<String, AgentHostError> {
		match action {
			AgentActionDto::SetThreadReadState {
				work_id,
				thread_id,
				revision,
				review_token,
				read,
			} =>
				self.set_thread_read_state(
					work_id.as_str(),
					thread_id.as_str(),
					revision.as_str(),
					review_token.as_str(),
					read,
				)
				.await,

			AgentActionDto::EditNativeGoal { work_id, thread_id, review_token, edit } => {
				agent_native_goal::write(
					&self.store,
					|| async {
						let owner =
							self.store.get_agent_work_item(work_id.as_str().into()).await.ok()?;

						self.timeline_source(work_id.as_str(), owner.codex_thread_id.as_deref()?)
							.await
					},
					thread_id.as_str(),
					review_token.as_str(),
					&edit,
				)
				.await?;

				Ok(work_id.as_str().into())
			},
			AgentActionDto::SetVoicePreference { work_id, review_token, voice } =>
				self.set_voice_preference(work_id.as_str(), review_token.as_str(), voice.as_str())
					.await,
			AgentActionDto::SetContextPreference { work_id, review_token, feature, enabled } =>
				self.set_context_preference(
					work_id.as_str(),
					review_token.as_str(),
					feature,
					enabled,
				)
				.await,
			AgentActionDto::SetSearchPreference { work_id, review_token, mode } =>
				self.set_search_preference(work_id.as_str(), review_token.as_str(), mode.as_str())
					.await,
			AgentActionDto::AcknowledgeAppUiCall { work_id, operation_id, reservation_id } =>
				self.acknowledge_app_ui_call(
					work_id.as_str(),
					operation_id.as_str(),
					reservation_id,
				)
				.await,
			AgentActionDto::ConfirmAppUiTool { .. } =>
				Err(AgentHostError::Rejected("Embedded app views are no longer supported.")),
			AgentActionDto::SetAppToolExposure { work_id, connector_id, review_token, omit } =>
				self.set_app_tool_exposure((&work_id, &connector_id, &review_token), omit, key)
					.await,
			AgentActionDto::SetHookSetting {
				work_id,
				thread_id,
				review_token,
				hook_key,
				change,
			} =>
				self.set_hook_setting(
					work_id.as_str(),
					crate::agent_hooks::Selection {
						thread: thread_id.as_str(),
						review: review_token.as_str(),
						hook: hook_key.as_str(),
						change,
						attempt_id: key,
					},
				)
				.await,
			AgentActionDto::SetTaskModel { work_id, thread_id, review_token, model, effort } =>
				self.set_task_model(
					work_id.as_str(),
					crate::agent_models::Change {
						thread: thread_id.as_str(),
						review: review_token.as_str(),
						model: model.as_str(),
						effort: effort.as_ref().map(|e| e.as_str()),
						attempt_id: key,
					},
				)
				.await,
			AgentActionDto::SelectPermissions {
				work_id,
				thread_id,
				review_token,
				profile_id,
				mode,
			} =>
				self.select_permissions(
					work_id.as_str(),
					thread_id.as_str(),
					review_token.as_str(),
					profile_id.as_str(),
					mode,
					key,
				)
				.await,
			AgentActionDto::SetLiveModel { work_id, turn_id, review_token, model, effort } =>
				self.set_live_settings(
					(&work_id, &turn_id, &review_token),
					crate::agent_live_settings::LiveEdit::Model { model, effort },
					key,
				)
				.await,
			_ => Err(AgentHostError::Rejected("Unsupported settings action.")),
		}
	}

	async fn set_thread_read_state(
		&self,
		work_id: &str,
		thread_id: &str,
		revision: &str,
		review_token: &str,
		read: bool,
	) -> Result<String, AgentHostError> {
		agent_read_state::write(
			|| async { self.read_state_source(work_id, thread_id).await },
			thread_id,
			revision,
			review_token,
			read,
		)
		.await?;

		Ok(work_id.into())
	}

	async fn handle_work_action(
		&self,
		key: String,
		action: AgentActionDto,
		active: &mut Option<(String, AgentCoordinator, mpsc::Receiver<ServerEvent>)>,
	) -> Result<String, AgentHostError> {
		match action {
			AgentActionDto::ManageAssistant { agent_id, command } => {
				let (_, coordinator, _) =
					active.as_mut().ok_or("Connect the Assistant before creating an Agent.")?;

				coordinator
					.manage_assistant(agent_id.as_str(), &key, command, true)
					.await
					.map_err(|_| {
						AgentHostError::Rejected(
							"Could not create an Agent. Check the current Assistant and delegation.",
						)
					})?;

				Ok(agent_id.as_str().into())
			},
			AgentActionDto::ManageWork { agent_id, command } => {
				if self
					.store
					.work_command_applied(agent_id.as_str().into(), key.clone(), command.clone())
					.await
					.map_err(|_| {
						AgentHostError::Rejected(
							"The command identity belongs to a different Work change.",
						)
					})? {
					return Ok(agent_id.as_str().into());
				}
				if matches!(
					command,
					WorkCommand::AddMaterial { .. }
						| WorkCommand::CheckInput { .. }
						| WorkCommand::RecordResult { .. }
						| WorkCommand::BindSubagent { .. }
						| WorkCommand::Complete { .. }
				) {
					let (_, coordinator, _) = active.as_mut().ok_or("Agent is not connected")?;

					if coordinator
						.save_managed_file(agent_id.as_str(), &key, &command, true)
						.await
						.map_err(|_| {
							AgentHostError::Rejected(
								"Could not save the file. Check its location, version and LayerFS.",
							)
						})? {
						return Ok(agent_id.as_str().into());
					}

					coordinator.verify_work_command(agent_id.as_str(), &command).await.map_err(
						|_| {
							AgentHostError::Rejected(
								"Exact Result or native assignment source could not be verified",
							)
						},
					)?;
				}

				work_portfolio::save(&self.store, agent_id.as_str(), key, command).await
			},
			_ => Err("Unsupported Work action".into()),
		}
	}

	async fn handle_conversation_lifecycle(
		&self,
		action: AgentActionDto,
		active: &mut Option<(String, AgentCoordinator, mpsc::Receiver<ServerEvent>)>,
	) -> Result<String, AgentHostError> {
		match action {
			AgentActionDto::ArchiveConversation { work_id, thread_id } => {
				let (_, agent, _) = active.as_mut().ok_or("Agent is not connected")?;

				agent.archive_conversation(work_id.as_str(), thread_id.as_str()).await.map_err(
					|error| match error {
						AgentError::ThreadOwnedElsewhere { .. } => lifecycle_writer_conflict(),
						AgentError::Rejected(_) | AgentError::Transport(ClientError::Remote(_)) =>
							AgentHostError::Rejected(
								"Archive was declined. Refresh the conversation before retrying.",
							),
						_ => AgentHostError::Unknown(
							"Archive is not confirmed. Refresh the conversation before retrying.",
						),
					},
				)?;
				self.archive_visibility.lock().await.confirm_archived(thread_id.as_str());

				Ok(work_id.as_str().into())
			},
			AgentActionDto::DeleteConversation { work_id, thread_id } =>
				Self::delete_conversation(work_id.as_str(), thread_id.as_str(), true, active).await,
			AgentActionDto::RestoreArchivedThread { work_id, thread_id } => {
				let (_, agent, _) = active.as_mut().ok_or("Agent is not connected")?;

				agent.restore_archived_thread(work_id.as_str(),thread_id.as_str()).await.map_err(|error|match error {
                    AgentError::ThreadOwnedElsewhere{..}=>lifecycle_writer_conflict(),
                    AgentError::Rejected(_)=>AgentHostError::Rejected("Restoration was not accepted. Refresh the task archive state before trying again."),
                    _=>AgentHostError::Unknown("Restoration is not confirmed. Refresh archive state; the restore request will not be repeated automatically."),
                })?;

				// Restoration has exact native readback. Publish it immediately instead
				// of leaving the restored node hidden for the next polling interval.
				let mut visibility = self.archive_visibility.lock().await;

				visibility.confirm_active(thread_id.as_str());

				Ok(work_id.as_str().into())
			},
			AgentActionDto::DeleteArchivedThread { work_id, thread_id } =>
				Self::delete_conversation(work_id.as_str(), thread_id.as_str(), false, active).await,
			_ => Err("Unsupported conversation action".into()),
		}
	}

	async fn delete_conversation(
		work: &str,
		thread: &str,
		archive_first: bool,
		active: &mut Option<(String, AgentCoordinator, mpsc::Receiver<ServerEvent>)>,
	) -> Result<String, AgentHostError> {
		let (_, agent, _) = active.as_mut().ok_or("Agent is not connected")?;
		let result = if archive_first {
			agent.delete_conversation(work, thread).await
		} else {
			agent.delete_archived_thread(work, thread).await
		};

		result.map_err(|error| match error {
			AgentError::HasManagedConversations => AgentHostError::Rejected(
				"Delete the managed conversations before deleting their agent.",
			),
			AgentError::ThreadOwnedElsewhere { .. } => lifecycle_writer_conflict(),
			AgentError::Rejected(_) => AgentHostError::Rejected(
				"This conversation is no longer available for deletion. Refresh the archive.",
			),
			_ => AgentHostError::Unknown("Deletion is not confirmed. Refresh before trying again."),
		})?;

		if active.as_ref().is_some_and(|(root, _, _)| root == work) {
			*active = None;
		}

		Ok(work.into())
	}

	async fn handle(
		&self,
		key: String,
		action: AgentActionDto,
		active: &mut Option<(String, AgentCoordinator, mpsc::Receiver<ServerEvent>)>,
	) -> Result<String, AgentHostError> {
		let (action, input_options) = normalize_input(action)?;

		match action {
			AgentActionDto::CreateAssistant { .. }
			| AgentActionDto::NewAssistantChat { .. }
			| AgentActionDto::AddProject { .. }
			| AgentActionDto::SetProjectLead { .. }
			| AgentActionDto::DiscardEmptyWork { .. }
			| AgentActionDto::ScheduleWake { .. }
			| AgentActionDto::CancelWake { .. }
			| AgentActionDto::SetReviewDetails { .. } =>
				Err("Change local records through the local service.".into()),
			action @ (AgentActionDto::ManageAssistant { .. }
			| AgentActionDto::ManageWork { .. }) => self.handle_work_action(key, action, active).await,

			action @ (AgentActionDto::GenerateSample { .. }
			| AgentActionDto::CancelSample { .. }) =>
				self.handle_sample(&key, action, active.as_mut().map(|(_, agent, _)| agent)).await,
			AgentActionDto::RestoreChatFolder { work_id, missing, cwd } =>
				Self::restore_chat_folder(work_id.as_str(), &missing, cwd.as_str(), active).await,
			action @ (AgentActionDto::DeleteProject { .. }
			| AgentActionDto::NewConversation { .. }) =>
				self.handle_workspace_action(&key, action, active).await,
			action @ AgentActionDto::SendPromptInput { .. } =>
				self.send_prompt_input(&key, action, active).await,
			action @ (AgentActionDto::UploadPromptInput { .. }
			| AgentActionDto::CompletePromptInputUpload { .. }) => self.handle_prompt_upload(action).await,
			action @ (AgentActionDto::PreparePromptEdit { .. }
			| AgentActionDto::ConfirmPromptEdit { .. }
			| AgentActionDto::CloseSideChat { .. }
			| AgentActionDto::OpenSideChat { .. }
			| AgentActionDto::ForkPromptEdit { .. }
			| AgentActionDto::RecoverPromptFork { .. }
			| AgentActionDto::RecoverPromptEdit { .. }
			| AgentActionDto::AcknowledgePromptEditDraft { .. }) =>
				self.handle_prompt_edit(&key, action, active.as_mut().map(|(_, agent, _)| agent))
					.await,
			action
			@ (AgentActionDto::GenerateRecap { .. } | AgentActionDto::CancelRecap { .. }) =>
				self.handle_recap(&key, action).await,
			action @ (AgentActionDto::SetThreadReadState { .. }
			| AgentActionDto::EditNativeGoal { .. }
			| AgentActionDto::SetVoicePreference { .. }
			| AgentActionDto::SetSearchPreference { .. }
			| AgentActionDto::SetContextPreference { .. }
			| AgentActionDto::SetAppToolExposure { .. }
			| AgentActionDto::ConfirmAppUiTool { .. }
			| AgentActionDto::AcknowledgeAppUiCall { .. }
			| AgentActionDto::SetHookSetting { .. }
			| AgentActionDto::SetTaskModel { .. }
			| AgentActionDto::SelectPermissions { .. }
			| AgentActionDto::SetLiveModel { .. }) => self.handle_settings(key.as_str(), action).await,
			AgentActionDto::SetThreadPinned { thread_id, pinned } =>
				self.set_thread_pinned(thread_id.as_str(), pinned).await,
			AgentActionDto::ArchiveNativeThread { thread_id } =>
				self.manage_catalog_thread(thread_id.as_str(), "thread/archive").await,
			AgentActionDto::DeleteNativeThread { thread_id } =>
				self.manage_catalog_thread(thread_id.as_str(), "thread/delete").await,
			AgentActionDto::RegisterNativeThread { thread_id, relation } =>
				self.register_catalog_thread(thread_id.as_str(), relation, active).await,
			AgentActionDto::PrepareNativeAgent { work_id, thread_id } =>
				self.prepare_native_agent(work_id.as_str(), thread_id.as_str(), active).await,
			AgentActionDto::NativeAgentInput { work_id, thread_id, text, expected_turn } =>
				self.native_agent_input(
					&key,
					(work_id.as_str(), thread_id.as_str()),
					text.as_str(),
					expected_turn.as_ref().map(|turn| turn.as_str()),
				)
				.await,
			action @ (AgentActionDto::ArchiveConversation { .. }
			| AgentActionDto::DeleteConversation { .. }
			| AgentActionDto::RestoreArchivedThread { .. }
			| AgentActionDto::DeleteArchivedThread { .. }) =>
				self.handle_conversation_lifecycle(action, active).await,
			action @ (AgentActionDto::AddResourceLink { .. }
			| AgentActionDto::RemoveResource { .. }) => Self::handle_resource_change(action, active).await,

			AgentActionDto::StartConfigured { .. } | AgentActionDto::SendConfigured { .. } =>
				unreachable!("normalized input"),
			action @ AgentActionDto::Steer { .. } => {
				let (_, agent, _) = active.as_mut().ok_or("Agent is not connected")?;

				Self::steer_action(&self.store, agent, action, &key).await
			},
			AgentActionDto::ContinueMisalignment { work_id, review_id } =>
				self.continue_reviewed_misalignment(work_id, review_id, &key, active).await,

			AgentActionDto::ApproveGuardianDenial { work_id, review_row, review_digest } =>
				Self::approve_guardian_denial(
					work_id.as_str(),
					review_row,
					review_digest.as_str(),
					&key,
					active,
				)
				.await,
			AgentActionDto::AnswerQuestions { work_id, thread_id, answers } =>
				Self::answer_questions(work_id.as_str(), thread_id.as_str(), &answers, &key, active)
					.await,
			AgentActionDto::CancelCapacityRetry { work_id, event_id } =>
				self.cancel_capacity_retry(work_id, event_id).await,
			AgentActionDto::Respond { work_id, event_id, response_json } =>
				self.respond(work_id.as_str(), event_id, response_json.as_str(), active).await,
			AgentActionDto::RespondWithRequestedDecision { work_id, event_id, decision } =>
				self.respond_requested(work_id.as_str(), event_id, &decision, active).await,
			AgentActionDto::Start(draft) =>
				self.start(draft, &key, input_options.as_ref(), active).await,
			AgentActionDto::Send { root_id, text } =>
				self.accept_message(&root_id, &text, &key, input_options.as_ref(), active).await,
			AgentActionDto::RetryInput { work_id, thread_id, event_id } =>
				self.retry_input((&work_id, thread_id.as_ref()), event_id, active).await,
			AgentActionDto::Interrupt { work_id, turn_id } =>
				Self::interrupt_action(work_id.as_str(), turn_id.as_str(), active).await,

			AgentActionDto::AutomationResult { work_id, source_event_id, payload } =>
				self.accept_automation_result(work_id, source_event_id, payload, active).await,
		}
	}

	async fn restore_chat_folder(
		work: &str,
		missing: &decodex_protocol::MissingChatFolder,
		cwd: &str,
		active: &mut Option<(String, AgentCoordinator, mpsc::Receiver<ServerEvent>)>,
	) -> Result<String, AgentHostError> {
		let (_, agent, _) = active.as_mut().ok_or("Connect to Codex to restore this folder.")?;

		agent.restore_chat_folder(work, missing, cwd).await.map_err(|error| match error {
			AgentError::Rejected(_) => AgentHostError::Rejected(
				"The conversation or folder changed. Reopen it and choose an available folder.",
			),
			_ => AgentHostError::Unknown(
				"The folder change could not be confirmed. Refresh this conversation.",
			),
		})?;

		Ok(work.into())
	}

	async fn set_thread_pinned(
		&self,
		thread: &str,
		pinned: bool,
	) -> Result<String, AgentHostError> {
		let params = serde_json::json!({"threadId":thread,
					"sectionId":pinned.then_some(crate::agent::registration::PINNED_SECTION)});

		self.native_catalog_request("thread/section/move", params).await.ok_or(
			AgentHostError::Unknown("Could not confirm the change. Check Pinned before retrying."),
		)?;

		Ok(thread.into())
	}

	async fn register_catalog_thread(
		&self,
		thread: &str,
		relation: ThreadRegistration,
		active: &mut Option<(String, AgentCoordinator, mpsc::Receiver<ServerEvent>)>,
	) -> Result<String, AgentHostError> {
		let result = if let Some((_, agent, _)) = active {
			agent.register_native_thread(thread, relation).await.map(|_| ())
		} else {
			self.register_offline_thread(thread, relation, active).await
		};

		result.map_err(|e| match e {
			AgentError::Rejected(reason) | AgentError::Store(reason) =>
				AgentHostError::Registration(reason),
			_ => AgentHostError::Rejected(
				"Could not adopt the conversation. Refresh the Codex conversation list and try again.",
			),
		})?;

		Ok(thread.into())
	}

	async fn approve_guardian_denial(
		work: &str,
		review_row: i64,
		digest: &str,
		key: &str,
		active: &mut Option<(String, AgentCoordinator, mpsc::Receiver<ServerEvent>)>,
	) -> Result<String, AgentHostError> {
		let (_, agent, _) = active.as_mut().ok_or("Agent is not connected")?;

		agent.approve_guardian_denial(work,review_row,digest,key).await
					.map_err(|error| match error {
						AgentError::Rejected(_) => AgentHostError::Rejected("Approval was rejected or the review is no longer current. Refresh the review before trying again."),
						_ => AgentHostError::Unknown("Approval submission was not confirmed. It will not be sent again automatically."),
					})?;

		Ok(work.into())
	}

	async fn retry_input(
		&self,
		(work, thread): (&EntityId, Option<&WireText>),
		event_id: i64,
		active: &mut Option<(String, AgentCoordinator, mpsc::Receiver<ServerEvent>)>,
	) -> Result<String, AgentHostError> {
		let work = work.as_str();

		self.store
			.retry_agent_input(work.into(), thread.map(|id| id.as_str().to_owned()), event_id)
			.await
			.map_err(|_| "This message cannot be retried. Refresh its delivery status.")?;

		if active.is_none() {
			*active = self.restore().await;
		}

		Ok(work.into())
	}

	async fn answer_questions(
		work_id: &str,
		thread: &str,
		answers: &[AgentQuestionAnswer],
		key: &str,
		active: &mut Option<(String, AgentCoordinator, mpsc::Receiver<ServerEvent>)>,
	) -> Result<String, AgentHostError> {
		let (_, agent, _) = active.as_mut().ok_or("Agent is not connected")?;

		agent
			.answer_async_questions(work_id, thread, answers, key)
			.await
			.map_err(question_input_error)?;

		Ok(work_id.into())
	}

	async fn interrupt_action(
		work_id: &str,
		turn_id: &str,
		active: &mut Option<(String, AgentCoordinator, mpsc::Receiver<ServerEvent>)>,
	) -> Result<String, AgentHostError> {
		let (_, agent, _) = active.as_mut().ok_or("Agent is not connected")?;

		agent.interrupt_work(work_id, turn_id).await.map_err(|_| {
			AgentHostError::Unknown(
				"exact work turn interrupt could not be confirmed; refresh state",
			)
		})?;

		Ok(work_id.into())
	}

	async fn prepare_native_agent(
		&self,
		work_id: &str,
		thread_id: &str,
		active: &mut Option<(String, AgentCoordinator, mpsc::Receiver<ServerEvent>)>,
	) -> Result<String, AgentHostError> {
		let (generation, client) =
			self.runtime.agent_catalog_client().ok_or("Agent connection unavailable")?;

		if let Some((_, agent, _)) = active.as_mut()
			&& self.store.get_agent_work_item(work_id.into()).await.is_ok_and(|w| {
				w.parent_goal_id.is_none() && w.codex_thread_id.as_deref() == Some(thread_id)
			}) {
			agent.hydrate_dispatch_thread(thread_id, &Value::Null).await.map_err(|_| {
				AgentHostError::Rejected(
					"Could not restore this conversation on the current connection.",
				)
			})?;

			return Ok(work_id.into());
		}

		native_agents::prepare(&self.store, &client, work_id, thread_id, generation.as_str())
			.await
			.map_err(AgentHostError::Rejected)?;

		if self.runtime.agent_catalog_client().is_none_or(|(current, _)| current != generation) {
			return Err("The connection changed. Try again.".into());
		}

		Ok(work_id.into())
	}

	async fn handle_workspace_action(
		&self,
		key: &str,
		action: AgentActionDto,
		active: &mut Option<(String, AgentCoordinator, mpsc::Receiver<ServerEvent>)>,
	) -> Result<String, AgentHostError> {
		match action {
			AgentActionDto::DeleteProject { project_id } => {
				let client = self.runtime.agent_catalog_client().map(|(_, client)| client);

				AgentCoordinator::delete_project(&self.store, client.as_ref(), project_id.as_str())
					.await
					.map_err(|_| {
						AgentHostError::Unknown(
							"Project deletion is not confirmed. Refresh before trying again.",
						)
					})?;

				Ok(project_id.as_str().into())
			},
			AgentActionDto::NewConversation {
				cwd,
				project_id,
				work_id,
				text,
				execution,
				permission_mode,
				attachments,
				task_references,
			} => {
				validate_attachments(&attachments)?;

				let options = serde_json::json!({"cwd":cwd,"execution":execution,"permissionMode":permission_mode,"attachments":attachments,"taskReferences":task_references});
				let input = user_input(work_id.as_str(), key, text.as_str(), Some(&options));

				AgentCoordinator::create_conversation(
					&self.store,
					work_id.as_str(),
					input,
					project_id.map(|id| id.as_str().to_owned()),
				)
				.await
				.map_err(|_| "Conversation could not be created")?;

				if active.is_none() {
					*active = self.restore().await;
				}

				Ok(work_id.as_str().into())
			},
			_ => unreachable!("workspace action dispatch"),
		}
	}

	async fn handle_resource_change(
		action: AgentActionDto,
		active: &Option<(String, AgentCoordinator, mpsc::Receiver<ServerEvent>)>,
	) -> Result<String, AgentHostError> {
		match action {
			AgentActionDto::AddResourceLink { work_id, title, url } => {
				let (_, agent, _) = active.as_ref().ok_or("Agent is not connected")?;

				agent
					.add_resource_link(work_id.as_str(), title.as_str(), url.as_str())
					.await
					.map_err(resource_error)?;

				Ok(work_id.as_str().into())
			},
			AgentActionDto::RemoveResource { work_id, attachment_type, identity_key } => {
				let (_, agent, _) = active.as_ref().ok_or("Agent is not connected")?;

				agent
					.remove_resource(
						work_id.as_str(),
						attachment_type.as_str(),
						identity_key.as_str(),
					)
					.await
					.map_err(resource_error)?;

				Ok(work_id.as_str().into())
			},
			_ => unreachable!("resource action"),
		}
	}

	async fn accept_automation_result(
		&self,
		work_id: EntityId,
		source_event_id: WireText,
		payload: HistoryText,
		active: &mut Option<(String, AgentCoordinator, mpsc::Receiver<ServerEvent>)>,
	) -> Result<String, AgentHostError> {
		self.store
			.enqueue_agent_event(EnqueueAgentEvent {
				source_event_id: serde_json::json!(["automation", source_event_id.as_str()])
					.to_string(),
				work_item_id: work_id.as_str().into(),
				event_kind: "automation_result".into(),
				payload: payload.as_str().into(),
			})
			.await
			.map_err(|_| "automation result could not be accepted")?;

		if active.is_none() {
			*active = self.restore().await;
		}

		Ok(work_id.as_str().into())
	}

	async fn steer_action(
		store: &SqliteStore,
		agent: &mut AgentCoordinator,
		action: AgentActionDto,
		key: &str,
	) -> Result<String, AgentHostError> {
		let AgentActionDto::Steer {
			work_id,
			turn_id,
			next_turn_thread,
			text,
			attachments,
			task_references,
		} = action
		else {
			unreachable!("steer action")
		};

		validate_attachments(&attachments)?;

		if let Some(thread) = &next_turn_thread {
			let id = work_id.as_str().to_owned();
			let work =
				store.get_agent_work_item(id.clone()).await.map_err(|_| "Chat unavailable")?;

			if work.codex_thread_id.as_deref() != Some(thread.as_str())
				|| work.status == AgentWorkStatus::Resolved
				|| work.dispatch_state == AgentDispatchState::Unknown
				|| store
					.assistant_settings(id)
					.await
					.map_err(|_| "Assistant unavailable")?
					.is_none()
			{
				return Err("The Assistant conversation changed. Check it before sending.".into());
			}
		}

		let result = agent
			.steer_work_with_references(
				work_id.as_str(),
				turn_id.as_str(),
				key,
				text.as_str(),
				AgentInputExtras { attachments: &attachments, task_references: &task_references },
			)
			.await;

		match result {
			// A completion wake can already own the next turn. Preserve that reply
			// and use the ordinary user inbox with the original submission key.
			Err(AgentError::SteerTurnEnded) if next_turn_thread.is_some() => {
				let options = serde_json::json!({"attachments": attachments, "taskReferences": task_references});

				persist_input(store, work_id.as_str(), key, text.as_str(), Some(&options)).await?;
			},
			other => other.map_err(steer_input_error)?,
		}

		Ok(work_id.as_str().into())
	}

	async fn respond_requested(
		&self,
		work: &str,
		event_id: i64,
		decision: &AgentRequestedDecision,
		active: &mut Option<(String, AgentCoordinator, mpsc::Receiver<ServerEvent>)>,
	) -> Result<String, AgentHostError> {
		let event = self
			.store
			.get_agent_inbox_event(event_id)
			.await
			.map_err(|_| "pending request is unavailable; refresh state")?;

		if event.work_item_id != work || event.disposition.is_some() {
			return Err("request identity or state changed; refresh state".into());
		}

		let payload: Value =
			serde_json::from_str(&event.payload).map_err(|_| "stored request is unavailable")?;
		let response = decodex_protocol::requested_decision_response(
			payload["method"].as_str().unwrap_or_default(),
			&payload["params"],
			decision,
		)
		.ok_or("the selected decision is not offered by this request")?;

		self.respond(work, event_id, &response.to_string(), active).await
	}

	async fn respond(
		&self,
		work: &str,
		event_id: i64,
		response_json: &str,
		active: &mut Option<(String, AgentCoordinator, mpsc::Receiver<ServerEvent>)>,
	) -> Result<String, AgentHostError> {
		let event = self
			.store
			.get_agent_inbox_event(event_id)
			.await
			.map_err(|_| "pending request is unavailable; refresh state")?;

		if event.work_item_id != work
			|| event.disposition.is_some()
			|| !["permission_pending", "user_input_pending", "server_request_pending"]
				.contains(&event.event_kind.as_str())
		{
			return Err("request identity or state changed; refresh state".into());
		}

		let response: Value =
			serde_json::from_str(response_json).map_err(|_| "response must be valid JSON")?;

		if !response.is_object() {
			return Err("response must be a JSON object".into());
		}

		let (_, agent, _) =
			active.as_mut().ok_or("Agent is not connected; stale requests cannot be replayed")?;

		agent.respond_pending_event(event_id, response).await.map_err(|error| {
			if matches!(error, AgentError::Rejected(_)) {
				return AgentHostError::Rejected(
					"The response does not match the current provider request. Review the form before submitting.",
				);
			}

			AgentHostError::Unknown(
				"request response could not be confirmed; refresh state before retrying",
			)
		})?;

		Ok(work.into())
	}

	async fn start(
		&self,
		draft: AgentStartDto,
		key: &str,
		input_options: Option<&Value>,
		active: &mut Option<(String, AgentCoordinator, mpsc::Receiver<ServerEvent>)>,
	) -> Result<String, AgentHostError> {
		let root = draft.root_id.as_str().to_owned();
		let account_id = draft
			.account_id
			.as_ref()
			.map(|id| AccountId::new(id.as_str()))
			.transpose()
			.map_err(|_| "invalid account identity")?;

		if active.as_ref().is_some_and(|(current, _, _)| current != &root) {
			return Err("another Agent is active".into());
		}

		let config = config(&draft);

		AgentCoordinator::reserve_root(&self.store, &root, draft.prompt.as_str())
			.await
			.map_err(|_| "Agent root could not be reserved")?;

		let mut settings =
			serde_json::to_value(&config).map_err(|_| "invalid Agent configuration")?;

		if let Some(account) = &draft.account_id {
			settings["account_id"] = serde_json::json!(account.as_str());
		}

		let encoded =
			serde_json::to_string(&settings).map_err(|_| "invalid Agent configuration")?;

		self.store
			.bind_agent_root_settings(&root, &encoded)
			.await
			.map_err(|_| "Agent configuration differs from its saved execution context")?;

		// Persist the user input before any external process or thread effect.
		persist_input(&self.store, &root, key, draft.prompt.as_str(), input_options).await?;

		if active.is_none() {
			match self.connect(&root, key.to_owned(), config, account_id, None).await {
				Ok(connection) => *active = Some(connection),
				Err(_) => {
					let _ = self
						.store
						.record_agent_connection_failure(
							root.clone(),
							"Inspect account and process readiness.".into(),
						)
						.await;
				},
			}
		}

		Ok(root)
	}

	async fn record_delivery(&self, root: &str, result: Result<(), AgentError>) {
		match result {
			Ok(()) => {
				let _ = self.store.resolve_agent_delivery_failure(root.into()).await;
			},
			Err(AgentError::InputNotSent(_)) => {
				// The retained input already has a user-decision receipt. Do not block
				// its editor with a false connection failure or requeue it.
				let _ = self.store.resolve_agent_delivery_failure(root.into()).await;
			},
			Err(ref error @ AgentError::ThreadOwnedElsewhere { ref thread_id }) => {
				let Ok(items) = self.store.list_agent_work_items().await else { return };
				let Some(owner) = items
					.into_iter()
					.find(|item| item.codex_thread_id.as_deref() == Some(thread_id.as_str()))
				else {
					return;
				};
				let _ = self.store.hold_agent_unsent_input(owner.id.clone()).await;
				let _ = self.store.record_agent_thread_in_use(owner.id, diagnostic(error)).await;
			},
			Err(error) => {
				let _ =
					self.store.record_agent_delivery_failure(root.into(), diagnostic(&error)).await;
			},
		}
	}

	async fn connect(
		&self,
		root: &str,
		operation_key: String,
		config: AgentConfig,
		account_id: Option<AccountId>,
		process_directory: Option<String>,
	) -> Result<(String, AgentCoordinator, mpsc::Receiver<ServerEvent>), ConnectError> {
		let skill_roots = self.skill_roots.as_ref().map_err(|error| *error)?;
		let phase = Phase::new("agent_process_connect");
		let connection = match self
			.runtime
			.open_agent_connection(StartAgentProcess {
				operation_key,
				root_id: root.into(),
				working_directory: process_directory
					.or_else(|| config.cwd.clone())
					.or_else(|| env::var("HOME").ok())
					.ok_or("The account process needs a home directory")?,
				account_id,
			})
			.await
		{
			Ok(connection) => connection,
			Err(error) => {
				// AgentLaunchError contains only typed, credential-negative readiness facts.
				let _ = self
					.store
					.record_agent_connection_failure(root.into(), error.to_string())
					.await;

				return Err(ConnectError::from(&error));
			},
		};

		drop(phase);

		let binding = match self.store.read_agent_process_binding(root).await {
			Ok(binding) => binding,
			Err(_) => {
				let _ = self.runtime.close_agent_connection(root).await;

				return Err("Agent process binding is unavailable".into());
			},
		};

		if !binding.is_some_and(|binding| {
			binding.account_id == connection.account_id
				&& binding.generation_id == connection.process_generation_id
		}) {
			let _ = self.runtime.close_agent_connection(root).await;

			return Err("Agent process binding did not match the admitted account".into());
		}

		if let Err(message) = skill_roots.apply(&connection.client).await {
			let _ = self.runtime.close_agent_connection(root).await;
			let _ = self.store.record_agent_connection_failure(root.into(), message.into()).await;

			return Err(message.into());
		}

		let mut coordinator =
			match AgentCoordinator::new(self.store.clone(), connection.client, config) {
				Ok(coordinator) => coordinator,
				Err(_) => {
					let _ = self.runtime.close_agent_connection(root).await;

					return Err("invalid Agent configuration".into());
				},
			};

		if self
			.store
			.retire_expired_side_chats(Some(connection.process_generation_id.as_str().into()))
			.await
			.is_err()
		{
			let _ = self.runtime.close_agent_connection(root).await;

			return Err("Could not retire expired side chats".into());
		}

		self.side_chats.clear();

		coordinator.side_chats = self.side_chats.clone();

		coordinator.bind_native_generation(connection.process_generation_id.clone());
		coordinator.attach_voice_host(
			connection.process_generation_id.as_str().into(),
			self.voice.clone(),
		);

		if self.store.resolve_agent_connection_failure(root.into()).await.is_err() {
			let _ = self.runtime.close_agent_connection(root).await;

			return Err("Agent connection recovery receipt could not be saved".into());
		}

		#[cfg(target_os = "macos")]
		if let Err(error) = coordinator.recover_grok_searches().await {
			self.record_delivery(root, Err(error)).await;
		}

		Ok((root.into(), coordinator, connection.events))
	}

	async fn restore(&self) -> Option<(String, AgentCoordinator, mpsc::Receiver<ServerEvent>)> {
		match self.try_restore().await {
			Ok(active) => Some(active),
			Err(error) => {
				self.startup.send_replace(AgentStartup::Finished(error.quota_recovery));

				None
			},
		}
	}

	async fn try_restore(
		&self,
	) -> Result<(String, AgentCoordinator, mpsc::Receiver<ServerEvent>), ConnectError> {
		let _phase = Phase::new("agent_restore");
		let (root, saved) = initial_settings::restore_candidate(&self.store)
			.await
			.ok_or("No saved Agent connection is available")?;
		let settings = match saved {
			Some(encoded) => decode_settings(&encoded),
			None => self.initial_agent_settings(&root).await,
		};
		let Some((config, account)) = settings else {
			let _ = self.store.record_agent_configuration_failure(root.id.clone()).await;

			return Err("Could not restore saved Agent settings".into());
		};

		// Seed the durable question fence before publishing any native client. A
		// readable workspace must not expose stale questions during later recovery.
		self.store
			.queue_agent_async_reconnection()
			.await
			.map_err(|_| "Could not prepare saved Agent questions")?;

		let reused_observation = if let Some(observations) = &self.observations {
			let _phase = Phase::new("initial_account_observations");
			let bound_account = self
				.store
				.read_agent_process_binding(&root.id)
				.await
				.map_err(|_| "Could not read the saved Agent process binding")?
				.map(|binding| binding.account_id);
			let selected = bound_account.as_ref().or(account.as_ref());

			if observations.can_reuse_initial_observation(selected).await {
				let _phase = Phase::new("cached_account_observation");

				true
			} else {
				observations.wait_for_initial_observation(selected).await;

				false
			}
		} else {
			false
		};
		let process_directory =
			config.cwd.as_deref().and_then(initial_settings::restore_process_directory);
		let connected = self
			.connect(&root.id, format!("restore-{}", now()), config, account, process_directory)
			.await;

		if reused_observation && let Some(observations) = &self.observations {
			// Refresh alongside history recovery, after releasing the startup credential lock.
			observations.request_refresh();
		}

		let mut active = connected?;
		let phase = Phase::new("recover_persisted");
		let recovery = active.1.recover_persisted().await;

		if active.1.quota_refresh_after().is_some()
			&& let Some(observations) = &self.observations
		{
			observations.request_refresh();
		}

		let _ = self
			.store
			.record_agent_recovery(
				root.id.clone(),
				AgentRecoveryKind::PersistedState,
				recovery.as_ref().err().map(diagnostic),
			)
			.await;

		if recovery.is_ok() {
			let _ = self.store.resolve_agent_event_failure(root.id.clone()).await;
		}

		drop(phase);

		// Native identity and persisted recovery are ready. Routine wake dispatch may
		// still inspect external writers; it must not hold the workspace reveal.
		self.startup.send_replace(AgentStartup::Finished(None));

		let _phase = Phase::new("wake_pending");

		self.record_delivery(&root.id, active.1.wake_pending().await).await;

		Ok(active)
	}
}

struct ConnectError {
	message: &'static str,
	quota_recovery: Option<AgentAccountQuotaRecovery>,
}
impl From<&'static str> for ConnectError {
	fn from(message: &'static str) -> Self {
		Self { message, quota_recovery: None }
	}
}

impl From<&AgentLaunchError> for ConnectError {
	fn from(error: &AgentLaunchError) -> Self {
		let quota_recovery = match error {
			AgentLaunchError::AccountSelection(AccountSelectionRecovery::RefreshQuota) =>
				Some(AgentAccountQuotaRecovery::Unavailable),
			AgentLaunchError::QuotaDepleted => Some(AgentAccountQuotaRecovery::Exhausted),
			_ => None,
		};

		Self {
			message: "Agent account process is unavailable; inspect account and process readiness",
			quota_recovery,
		}
	}
}

/// Retry connection admission, never a command or an uncertain provider turn.
struct RecoverySchedule {
	next: tokio::time::Instant,
	delay: Duration,
}
impl RecoverySchedule {
	fn new() -> Self {
		Self { next: tokio::time::Instant::now() + RECOVERY_MIN_DELAY, delay: RECOVERY_MIN_DELAY }
	}

	async fn restore_if_due<T>(
		&mut self,
		active: &mut Option<T>,
		now: tokio::time::Instant,
		restore: impl Future<Output = Option<T>>,
	) {
		if active.is_some() {
			*self = Self::new();

			return;
		}
		if now < self.next {
			return;
		}

		*active = restore.await;

		if active.is_some() {
			*self = Self::new();
		} else {
			self.delay = (self.delay * 2).min(RECOVERY_MAX_DELAY);
			// Base the next retry on completion, so a slow failure cannot hot-loop.
			self.next = tokio::time::Instant::now() + self.delay;
		}
	}
}

struct Request {
	key: String,
	action: AgentActionDto,
	reply: Reply,
}

#[cfg(test)]
pub(crate) async fn queue_start_for_native_test(
	store: &SqliteStore,
	action: AgentActionDto,
) -> AgentConfig {
	let wire = serde_json::to_vec(&action).expect("public creation wire");
	let (action, options) =
		normalize_input(serde_json::from_slice(&wire).expect("public creation decode"))
			.expect("normalize public start");
	let AgentActionDto::Start(start) = action else { panic!("start action") };
	let config = config(&start);

	AgentCoordinator::reserve_root(store, start.root_id.as_str(), start.prompt.as_str())
		.await
		.expect("reserve root");

	store
		.bind_agent_root_settings(
			start.root_id.as_str(),
			&serde_json::to_string(&config).expect("root settings"),
		)
		.await
		.expect("persist root settings");

	persist_input(
		store,
		start.root_id.as_str(),
		"native-start",
		start.prompt.as_str(),
		options.as_ref(),
	)
	.await
	.expect("persist first input");

	config
}

fn lifecycle_writer_conflict() -> AgentHostError {
	AgentHostError::Rejected(
		"Another Codex client has this conversation open. Close it there and try again.",
	)
}

fn scheduled_occurrence(
	row: AgentScheduledFollowupReceipt,
) -> Option<AgentScheduledFollowupOccurrence> {
	let owner_id = EntityId::new(row.owner_id).ok()?;
	let origin = match row.kind {
		AgentScheduledFollowupKind::Agent => AgentScheduledFollowupOrigin::Agent { owner_id },
		AgentScheduledFollowupKind::Assistant =>
			AgentScheduledFollowupOrigin::Assistant { owner_id },
		AgentScheduledFollowupKind::WorkCheck =>
			AgentScheduledFollowupOrigin::WorkCheck { owner_id },
	};
	let (instruction, instruction_truncated) = row.instruction.map_or((None, false), |text| {
		let (mut safe, redacted_or_truncated) = timeline::visible_text(&text);
		let end = safe.floor_char_boundary(MAX_WIRE_TEXT_BYTES.min(safe.len()));
		let truncated = redacted_or_truncated || end < safe.len();

		safe.truncate(end);

		(WireText::new(safe).ok(), truncated)
	});

	Some(AgentScheduledFollowupOccurrence {
		occurrence_id: row.occurrence_id,
		origin,
		task_id: row
			.task_id
			.filter(|task| !decodex_core::contains_credential_material(task))
			.and_then(|task| WireText::new(task).ok()),
		due_at_micros: row.due_at_micros,
		interval_seconds: row.interval_seconds,
		instruction,
		instruction_truncated,
	})
}

fn request_is_live_on(client: &AppServerClient, payload: &Value) -> bool {
	if payload["connectionId"].as_str() != Some(client.connection_identity()) {
		return false;
	}

	let Ok(id) = serde_json::from_value(payload["id"].clone()) else { return false };
	let Some(method) = payload["method"].as_str() else { return false };

	client.server_request_guard(&id, method, &payload["params"]).is_some()
}

fn diagnostic(error: &AgentError) -> String {
	match error {
        AgentError::ThreadArchived => "This conversation is archived. Unarchive it to continue. Your saved messages remain queued.".into(),
		AgentError::Store(_) => "Agent delivery could not access its saved state.".into(),
		_ => error.to_string(),
	}
}

fn event_failure_needs_attention(closed: bool, error: &AgentError) -> bool {
	// An expected disconnect returns its transport error after saving dispatch fences.
	// Keep local limit failures observable even when the next connection recovers.
	!closed
		|| !matches!(error, AgentError::Transport(_))
		|| matches!(
			error,
			AgentError::Transport(ClientError::CapacityExceeded | ClientError::FrameTooLarge)
		)
}

fn decode_settings(encoded: &str) -> Option<(AgentConfig, Option<AccountId>)> {
	let settings: Value = serde_json::from_str(encoded).ok()?;
	let config = serde_json::from_value::<AgentConfig>(settings.clone()).ok()?;
	let account = match settings.get("account_id") {
		None => None,
		Some(value) => Some(AccountId::new(value.as_str()?).ok()?),
	};

	Some((config, account))
}

fn normalize_input(
	action: AgentActionDto,
) -> Result<(AgentActionDto, Option<Value>), AgentHostError> {
	let normalized = match action {
		AgentActionDto::StartConfigured { start, execution, attachments, task_references } => {
			validate_attachments(&attachments)?;

			(
				AgentActionDto::Start(start),
				Some(
					serde_json::json!({"execution":execution,"attachments":attachments,"taskReferences":task_references}),
				),
			)
		},
		AgentActionDto::SendConfigured {
			root_id,
			text,
			execution,
			attachments,
			task_references,
		} => {
			validate_attachments(&attachments)?;

			(
				AgentActionDto::Send { root_id, text },
				Some(
					serde_json::json!({"execution":execution,"attachments":attachments,"taskReferences":task_references}),
				),
			)
		},
		other => (other, None),
	};

	Ok(normalized)
}

fn validate_attachments(files: &[AgentAttachmentDto]) -> Result<(), &'static str> {
	if files.len() > 16 {
		return Err("Select at most 16 files, folders or skills");
	}

	for file in files {
		if let Some(name) = &file.skill_name
			&& (file.image
				|| name.as_str().trim().is_empty()
				|| name.as_str().chars().any(char::is_control))
		{
			return Err("The selected skill reference is invalid");
		}

		let path = Path::new(file.path.as_str());

		if file.skill_name.is_some() && !path.is_file() {
			return Err("The selected skill is no longer available");
		}
		if !path.is_absolute() || !(path.is_file() || (!file.image && path.is_dir())) {
			return Err("An attached file or folder is no longer available");
		}
	}

	Ok(())
}

fn config(draft: &AgentStartDto) -> AgentConfig {
	let mut config = AgentConfig::with_optional_effort(
		draft.model.as_str().into(),
		draft.effort.as_ref().map(|effort| effort.as_str().into()),
		Some(draft.cwd.as_str().into()),
	);

	config.sandbox = draft.permission_mode.sandbox().into();
	config.approval_policy = serde_json::json!(draft.permission_mode.approval_policy());
	config.approvals_reviewer = Some(draft.permission_mode.reviewer().into());

	config
}

fn now() -> i64 {
	SystemTime::now()
		.duration_since(UNIX_EPOCH)
		.map(|t| t.as_micros().min(i64::MAX as u128) as i64)
		.unwrap_or(0)
}

fn steer_input_error(error: AgentError) -> AgentHostError {
	match error {
		AgentError::InputNotSent(_) => AgentHostError::Rejected(
			"Input was not sent: the local connection refused this request. Your draft is preserved.",
		),
		AgentError::Rejected(_) => AgentHostError::Rejected(
			"Task references could not be accepted in this turn. Your draft is preserved; refresh the task and its selected references.",
		),
		AgentError::SteerTurnEnded =>
			AgentHostError::Rejected("The turn ended. Your message was not sent."),
		AgentError::Invalid(ref message) if message.starts_with("Steer was rejected:") =>
			AgentHostError::Rejected(
				"The running turn changed or rejected this input. Your draft is preserved; refresh before sending again.",
			),
		_ => AgentHostError::Unknown(
			"Steer acceptance could not be confirmed. Inspect the conversation before sending again.",
		),
	}
}

fn question_input_error(error: AgentError) -> AgentHostError {
	match error {
		AgentError::Rejected(_)
		| AgentError::InputNotSent(_)
		| AgentError::Transport(ClientError::StaleHistory) => AgentHostError::Rejected(
			"Your answers were not sent. Refresh the conversation and try again.",
		),
		_ => AgentHostError::Unknown(
			"Question reply acceptance could not be confirmed. Inspect the current conversation before sending again.",
		),
	}
}

fn resource_error(error: AgentError) -> AgentHostError {
	match error {
		AgentError::Rejected(_) | AgentError::Transport(ClientError::Remote(_)) =>
			AgentHostError::Rejected(
				"The resource change was not accepted. Check the link and current task resources.",
			),
		_ => AgentHostError::Unknown(
			"The resource change could not be confirmed. Refresh task resources before trying again.",
		),
	}
}

fn user_input(work: &str, key: &str, text: &str, options: Option<&Value>) -> EnqueueAgentEvent {
	EnqueueAgentEvent {
        source_event_id: serde_json::json!(["user_message",work,key]).to_string(),
        work_item_id: work.into(), event_kind: "user_message".into(),
        payload: serde_json::json!({"text":text,"source":"user","asyncQuestionReply":decodex_protocol::parse_agent_async_question_replies(text).is_some(),"options":options}).to_string(),
    }
}

async fn await_acceptance(
	result: oneshot::Receiver<Result<String, AgentHostError>>,
	deadline: Duration,
) -> Result<String, AgentHostError> {
	time::timeout(deadline, result)
		.await
		.map_err(|_| {
			AgentHostError::Unknown(
				"Agent command acceptance is unknown; inspect persisted work before retrying",
			)
		})?
		.map_err(|_| AgentHostError::Unknown("Agent command acceptance is unknown"))?
}

async fn stopped(stop: &mut watch::Receiver<bool>) {
	loop {
		if *stop.borrow_and_update() {
			return;
		}
		if stop.changed().await.is_err() {
			return;
		}
	}
}

async fn persist_input(
	store: &SqliteStore,
	root: &str,
	key: &str,
	text: &str,
	options: Option<&Value>,
) -> Result<(), &'static str> {
	store.enqueue_agent_event(user_input(root, key, text, options)).await.map_err(|error| {
		match error {
			StoreError::AgentThreadInUse =>
				"This conversation is in use in another app. No message was queued.",
			_ => "Agent input could not be accepted",
		}
	})?;

	Ok(())
}

async fn receive(
	active: &mut Option<(String, AgentCoordinator, mpsc::Receiver<ServerEvent>)>,
) -> Input {
	match active {
		Some((_, agent, events)) => agent.next_input(events).await,
		None => future::pending().await,
	}
}

#[cfg(test)]
mod tests {
	use std::{fs, future};

	use tokio::{io, time};

	use crate::agent_host::{
		self, AgentConfig, AgentCoordinator, AgentError, AgentHostError, ClientError, Duration,
		EnqueueAgentEvent, RECOVERY_MIN_DELAY, RecoverySchedule, ServerEvent, SqliteStore, mpsc,
		oneshot, watch,
	};
	use decodex_codex::app_server_client::AppServerClient;
	use decodex_core::DecodexRoot;
	use decodex_protocol::{AgentActionDto, EntityId, HistoryText, WireText};

	#[test]
	fn directory_references_remain_paths_and_cannot_be_sent_as_images() {
		let directory = tempfile::tempdir().unwrap();
		let path = directory.path().join("folder.png");

		fs::create_dir(&path).unwrap();

		let mut reference = decodex_protocol::AgentAttachmentDto {
			path: decodex_protocol::ConversationWorkingDirectory::new(path.to_str().unwrap())
				.unwrap(),
			image: false,
			skill_name: None,
		};

		assert!(super::validate_attachments(&[reference.clone()]).is_ok());

		reference.image = true;

		assert!(super::validate_attachments(&[reference.clone()]).is_err());

		reference.image = false;

		fs::remove_dir(&path).unwrap();

		assert!(super::validate_attachments(&[reference]).is_err());
	}

	#[test]
	fn input_rejection_requires_released_durable_claims_not_just_a_transport_code() {
		for classify in [agent_host::steer_input_error, agent_host::question_input_error] {
			assert!(matches!(
				classify(AgentError::InputNotSent(
					decodex_database::AgentDispatchRefusal::RequestQueueFull
				)),
				AgentHostError::Rejected(_)
			));

			for error in [
				ClientError::RequestTooLarge,
				ClientError::RequestQueueFull,
				ClientError::FrameTooLarge,
				ClientError::CapacityExceeded,
				ClientError::Closed,
			] {
				assert!(
					matches!(classify(AgentError::Transport(error)), AgentHostError::Unknown(_)),
					"a transport error alone does not rule out earlier context writes"
				);
			}
		}
	}

	#[test]
	fn expected_transport_close_does_not_hide_real_processing_failures() {
		for error in [ClientError::CapacityExceeded, ClientError::FrameTooLarge] {
			assert!(agent_host::event_failure_needs_attention(true, &AgentError::Transport(error)));
		}

		assert!(!agent_host::event_failure_needs_attention(
			true,
			&AgentError::Transport(ClientError::Closed)
		));
		assert!(!agent_host::event_failure_needs_attention(
			true,
			&AgentError::Transport(ClientError::Io)
		));
		assert!(agent_host::event_failure_needs_attention(
			false,
			&AgentError::Transport(ClientError::Closed)
		));
		assert!(agent_host::event_failure_needs_attention(
			true,
			&AgentError::Store("fence write failed".into())
		));
		assert!(agent_host::event_failure_needs_attention(
			true,
			&AgentError::Invalid("bad evidence".into())
		));
	}

	#[tokio::test]
	async fn folders_do_not_create_agents_and_conversations_share_explicit_scope() {
		let directory = tempfile::tempdir().unwrap();
		let root = DecodexRoot::new(directory.path().canonicalize().unwrap().join("root")).unwrap();
		let store = SqliteStore::open(&root.paths()).unwrap();
		let path = directory.path().to_str().unwrap();
		let workspace = AgentCoordinator::register_project(&store, "folder", path).await.unwrap();

		assert_eq!(
			AgentCoordinator::register_project(&store, "same-folder", path).await.unwrap(),
			workspace
		);
		assert!(store.list_agent_work_items().await.unwrap().is_empty());
		assert!(store.list_pending_agent_events(100).await.unwrap().is_empty());

		AgentCoordinator::reserve_root(&store, "main", "Help").await.unwrap();

		for id in ["one", "two"] {
			AgentCoordinator::create_conversation(
				&store,
				id,
				super::user_input(id, id, "Hello", None),
				Some(workspace.clone()),
			)
			.await
			.unwrap();

			assert_eq!(
				store.work_directory(id.into()).await.unwrap(),
				Some(directory.path().canonicalize().unwrap().display().to_string())
			);
		}

		AgentCoordinator::create_conversation(
			&store,
			"personal",
			super::user_input("personal", "personal", "Hello", None),
			None,
		)
		.await
		.unwrap();

		assert_eq!(store.work_directory("personal".into()).await.unwrap(), None);
		assert!(
			AgentCoordinator::create_conversation(
				&store,
				"invalid",
				super::user_input("invalid", "invalid", "Hello", None),
				Some("missing".into())
			)
			.await
			.is_err()
		);
		assert!(store.get_agent_work_item("invalid".into()).await.is_err());

		let folders = store.projects().await.unwrap();

		assert_eq!(folders.len(), 1);
		assert_eq!(folders[0].agent_ids, vec!["one", "two"]);
	}

	#[tokio::test]
	async fn first_message_creates_conversation_and_survives_reopen() {
		let directory = tempfile::tempdir().unwrap();
		let root = DecodexRoot::new(directory.path().canonicalize().unwrap().join("root")).unwrap();
		let store = SqliteStore::open(&root.paths()).unwrap();

		AgentCoordinator::reserve_root(&store, "main", "Help the user").await.unwrap();

		let work = AgentCoordinator::create_conversation(
			&store,
			"new-chat",
			super::user_input("new-chat", "first-input", "Improve sidebar navigation", None),
			None,
		)
		.await
		.unwrap();

		assert_eq!(work.parent_goal_id, None);
		assert!(work.codex_thread_id.is_none());
		assert_eq!(work.dispatch_state, super::AgentDispatchState::Idle);
		assert!(store.projects().await.unwrap().is_empty());
		assert!(store.read_agent_process_binding("main").await.unwrap().is_none());

		super::persist_input(&store, "new-chat", "first-input", "Improve sidebar navigation", None)
			.await
			.unwrap();
		super::persist_input(&store, "new-chat", "first-input", "Improve sidebar navigation", None)
			.await
			.unwrap();

		drop(store);

		let reopened = SqliteStore::open(&root.paths()).unwrap();
		let saved = reopened.get_agent_work_item("new-chat".into()).await.unwrap();

		assert_eq!(saved.title, "New Agent");
		assert!(saved.codex_thread_id.is_none());
		assert_eq!(reopened.list_agent_work_items().await.unwrap().len(), 2);
	}

	#[tokio::test]
	async fn request_liveness_rejects_reused_rpc_identity_after_reconnect() {
		let params = serde_json::json!({"threadId":"thread","turnId":"turn","command":"pwd"});
		let mut retained = None;

		for _ in 0..2 {
			let (send, incoming) = tokio::sync::mpsc::channel(8);
			let (outgoing, _sent) = tokio::sync::mpsc::channel(8);
			let (client, mut events) = AppServerClient::from_framed(1, incoming, outgoing).unwrap();
			let mut payload = serde_json::json!({"id":7,"method":"item/commandExecution/requestApproval","params":params});

			send.send(Ok(payload.clone())).await.unwrap();
			events.recv().await.unwrap();

			assert!(!super::request_is_live_on(&client, &payload));

			payload["connectionId"] = serde_json::json!(client.connection_identity());

			assert!(super::request_is_live_on(&client, &payload));
			assert!(super::request_is_live_on(&client.clone(), &payload));

			if let Some(old) = retained {
				assert!(!super::request_is_live_on(&client, &old));
			}

			retained = Some(payload.clone());

			send.send(Ok(serde_json::json!({"method":"serverRequest/resolved","params":{"threadId":"thread","requestId":7}}))).await.unwrap();
			events.recv().await.unwrap();

			assert!(!super::request_is_live_on(&client, &payload));
		}
	}

	#[tokio::test]
	async fn timer_restores_disconnected_owner_without_user_input() {
		let mut schedule = RecoverySchedule::new();
		let mut active = None;
		let deadline = schedule.next;

		schedule.restore_if_due(&mut active, deadline, async { Some("original-owner") }).await;

		assert_eq!(active, Some("original-owner"));

		// An attached owner cannot be replaced by another timer tick.
		schedule
			.restore_if_due(&mut active, schedule.next, async {
				panic!("must not reconnect a live owner")
			})
			.await;

		assert_eq!(active, Some("original-owner"));
	}

	#[tokio::test]
	async fn failed_recovery_is_rate_limited_and_success_resets_backoff() {
		let mut schedule = RecoverySchedule::new();
		let mut active = None::<()>;

		for expected_delay in [30, 60, 60, 60] {
			let due = schedule.next;

			schedule
				.restore_if_due(&mut active, due - Duration::from_nanos(1), async {
					panic!("must not retry before the recovery deadline")
				})
				.await;

			let started = tokio::time::Instant::now();

			schedule.restore_if_due(&mut active, due, async { None }).await;

			assert!(active.is_none());
			assert_eq!(schedule.delay, Duration::from_secs(expected_delay));
			assert!(schedule.next >= started + schedule.delay);
		}

		schedule.restore_if_due(&mut active, schedule.next, async { Some(()) }).await;

		assert!(active.is_some());
		assert_eq!(schedule.delay, RECOVERY_MIN_DELAY);
	}

	#[tokio::test]
	async fn stop_cancels_pending_timer_recovery() {
		let (sender, mut receiver) = watch::channel(false);
		let actor = tokio::spawn(async move {
			let mut schedule = RecoverySchedule::new();
			let mut active = None::<()>;

			tokio::select! {
				_ = agent_host::stopped(&mut receiver) => {},
				_ = schedule.restore_if_due(
					&mut active, schedule.next, future::pending()
				) => panic!("pending recovery completed"),
			}
		});

		sender.send(true).unwrap();

		time::timeout(Duration::from_secs(1), actor).await.unwrap().unwrap();
	}

	#[tokio::test]
	async fn requested_account_survives_restart_before_any_process_binding() {
		let directory = tempfile::tempdir().unwrap();
		let root = DecodexRoot::new(directory.path().canonicalize().unwrap()).unwrap();
		let store = SqliteStore::open(&root.paths()).unwrap();

		AgentCoordinator::reserve_root(&store, "agent", "Coordinate").await.unwrap();

		let config = AgentConfig::new("gpt-6-astra".into(), "medium".into(), "/tmp".into());
		let mut settings = serde_json::to_value(&config).unwrap();

		settings["account_id"] = serde_json::json!("00000000-0000-4000-8000-000000000001");

		store.bind_agent_root_settings("agent", &settings.to_string()).await.unwrap();

		drop(store);

		let store = SqliteStore::open(&root.paths()).unwrap();
		let (_, account) = agent_host::decode_settings(
			&store.read_agent_root_settings("agent").await.unwrap().unwrap(),
		)
		.unwrap();

		assert_eq!(account.unwrap().as_str(), "00000000-0000-4000-8000-000000000001");
		assert!(store.read_agent_process_binding("agent").await.unwrap().is_none());
		assert!(
			agent_host::decode_settings(&serde_json::to_string(&config).unwrap())
				.unwrap()
				.1
				.is_none()
		);

		settings["account_id"] = serde_json::json!("invalid");

		assert!(agent_host::decode_settings(&settings.to_string()).is_none());
	}

	#[tokio::test]
	async fn lost_or_delayed_acceptance_is_never_a_definite_rejection() {
		let (sender, receiver) = oneshot::channel();

		drop(sender);

		assert!(matches!(
			agent_host::await_acceptance(receiver, Duration::from_secs(1)).await,
			Err(AgentHostError::Unknown(_))
		));

		let (_sender, receiver) = oneshot::channel();

		assert!(matches!(
			agent_host::await_acceptance(receiver, Duration::from_millis(10)).await,
			Err(AgentHostError::Unknown(_))
		));

		let (sender, receiver) = oneshot::channel();

		sender.send(Err(AgentHostError::Rejected("invalid identity"))).unwrap();

		assert!(matches!(
			agent_host::await_acceptance(receiver, Duration::from_secs(1)).await,
			Err(AgentHostError::Rejected("invalid identity"))
		));
	}

	#[tokio::test]
	async fn assistant_handoff_queues_one_message_without_steering_a_delivery() {
		let directory = tempfile::tempdir().unwrap();
		let root = DecodexRoot::new(directory.path().canonicalize().unwrap()).unwrap();
		let store = SqliteStore::open(&root.paths()).unwrap();

		store
			.create_assistant(AgentCoordinator::new_conversation_work("personal").unwrap())
			.await
			.unwrap();
		store.bind_agent_thread("personal".into(), "home".into()).await.unwrap();

		let (io, _server) = io::duplex(4_096);
		let (reader, writer) = io::split(io);
		let (client, _) = AppServerClient::from_io(reader, writer);
		let mut agent = AgentCoordinator::new(
			store.clone(),
			client,
			AgentConfig::new("gpt-6-astra".into(), "medium".into(), "/tmp".into()),
		)
		.unwrap();
		let input = |thread: Option<&str>| AgentActionDto::Steer {
			work_id: EntityId::new("personal").unwrap(),
			turn_id: WireText::new("completed").unwrap(),
			next_turn_thread: thread.map(|s| WireText::new(s).unwrap()),
			text: HistoryText::new("When does the bus leave?").unwrap(),
			attachments: vec![],
			task_references: vec![],
		};

		for thread in [None, Some("different")] {
			assert!(matches!(
				super::AgentHost::steer_action(&store, &mut agent, input(thread), "exact").await,
				Err(AgentHostError::Rejected(_))
			));
		}

		assert!(!store.agent_message_received("personal".into(), "exact".into()).await.unwrap());

		for _ in 0..2 {
			super::AgentHost::steer_action(&store, &mut agent, input(Some("home")), "input")
				.await
				.unwrap();
		}

		assert!(store.agent_message_received("personal".into(), "input".into()).await.unwrap());

		store.begin_agent_dispatch("personal".into()).await.unwrap();
		store.acknowledge_agent_dispatch("personal".into(), "result".into()).await.unwrap();

		super::AgentHost::steer_action(&store, &mut agent, input(Some("home")), "second")
			.await
			.unwrap();

		let events = store.list_agent_wake_events("personal".into(), 20).await.unwrap();

		assert_eq!(events.iter().filter(|e| e.event_kind == "user_message").count(), 2);
		assert_eq!(
			store.get_agent_work_item("personal".into()).await.unwrap().active_turn_id.as_deref(),
			Some("result")
		);
	}

	#[tokio::test]
	async fn event_stream_eof_preserves_uncertain_dispatch() {
		let directory = tempfile::tempdir().unwrap();
		let root = DecodexRoot::new(directory.path().canonicalize().unwrap()).unwrap();
		let store = SqliteStore::open(&root.paths()).unwrap();

		AgentCoordinator::reserve_root(&store, "agent", "Coordinate").await.unwrap();

		store.bind_agent_thread("agent".into(), "opaque-thread".into()).await.unwrap();
		store.begin_agent_dispatch("agent".into()).await.unwrap();

		let (io, _server) = io::duplex(4_096);
		let (reader, writer) = io::split(io);
		let (client, _) =
			decodex_codex::app_server_client::AppServerClient::from_io(reader, writer);
		let coordinator = AgentCoordinator::new(
			store.clone(),
			client,
			AgentConfig::new("gpt-6-astra".into(), "medium".into(), "/tmp".into()),
		)
		.unwrap();
		let (sender, events) = mpsc::channel(1);

		drop(sender);

		let mut active = Some(("agent".into(), coordinator, events));
		let crate::agent::managed_tools::Input::Native(event) =
			agent_host::receive(&mut active).await
		else {
			panic!("expected closed connection")
		};

		assert!(matches!(event, ServerEvent::Closed(ClientError::Closed)));

		let error = active.as_mut().unwrap().1.handle_event(event).await.unwrap_err();

		assert!(!agent_host::event_failure_needs_attention(true, &error));
		assert_eq!(
			store.get_agent_work_item("agent".into()).await.unwrap().dispatch_state,
			decodex_database::AgentDispatchState::Unknown
		);
	}

	#[tokio::test]
	async fn occupied_conversation_rejects_input_without_queuing() {
		let directory = tempfile::tempdir().unwrap();
		let root = DecodexRoot::new(directory.path().canonicalize().unwrap()).unwrap();
		let store = SqliteStore::open(&root.paths()).unwrap();

		AgentCoordinator::reserve_root(&store, "agent", "Coordinate").await.unwrap();

		for index in 0..1_000 {
			store
				.enqueue_agent_event(EnqueueAgentEvent {
					source_event_id: format!("older-diagnostic-{index}"),
					work_item_id: "agent".into(),
					event_kind: "diagnostic".into(),
					payload: "{}".into(),
				})
				.await
				.unwrap();
		}

		store.record_agent_thread_in_use("agent".into(), "Open elsewhere".into()).await.unwrap();

		assert!(
			agent_host::persist_input(&store, "agent", "blocked", "Do this", None).await.is_err()
		);
		assert!(
			!store
				.list_agent_wake_events("agent".into(), 100)
				.await
				.unwrap()
				.iter()
				.any(|e| e.event_kind == "user_message")
		);

		store.resolve_agent_thread_in_use("agent".into()).await.unwrap();

		agent_host::persist_input(&store, "agent", "new-send", "Do this", None).await.unwrap();

		assert_eq!(
			store
				.list_agent_wake_events("agent".into(), 100)
				.await
				.unwrap()
				.iter()
				.filter(|e| e.event_kind == "user_message")
				.count(),
			1
		);
	}

	#[tokio::test]
	async fn accepted_input_survives_restart_before_process_attach() {
		let directory = tempfile::tempdir().unwrap();
		let root = DecodexRoot::new(directory.path().canonicalize().unwrap()).unwrap();
		let store = SqliteStore::open(&root.paths()).unwrap();

		AgentCoordinator::reserve_root(&store, "personal-agent", "Original input").await.unwrap();

		let config = AgentConfig::new("gpt-6-astra".into(), "medium".into(), "/tmp".into());

		store
			.bind_agent_root_settings("personal-agent", &serde_json::to_string(&config).unwrap())
			.await
			.unwrap();

		agent_host::persist_input(
			&store,
			"personal-agent",
			"start-command",
			"Original input",
			None,
		)
		.await
		.unwrap();

		drop(store);

		let store = SqliteStore::open(&root.paths()).unwrap();

		// A retried command cannot duplicate the crash-surviving input.
		agent_host::persist_input(
			&store,
			"personal-agent",
			"start-command",
			"Original input",
			None,
		)
		.await
		.unwrap();

		let events = store.list_undelivered_agent_events(20).await.unwrap();

		assert_eq!(events.len(), 1);
		assert_eq!(events[0].event_kind, "user_message");
		assert_eq!(
			serde_json::from_str::<serde_json::Value>(&events[0].payload).unwrap()["text"],
			"Original input"
		);
		assert!(store.read_agent_process_binding("personal-agent").await.unwrap().is_none());
	}

	#[tokio::test]
	async fn stop_cancels_pending_actor_operation() {
		let (sender, mut receiver) = watch::channel(false);
		let actor = tokio::spawn(async move {
			tokio::select! {
				_ = agent_host::stopped(&mut receiver) => {},
				_ = future::pending::<()>() => panic!("pending operation completed"),
			}
		});

		sender.send(true).unwrap();

		time::timeout(Duration::from_secs(1), actor).await.unwrap().unwrap();
	}

	#[tokio::test]
	async fn stop_ignores_false_updates_and_accepts_owner_drop() {
		let (sender, mut receiver) = watch::channel(false);

		sender.send(false).unwrap();

		assert!(
			time::timeout(Duration::from_millis(10), agent_host::stopped(&mut receiver))
				.await
				.is_err()
		);

		drop(sender);

		time::timeout(Duration::from_secs(1), agent_host::stopped(&mut receiver)).await.unwrap();
	}
}
