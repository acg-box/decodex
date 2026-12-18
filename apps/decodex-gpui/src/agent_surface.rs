//! Agent conversation and work overview. The service owns records and execution.

#[path = "agent_activity.rs"] mod activity;
#[path = "agent_tree.rs"] mod agent_tree;
#[path = "agent_app_exposure.rs"] mod app_exposure;
#[path = "agent_archive.rs"] mod archive;
#[path = "assistant_settings.rs"] mod assistant_settings;
#[path = "assistant_speed_settings.rs"] mod assistant_speed_settings;
pub(crate) use assistant_settings::{
	ComponentAction as RagflowComponentAction, Inspection as RagflowInspection,
};
#[path = "agent_async_questions.rs"] mod async_questions;
#[path = "agent_attached_branches.rs"] mod attached_branches;
#[path = "agent_automations.rs"] mod automations;
#[path = "agent_capabilities.rs"] mod capabilities;
#[path = "agent_catalog_browser.rs"] pub(super) mod catalog_browser;
#[path = "agent_composer.rs"] mod composer;
#[path = "agent_context_settings.rs"] mod context_settings;
#[path = "conversation_divider.rs"] mod conversation_divider;
#[path = "agent_conversation_metric.rs"] mod conversation_metric;
#[path = "agent_creation_defaults.rs"] mod creation_defaults;
#[path = "agent_creation_setup.rs"] mod creation_setup;
#[path = "agent_debug_reload.rs"] mod debug_reload;
#[path = "agent_deliveries.rs"] mod deliveries;
#[path = "agent_detail.rs"] mod detail;
#[path = "agent_dictation.rs"] mod dictation;
#[path = "agent_dock.rs"] mod dock;
#[path = "agent_drafts.rs"] mod drafts;
#[path = "agent_execution_dock.rs"] mod execution_dock;
#[path = "agent_execution_intent.rs"] mod execution_intent;
#[path = "agent_graph.rs"] mod graph;
#[path = "agent_guardian.rs"] mod guardian;
#[path = "agent_handoff_view.rs"] mod handoff_view;
#[path = "agent_handoffs.rs"] mod handoffs;
#[path = "agent_hooks.rs"] mod hooks;
#[path = "agent_inspection.rs"] mod inspection;
#[path = "agent_install.rs"] mod install;
#[path = "agent_integrations.rs"] mod integrations;
#[path = "agent_item_context.rs"] mod item_context;
#[path = "agent_list_status.rs"] mod list_status;
#[path = "agent_live_settings.rs"] mod live_settings;
#[path = "local_file_viewer.rs"] mod local_file_viewer;
#[path = "agent_local_files.rs"] mod local_files;
#[path = "agent_markdown.rs"] mod markdown;
#[path = "agent_mcp_forms.rs"] mod mcp_forms;
#[path = "agent_memory.rs"] mod memory;
#[path = "agent_misalignment.rs"] mod misalignment;
#[path = "agent_model_settings.rs"] mod model_settings;
#[path = "agent_models.rs"] mod models;
#[path = "agent_native_agents.rs"] mod native_agents;
#[cfg(all(target_os = "macos", not(test)))]
#[path = "agent_native_composer.rs"]
mod native_composer;
#[path = "agent_native_goal.rs"] mod native_goal;
#[cfg(all(target_os = "macos", not(test)))]
#[path = "agent_native_menu.rs"]
mod native_menu;
#[path = "agent_timeline.rs"] mod native_timeline;
#[path = "agent_navigation.rs"] mod navigation;
#[path = "agent_navigation_sidebar.rs"] mod navigation_sidebar;
#[path = "agent_output_stream.rs"] mod output_stream;
#[path = "agent_panel_controls.rs"] mod panel_controls;
#[path = "agent_permissions.rs"] mod permissions;
#[path = "agent_portfolio.rs"] mod portfolio;
#[path = "agent_progress.rs"] mod progress;
#[path = "agent_prompt_edit.rs"] mod prompt_edit;
#[path = "agent_prompts.rs"] mod prompts;
#[path = "agent_question_notices.rs"] mod question_notices;
#[path = "agent_read_state.rs"] mod read_state;
#[path = "agent_recap.rs"] mod recap;
#[path = "agent_requests.rs"] mod requests;
#[path = "agent_resource_owners.rs"] mod resource_owners;
#[path = "agent_resources.rs"] mod resources;
#[path = "agent_response_metrics.rs"] mod response_metrics;
#[path = "agent_sample.rs"] mod sample;
#[path = "agent_search_settings.rs"] mod search_settings;
#[path = "agent_selectable_text.rs"] mod selectable_text;
#[path = "agent_send_preview.rs"] mod send_preview;
#[path = "agent_skills.rs"] mod skills;
#[path = "agent_speed.rs"] mod speed;
#[path = "agent_steer_receipts.rs"] mod steer_receipts;
#[path = "agent_text_reveal.rs"] mod text_reveal;
#[path = "agent_thread_registration.rs"] mod thread_registration;
#[path = "agent_transcript.rs"] mod transcript;
#[path = "agent_usage_estimates.rs"] pub(super) mod usage_estimates;
#[path = "agent_usage_evidence.rs"] mod usage_evidence;
#[path = "agent_voice.rs"] mod voice;
#[path = "agent_voice_settings.rs"] mod voice_settings;
#[path = "agent_weather.rs"] mod weather;
#[path = "agent_work_board.rs"] mod work_board;
#[path = "agent_work_browser.rs"] mod work_browser;
#[path = "agent_workspace.rs"] mod workspace;
#[path = "agent_workspace_size.rs"] mod workspace_size;

use crate::ui_theme::typography;
use std::{
	cell::{Cell, RefCell},
	collections::HashSet,
	process,
	rc::Rc,
	time::{Duration, SystemTime, UNIX_EPOCH},
};

use futures_util::FutureExt as _;
use gpui::{
	AnyElement, AppContext as _, Bounds, ClipboardItem, Context, Div, Entity, FocusHandle,
	Focusable, FontWeight, KeyDownEvent, Pixels, Point, Render, Role, ScrollHandle, SharedString,
	Task, Window,
	prelude::{
		FluentBuilder, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
		Styled, StyledImage,
	},
};
use tokio::runtime::Builder;

use crate::{
	composer_input::{ComposerEvent, ComposerInput, SubmitComposer},
	frame_trace,
	panel_preferences::PanelDefaults,
	shell::{workspace_symbols, workspace_symbols::Symbol},
	ui_feedback::Feedback,
	ui_loading::{self, WorkspaceArrival},
	ui_motion::{self, SmoothControl, Tween},
	ui_theme::{
		self, BLUE, CAPTION_SIZE, COMPOSER_TOP_GAP, HOVER_FILL, MESSAGE_GAP, MESSAGE_MATERIAL,
		TEXT_MUTED, USER_MESSAGE_INSET, WARNING,
	},
	ui_working::Working,
};
use activity::{HistoryKey, HistoryMark, HistoryNavigation, WheelScroll};
use async_questions::{Editor, Submission};
use capabilities::CatalogContext;
use decodex_protocol::{
	AgentAccountQuotaRecovery, AgentActionDto, AgentAttachmentDto, AgentClient,
	AgentCommandResponse, AgentDispatchStateDto, AgentExecutionOverrides, AgentHistoryEntryDto,
	AgentHistoryResult, AgentIntegrationsResult, AgentLiveMessageKind, AgentPendingEventDto,
	AgentRequestResult, AgentRequestedDecision, AgentResourcesResult, AgentSnapshotDto,
	AgentSnapshotResult, AgentStartDto, AgentTaskReferenceDto, AgentUsageEstimateResult,
	AgentWorkItemDto, AgentWorkKindDto, AgentWorkStatusDto, ClientProfile, CommandError,
	ConversationModel, ConversationReasoningEffort, ConversationWorkingDirectory,
	DesktopCreationIntent, DesktopMessage, DesktopMessageState, DesktopQuestionDraft, EntityId,
	HistoryText, IdempotencyKey, InitialModelCatalogResult, MAX_HISTORY_INLINE_BYTES,
	PermissionMode, ServiceTier, WireText, work::WorkPortfolio,
};
use deliveries::OpenDelivery;
use detail::ActivityDetailState;
use dictation::DictationUi;
use dock::Evidence;
use drafts::{Profiles, SubmissionState};
use handoffs::Handoffs;
use native_agents::NativeAgents;
use native_timeline::Timeline;
pub(crate) use navigation::AgentLocation;
use output_stream::OutputStream;
use question_notices::QuestionNotices;
use recap::Automatic;
use requests::{QuestionTimer, RequestReader};
use response_metrics::{FinishedFooter, FooterPresentation, ResponseMetrics};
use selectable_text::SelectableText;
use skills::Picker;
use text_reveal::StreamingText;
use voice::{
	CaptionHistory, VoiceUi,
	history::{self, ReadingSpace, VoiceBlock},
};
pub(crate) use voice::{MicrophoneTest, MicrophoneTestUpdate, capture_inputs};
use workspace::PageView;

const DELIVERY_UNCONFIRMED: &str =
	"Delivery unconfirmed. Check the original conversation before resending.";

#[derive(Clone, Debug, Eq, PartialEq)]
enum LoadState {
	Idle,
	Loading,
	Ready,
	Unavailable,
	Stale,
	AccountQuotaRecovery(AgentAccountQuotaRecovery),
	Capacity { work: u64, edges: u64, events: u64 },
}

type SnapshotRead = Task<Result<(AgentSnapshotResult, Option<HistoryRequest>), ()>>;

struct HistoryRequest {
	owner: EntityId,
	result: tokio::sync::oneshot::Receiver<AgentHistoryResult>,
	worker: Task<()>,
}

struct LocalHistoryRead {
	owner: String,
	question_scope: Option<String>,
	result: tokio::sync::oneshot::Receiver<AgentHistoryResult>,
	_wake: Task<()>,
}

pub(super) struct StartupSnapshot {
	profile: ClientProfile,
	receiver: tokio::sync::oneshot::Receiver<(u64, SnapshotRead)>,
}

impl StartupSnapshot {
	pub(super) fn prepare(
		lifecycle: &mut crate::client_lifecycle::ClientLifecycle,
		profile: ClientProfile,
		executor: gpui::BackgroundExecutor,
	) -> Self {
		let (sender, receiver) = tokio::sync::oneshot::channel();
		let read_profile = profile.clone();
		lifecycle.on_first_online(move |generation| {
			if !sender.is_closed() {
				let _ = sender.send((generation, request_snapshot(read_profile, &executor, true)));
			}
		});
		Self { profile, receiver }
	}

	fn take(mut self, generation: u64, profile: Option<&ClientProfile>) -> Option<SnapshotRead> {
		if profile != Some(&self.profile) {
			return None;
		}
		// The worker sends the read before it publishes this generation's Online view.
		let (started, read) = self.receiver.try_recv().ok()?;
		(started == generation).then_some(read)
	}
}

fn request_snapshot(
	profile: ClientProfile,
	executor: &gpui::BackgroundExecutor,
	startup: bool,
) -> SnapshotRead {
	crate::frame_trace::startup_once!("workspace-snapshot-request");
	let background = executor.clone();
	executor.spawn(async move {
		let runtime = Builder::new_current_thread().enable_all().build().map_err(|_| ())?;
		let result = runtime.block_on(AgentClient::new(profile.clone()).query()).map_err(|_| ());
		crate::frame_trace::startup_once!("workspace-snapshot-response");
		let result = result?;
		let history = if startup && let AgentSnapshotResult::Available(snapshot) = &result {
			initial_local_history_owner(snapshot)
				.map(|owner| request_local_history(profile, owner, &background))
		} else {
			None
		};
		Ok((result, history))
	})
}

fn first_active_root(snapshot: &AgentSnapshotDto) -> Option<&AgentWorkItemDto> {
	snapshot.work_items.iter().find(|work| {
		work.parent_goal_id.is_none() && !snapshot.archived_work_ids.contains(&work.id)
	})
}

fn initial_local_history_owner(snapshot: &AgentSnapshotDto) -> Option<EntityId> {
	if snapshot.connection_initializing {
		return None;
	}
	let root = first_active_root(snapshot)?;
	if root.kind == AgentWorkKindDto::Task && root.codex_thread_id.is_some() {
		return None;
	}
	EntityId::new(root.id.clone()).ok()
}

fn request_local_history(
	profile: ClientProfile,
	owner: EntityId,
	executor: &gpui::BackgroundExecutor,
) -> HistoryRequest {
	crate::frame_trace::startup_once!("local-history-request");
	let work = owner.clone();
	let (reply, result) = tokio::sync::oneshot::channel();
	let worker = executor.spawn(async move {
		let history = match Builder::new_current_thread().enable_all().build() {
			Ok(runtime) => runtime
				.block_on(AgentClient::new(profile).history(work))
				.unwrap_or(AgentHistoryResult::Unavailable),
			Err(_) => AgentHistoryResult::Unavailable,
		};
		crate::frame_trace::startup_once!("local-history-response");
		let _ = reply.send(history);
	});
	HistoryRequest { owner, result, worker }
}

pub(crate) struct AgentSurface {
	#[cfg(all(target_os = "macos", not(test)))]
	native_controls: NativeControls,
	voice: Option<VoiceUi>,
	retired_voice_captions: Vec<CaptionHistory>,
	voice_task: Option<Task<()>>,
	voice_settings: voice_settings::Panel,
	search_settings: search_settings::Panel,
	context_settings: context_settings::Panel,
	memory_summary: memory::Panel,
	usage_evidence: usage_evidence::Panel,
	skills: Picker,
	recap: recap::Panel,
	sample: sample::Panel,
	prompt_edit: prompt_edit::Panel,
	automatic_recap: Automatic,
	dictation: Option<DictationUi>,
	dictation_task: Option<Task<()>>,
	activity_detail: ActivityDetailState,
	dock_evidence: Evidence,
	work_board: work_board::Board,
	report: Option<OpenReport>,
	handoffs: Handoffs,
	deliveries: Entity<deliveries::Panel>,
	resources: Option<(String, Option<AgentResourcesResult>)>,
	resources_task: Option<Task<()>>,
	related_resources: resource_owners::Panel,
	nearby_history: item_context::Panel,
	usage_estimate: Option<(String, Option<AgentUsageEstimateResult>)>,
	usage_estimate_task: Option<Task<()>>,
	usage_estimate_epoch: u64,
	usage_estimate_updated_at: Option<i64>,
	timeline: TimelineView,
	integrations: Option<(String, Option<AgentIntegrationsResult>)>,
	integrations_task: Option<Task<()>>,
	resource_mutation_task: Option<Task<()>>,
	resource_form: ResourceForm,
	capabilities: Option<decodex_protocol::AgentCapabilitiesResult>,
	capabilities_context: Option<CatalogContext>,
	capabilities_checked: Option<std::time::Instant>,
	capability_task: Option<Task<()>>,
	capability_generation: u64,
	native_agents: NativeAgents,
	output_stream: OutputStream,
	workspace: WorkspaceView,
	presentations: SurfacePresentations,
	profile: Option<ClientProfile>,
	pub(super) startup_snapshot: Option<StartupSnapshot>,
	startup_history: Option<HistoryRequest>,
	snapshot: Option<AgentSnapshotDto>,
	automations: automations::Panel,
	assistant_settings: assistant_settings::Panel,
	state: LoadState,
	status_before_refresh: Option<LoadState>,
	selected: Option<String>,
	task: Option<Task<()>>,

	generation: u64,
	refresh_failures: u8,
	composer: Entity<ComposerInput>,
	service_tier: Option<ServiceTier>,
	steer: bool,
	effort_focus: FocusHandle,
	effort_drag: Option<(f32, f32)>,
	effort_pointer: Option<f32>,
	effort_track_bounds: Option<Bounds<Pixels>>,
	menu_trigger_bounds: std::collections::BTreeMap<&'static str, Bounds<Pixels>>,
	conversation_settings_anchor: Option<(Bounds<Pixels>, Pixels)>,
	composer_menu: Option<&'static str>,
	escape_stop: Option<(String, String, std::time::Instant)>,
	interrupting: Option<(String, String)>,
	interrupt_task: Option<Task<()>>,
	composer_menu_content: Option<&'static str>,
	attachments: Vec<AgentAttachmentDto>,
	task_references: Vec<AgentTaskReferenceDto>,
	task_reference_search: Entity<ComposerInput>,
	work_search: Entity<ComposerInput>,
	draft_profiles: Profiles,
	composer_manager: Option<String>,
	model_settings: model_settings::Panel,
	live_reviewer: live_settings::Panel,
	permission_profiles: permissions::Panel,
	task_models: models::Panel,
	hook_settings: hooks::Panel,
	app_exposure: app_exposure::Panel,
	native_goal: native_goal::Panel,
	read_state: read_state::Panel,
	model: Entity<ComposerInput>,
	cwd: Entity<ComposerInput>,
	account: Entity<ComposerInput>,
	effort: ConversationReasoningEffort,
	creation_setup_present: bool,
	creation_inherit_effort: bool,
	creation_intent: DesktopCreationIntent,
	creation_defaults_applied: bool,
	creation_defaults: Option<InitialModelCatalogResult>,
	permission_mode: PermissionMode,
	submission: SubmissionState,
	command_epoch: u64,
	sending: bool,
	uncertain: bool,
	feedback: Feedback,
	history: Option<(String, AgentHistoryResult)>,
	history_task: Option<LocalHistoryRead>,
	history_requested_for: Option<String>,
	older_task: Option<Task<()>>,
	poll_task: Option<Task<()>>,
	request: Option<AgentRequestResult>,
	request_reader: RequestReader,
	request_task: Option<Task<()>>,
	misalignment_reviewed: Option<(String, String)>,
	guardian: guardian::Panel,
	archive: archive::Panel,
	mcp_form_event: Option<i64>,
	mcp_url_opened: Option<(i64, String)>,
	mcp_inputs: std::collections::BTreeMap<String, Entity<ComposerInput>>,
	mcp_answers: std::collections::BTreeMap<String, serde_json::Value>,
	question_timers: std::collections::BTreeMap<i64, QuestionTimer>,
	question_inputs: std::collections::BTreeMap<String, Entity<ComposerInput>>,
	async_question_editor: Option<Editor>,
	async_question_submissions: Vec<Submission>,
	question_notices: QuestionNotices,
	restored_question_drafts: Vec<DesktopQuestionDraft>,
	accounts: Vec<(String, String)>,
}
impl AgentSurface {
	#[cfg(feature = "visual-capture")]
	#[allow(dead_code, reason = "capture-only interaction proof shares the main module")]
	pub(crate) fn visual_prepare_send(
		&mut self,
		profile: ClientProfile,
		message: &str,
		window: &mut Window,
		cx: &mut Context<Self>,
	) {
		self.profile = Some(profile);

		self.composer.update(cx, |input, cx| input.set_content(message, cx));
		window.focus(&self.composer.focus_handle(cx), cx);
	}

	#[cfg(feature = "visual-capture")]
	#[allow(dead_code, reason = "capture-only interaction proof shares the main module")]
	pub(crate) fn visual_send_evidence(&self, cx: &Context<Self>) -> serde_json::Value {
		serde_json::json!({"snapshot":self.snapshot,"history":self.history,"feedback":self.feedback.message,"sending":self.sending,"uncertain":self.uncertain,"draft":self.composer.read(cx).content()})
	}

	/// Render only protocol-read observations; the capture has no command profile.
	#[cfg(feature = "visual-capture")]
	#[allow(
		dead_code,
		reason = "the main binary shares this module and feature with the capture binary"
	)]
	pub(crate) fn visual_from_service(
		snapshot: AgentSnapshotResult,
		selected: Option<String>,
		history: Option<AgentHistoryResult>,
		request: Option<AgentRequestResult>,
		cx: &mut Context<Self>,
	) -> Self {
		let mut surface = Self::new(cx);

		surface.request = request;

		surface.apply_result(Ok(snapshot));

		if let Some(selected) = selected {
			surface.selected = Some(selected);
		}
		if let (Some(selected), Some(history)) = (surface.selected.clone(), history) {
			surface.history = Some((selected, history));
		}
		if let Some(request) = surface.request.clone() {
			surface.prepare_question_inputs(&request, cx);
		}

		surface.feedback =
			Feedback::neutral("Read-only capture of a disposable service projection");

		surface
	}

	pub(crate) fn new(cx: &mut Context<Self>) -> Self {
		let inputs = Self::new_inputs(cx);
		let mut surface = Self::with_inputs(inputs, cx);

		surface.restore_unbound_draft(cx);

		surface
	}

	fn with_inputs(inputs: AgentInputs, cx: &mut Context<Self>) -> Self {
		let presentations = SurfacePresentations::new(cx);
		let deliveries = cx.new(|_| deliveries::Panel::default());

		cx.subscribe(&deliveries, |s, _, event: &OpenDelivery, cx| s.open_page(&event.0, cx))
			.detach();

		let mut surface = Self::initial_state(inputs, presentations, deliveries, cx);
		let defaults = crate::session_settings::Defaults::load();
		surface.permission_mode = defaults.permissions;
		let speed = crate::session_settings::default_speed().ok();
		surface.creation_intent.service_tier = false;
		surface.service_tier = speed;
		surface
	}

	#[expect(
		clippy::too_many_lines,
		reason = "This data-only constructor lists independent state defaults without control flow."
	)]
	fn initial_state(
		inputs: AgentInputs,
		presentations: SurfacePresentations,
		deliveries: Entity<deliveries::Panel>,
		cx: &mut Context<Self>,
	) -> Self {
		Self {
			deliveries,
			voice: None,
			retired_voice_captions: Vec::new(),
			voice_task: None,
			voice_settings: Default::default(),
			search_settings: Default::default(),
			context_settings: Default::default(),
			memory_summary: Default::default(),
			usage_evidence: Default::default(),
			skills: Default::default(),
			recap: Default::default(),
			sample: Default::default(),
			prompt_edit: Default::default(),
			automatic_recap: Default::default(),
			dictation: None,
			dictation_task: None,
			activity_detail: Default::default(),
			dock_evidence: Default::default(),
			work_board: work_board::Board::new(cx),
			report: None,
			handoffs: Default::default(),
			resources: None,
			resources_task: None,
			related_resources: Default::default(),
			nearby_history: Default::default(),
			usage_estimate: None,
			usage_estimate_task: None,
			usage_estimate_epoch: 0,
			usage_estimate_updated_at: None,
			timeline: TimelineView::default(),
			integrations: None,
			integrations_task: None,
			resource_mutation_task: None,
			resource_form: ResourceForm::new(cx),
			capabilities: None,
			capabilities_context: None,
			capabilities_checked: None,
			capability_task: None,
			capability_generation: 0,
			service_tier: None,
			steer: true,
			effort_focus: cx.focus_handle(),
			effort_drag: None,
			effort_pointer: None,
			effort_track_bounds: None,
			menu_trigger_bounds: Default::default(),
			conversation_settings_anchor: None,
			#[cfg(all(target_os = "macos", not(test)))]
			native_controls: Default::default(),
			composer_menu: None,
			escape_stop: None,
			interrupting: None,
			interrupt_task: None,
			composer_menu_content: None,
			attachments: vec![],
			task_references: vec![],
			task_reference_search: Self::new_task_reference_search(cx),
			work_search: Self::new_work_search(cx),
			draft_profiles: Default::default(),
			composer_manager: None,
			native_agents: Default::default(),
			output_stream: Default::default(),
			workspace: WorkspaceView::default(),
			presentations,
			accounts: vec![],
			composer: inputs.composer,
			model: inputs.model,
			model_settings: Default::default(),
			live_reviewer: Default::default(),
			permission_profiles: Default::default(),
			task_models: Default::default(),
			hook_settings: Default::default(),
			app_exposure: Default::default(),
			native_goal: Default::default(),
			read_state: Default::default(),
			cwd: inputs.cwd,
			account: Self::account_input(cx),
			effort: ConversationReasoningEffort::High,
			creation_setup_present: false,
			creation_inherit_effort: false,
			creation_intent: Default::default(),
			creation_defaults_applied: false,
			creation_defaults: None,
			permission_mode: PermissionMode::default(),
			submission: Default::default(),
			command_epoch: 0,
			sending: false,
			uncertain: false,
			feedback: Feedback::default(),
			history: None,
			history_task: None,
			history_requested_for: None,
			older_task: None,
			poll_task: None,
			request: None,
			request_reader: Default::default(),
			request_task: None,
			misalignment_reviewed: None,
			guardian: Default::default(),
			archive: Default::default(),
			mcp_form_event: None,
			mcp_url_opened: None,
			mcp_inputs: Default::default(),
			mcp_answers: Default::default(),
			question_timers: Default::default(),
			question_inputs: Default::default(),
			async_question_editor: None,
			async_question_submissions: Vec::new(),
			question_notices: Default::default(),
			restored_question_drafts: Vec::new(),
			profile: None,
			startup_snapshot: None,
			startup_history: None,
			snapshot: None,
			automations: Default::default(),
			assistant_settings: Default::default(),
			state: LoadState::Idle,
			status_before_refresh: None,
			selected: None,
			task: None,
			generation: 0,
			refresh_failures: 0,
		}
	}

	fn new_inputs(cx: &mut Context<Self>) -> AgentInputs {
		Self::refresh_prompt(cx);

		let model = cx.new(|cx| {
			let mut input = ComposerInput::with_placeholder(31, "-", "Agent model", cx);
			if let Some(model) = crate::session_settings::Defaults::load().last_model {
				input.set_content(model.as_str(), cx);
			}
			input
		});

		let cwd = cx.new(|cx| {
			ComposerInput::with_placeholder(
				32,
				"Absolute working directory",
				"Agent working directory",
				cx,
			)
		});
		let composer = cx.new(|cx| ComposerInput::message(35, "Message", "Agent message", cx));

		cx.subscribe(&composer, |s, _, event, cx| {
			match event {
				ComposerEvent::Attach(item) => s.attach_clipboard(item, cx),
				ComposerEvent::AcceptSuggestion => s.accept_prompt_suggestion(cx),
				ComposerEvent::RefreshSuggestion => s.refresh_prompt_suggestion(cx),
				ComposerEvent::Changed => {},
			}

			cx.notify();
		})
		.detach();

		AgentInputs { model, cwd, composer }
	}

	fn account_input(cx: &mut Context<Self>) -> Entity<ComposerInput> {
		cx.new(|cx| {
			ComposerInput::with_placeholder(
				33,
				"Automatic account routing",
				"Optional exact account ID",
				cx,
			)
		})
	}

	fn load_history(&mut self, cx: &mut Context<Self>) {
		if self.is_new_conversation() {
			return;
		}
		if self.native_agents.selected.is_none()
			&& self.read_connection_ready()
			&& let Some(work) =
				self.conversation_work().filter(|w| w.kind == AgentWorkKindDto::Task)
			&& let Some(thread) = work.codex_thread_id
		{
			self.enter_native_conversation(&work.id, &thread, cx);

			return;
		}
		if self.native_agents.selected.is_some() {
			self.refresh_open_native_history(cx);

			return;
		}

		self.refresh_open_native_history(cx);
		self.load_local_history(cx);
		self.load_guardian_reviews(cx);
		self.load_archive_state(false, cx);
	}

	fn load_local_history(&mut self, cx: &mut Context<Self>) {
		if self.history.as_ref().is_some_and(|(id, _)| self.selected.as_ref() != Some(id)) {
			self.history = None;
		}

		let (Some(profile), Some(id)) = (self.profile.clone(), self.selected.clone()) else {
			return;
		};

		if self.history_task.is_some() && self.history_requested_for.as_ref() == Some(&id) {
			return;
		}

		let question_scope = self.question_notice_scope(&id);

		self.question_notices.begin(question_scope.clone());

		self.history_requested_for = Some(id.clone());
		self.timeline.read_at = Some(std::time::Instant::now());

		let Ok(work_id) = EntityId::new(id.clone()) else {
			return;
		};
		let HistoryRequest { result, worker, .. } =
			self.startup_history.take().filter(|request| request.owner == work_id).unwrap_or_else(
				|| request_local_history(profile, work_id, cx.background_executor()),
			);
		let wake = cx.spawn(async move |surface, cx| {
			worker.await;
			let _ = surface.update(cx, Self::receive_local_history);
		});
		self.history_task =
			Some(LocalHistoryRead { owner: id, question_scope, result, _wake: wake });
	}

	fn receive_local_history(&mut self, cx: &mut Context<Self>) {
		let Some(history) = self.history_task.as_mut().and_then(|read| read.result.try_recv().ok())
		else {
			return;
		};
		let LocalHistoryRead { owner: id, question_scope, .. } =
			self.history_task.take().expect("ready local history");
		crate::frame_trace::startup_once!("local-history-received");
		if self.question_notice_scope(&id) != question_scope {
			return;
		}
		if self.selected.as_ref() == Some(&id) {
			self.observe_question_notices(&history);

			if matches!(history, AgentHistoryResult::Available { .. })
				&& self.acknowledge_open_handoff(&id)
			{
				cx.notify();
			}
			if self
				.history
				.as_ref()
				.is_some_and(|(owner, previous)| owner == &id && previous == &history)
			{
				self.recover_expired_question_drafts(&id, &history, cx);
				return;
			}
			if matches!(history, AgentHistoryResult::Available { .. })
				|| !self.history.as_ref().is_some_and(|(current, saved)| {
					current == &id && matches!(saved, AgentHistoryResult::Available { .. })
				}) {
				if !self.voice_on_current_conversation()
					&& !self.timeline.follow_paused.contains(&id)
				{
					let scroll = self.timeline.scroll.entry(id.clone()).or_default();
					if (scroll.offset().y + scroll.max_offset().y).abs() < gpui::px(24.) {
						self.timeline.latest_follow_work = Some(id.clone());
					}
				}

				if self.feedback.message == "Message saved. Waiting for agent…" {
					let previous = self
						.history
						.as_ref()
						.filter(|(owner, _)| owner == &id)
						.and_then(|(_, old)| Self::last_assistant_reply(old));

					if Self::last_assistant_reply(&history) > previous {
						self.feedback.clear();
					}
				}

				self.reconcile_voice_captions(&id, &history);
				self.recover_expired_question_drafts(&id, &history, cx);
				self.prune_async_question_drafts(&id, &history);
				self.timeline.cache.insert(id.clone(), history.clone());

				self.history = Some((id, history));
			}

			cx.notify();
		}
	}

	fn last_assistant_reply(history: &AgentHistoryResult) -> Option<i64> {
		match history {
			AgentHistoryResult::Available { entries, .. } =>
				entries.iter().filter(|e| e.kind == "assistant").map(|e| e.id).max(),
			_ => None,
		}
	}

	pub(crate) fn seed_context(
		&mut self,
		cwd: Option<ConversationWorkingDirectory>,
		accounts: Vec<(String, String)>,
		cx: &mut Context<Self>,
	) {
		if self.root_id().is_none() && self.creation_setup(cx).is_some() {
			self.creation_setup_present = true;
		}
		if !self.creation_setup_present
			&& self.cwd.read(cx).content().is_empty()
			&& let Some(cwd) = cwd
		{
			self.cwd.update(cx, |input, cx| input.set_content(cwd.as_str(), cx));

			self.creation_setup_present = true;
		}

		self.accounts = accounts;

		cx.notify();
	}

	fn cycle_account(&mut self, cx: &mut Context<Self>) {
		let current = self.account.read(cx).content();
		let next = if current.is_empty() {
			self.accounts.first().map(|(id, _)| id.clone())
		} else {
			self.accounts
				.iter()
				.position(|(id, _)| id == current)
				.and_then(|index| self.accounts.get(index + 1))
				.map(|(id, _)| id.clone())
		};

		self.account.update(cx, |input, cx| input.set_content(next.as_deref().unwrap_or(""), cx));
		cx.notify();
	}

	fn load_request(&mut self, event_id: i64, cx: &mut Context<Self>) {
		let Some(profile) = self.profile.clone() else {
			return;
		};
		let Some(snapshot) = self.snapshot.as_ref() else { return };
		let Some(event) = snapshot
			.pending_events
			.iter()
			.find(|event| {
				event.id == event_id && self.selected.as_ref() == Some(&event.work_item_id)
			})
			.cloned()
		else {
			return;
		};
		let source = RequestReadSource {
			profile_epoch: self.command_epoch,
			runtime_source: snapshot.runtime_source.clone(),
			event,
		};

		self.request = None;

		let request = cx.background_executor().spawn(async move {
			let Ok(runtime) = Builder::new_current_thread().enable_all().build() else {
				return AgentRequestResult::Unavailable;
			};

			runtime
				.block_on(AgentClient::new(profile).request(event_id))
				.unwrap_or(AgentRequestResult::Unavailable)
		});

		self.request_task = Some(cx.spawn(async move |surface, cx| {
			let result = request.await;
			let _ = surface.update(cx, |surface, cx| {
				surface.finish_request(source, result, cx);
			});
		}));

		cx.notify();
	}

	fn finish_request(
		&mut self,
		source: RequestReadSource,
		result: AgentRequestResult,
		cx: &mut Context<Self>,
	) {
		if self.command_epoch != source.profile_epoch {
			return;
		}

		self.request_task = None;

		if self.selected.as_ref() == Some(&source.event.work_item_id)
			&& matches!(self.displayed_load_state(), LoadState::Ready | LoadState::Loading)
			&& self.snapshot.as_ref().is_some_and(|snapshot| {
				snapshot.runtime_source == source.runtime_source
					&& snapshot.pending_events.contains(&source.event)
			}) {
			if let Some(scroll) = self.timeline.scroll.get(&source.event.work_item_id)
				&& !self.voice_on_current_conversation()
				&& !self.timeline.follow_paused.contains(&source.event.work_item_id)
				&& (scroll.offset().y + scroll.max_offset().y).abs() < gpui::px(24.0)
			{
				scroll.scroll_to_bottom();
			}

			self.prepare_question_inputs(&result, cx);

			self.request = Some(result);

			cx.notify();
		}
	}

	fn respond(&mut self, json: String, cx: &mut Context<Self>) {
		let Some(AgentRequestResult::Available { event_id, work_id, method, request_json }) =
			&self.request
		else {
			return;
		};

		if self.selected.as_ref() != Some(work_id) {
			return;
		}
		if !serde_json::from_str::<serde_json::Value>(&json).is_ok_and(|value| value.is_object()) {
			self.feedback = Feedback::warning("Enter a JSON object matching this request.");

			cx.notify();

			return;
		}

		let Ok(work_id) = EntityId::new(work_id.clone()) else { return };

		if json.len() > MAX_HISTORY_INLINE_BYTES
			&& let (Ok(params), Ok(response)) =
				(serde_json::from_str(request_json.as_str()), serde_json::from_str(&json))
			&& let Some(decision) =
				AgentRequestedDecision::matching_response(method, &params, &response)
		{
			self.execute(
				AgentActionDto::RespondWithRequestedDecision {
					work_id,
					event_id: *event_id,
					decision,
				},
				None,
				cx,
			);

			return;
		}

		let Ok(response_json) = HistoryText::new(json) else {
			self.feedback = Feedback::warning(format!(
				"Response exceeds {} bytes. Shorten your answers and retry.",
				decodex_protocol::MAX_HISTORY_INLINE_BYTES
			));

			cx.notify();

			return;
		};

		self.execute(
			AgentActionDto::Respond { work_id, event_id: *event_id, response_json },
			None,
			cx,
		);
	}

	fn build_submission(&self, text: &str, cx: &Context<Self>) -> Result<AgentActionDto, String> {
		if self.selected_is_archived() {
			return Err("This conversation is archived. Unarchive it to continue.".into());
		}
		let prompt = HistoryText::new(if text.trim().is_empty() {
			"Please use the selected skills and inspect the selected tasks and files.".into()
		} else {
			text.to_owned()
		})
		.map_err(|_| "Message is too long")?;

		if self.is_new_conversation() {
			let execution = self
				.draft_profiles
				.execution
				.choice(self.selected.as_deref().expect("new draft identity"));
			return Ok(AgentActionDto::NewConversation {
				cwd: self.draft_chat_folder().cloned(),
				project_id: self
					.workspace
					.new_conversation_workspace
					.as_deref()
					.map(EntityId::new)
					.transpose()
					.map_err(|_| "Invalid workspace")?,
				work_id: EntityId::new(self.selected.clone().expect("draft identity"))
					.map_err(|_| "Invalid conversation identity")?,
				text: prompt,
				execution,
				permission_mode: Some(self.creation_permission_mode()),
				attachments: self.attachments.clone(),
				task_references: self.task_references.clone(),
			});
		}
		if !self.draft_owner_available() {
			return Err("Draft conversation unavailable. Select another conversation.".into());
		}

		if let Some(root) = self.snapshot.as_ref().and_then(|snapshot| {
			snapshot
				.work_items
				.iter()
				.find(|work| {
					Some(&work.id) == self.composer_manager.as_ref().or(self.selected.as_ref())
						&& (work.parent_goal_id.is_none() || work.kind == AgentWorkKindDto::Manager)
				})
				.or_else(|| snapshot.work_items.iter().find(|work| work.parent_goal_id.is_none()))
		}) {
			return Ok(AgentActionDto::Send {
				root_id: EntityId::new(root.id.clone()).map_err(|_| "Invalid agent identity")?,
				text: prompt,
			});
		}

		if self.state != LoadState::Ready {
			return Err("Wait for conversations to load.".into());
		}

		Ok(AgentActionDto::Start(AgentStartDto {
			root_id: EntityId::new(format!("agent-{}", unique_command()))
				.map_err(|_| "Invalid agent identity")?,
			prompt,
			model: ConversationModel::new(self.model.read(cx).content().trim())
				.map_err(|_| "Enter an exact model ID.")?,
			cwd: ConversationWorkingDirectory::new(self.cwd.read(cx).content().trim())
				.map_err(|_| "Enter an absolute working directory.")?,
			account_id: if self.account.read(cx).content().trim().is_empty() {
				None
			} else {
				Some(
					EntityId::new(self.account.read(cx).content().trim())
						.map_err(|_| "Invalid account ID")?,
				)
			},
			effort: self.creation_effort(),
			permission_mode: self.permission_mode,
		}))
	}

	fn submit(&mut self, cx: &mut Context<Self>) {
		if self.conversation_composer().read(cx).is_composing() {
			return;
		}

		if self.native_agents.selected.is_some() {
			self.send_native_agent(cx);

			return;
		}
		// Live uses this slot for the microphone. Do not send a hidden draft.
		if self.voice_on_current_conversation() {
			return;
		}
		if self.composer_unavailable_reason().is_some() {
			cx.notify();

			return;
		}
		if self.selected_is_archived() {
			return;
		}
		if self.voice_on_current_conversation() {
			return;
		}
		if self.dictation.is_some() {
			self.send_dictation(cx);

			return;
		}
		if self.submit_question_answer(cx) {
			return;
		}

		if let Some(error) = self.composer_capability_error(cx) {
			self.feedback = Feedback::error(error);

			cx.notify();

			return;
		}

		if self.sending || self.uncertain {
			return;
		}

		let text = self.composer.read(cx).content().to_owned();

		if text.trim().is_empty() && self.attachments.is_empty() && self.task_references.is_empty()
		{
			return;
		}

		match self.build_submission(&text, cx) {
			Ok(action) => {
				let attachments = self.attachments.clone();
				let action = match action {
					AgentActionDto::Start(start) => AgentActionDto::StartConfigured {
						execution: AgentExecutionOverrides {
							model: Some(start.model.clone()),
							reasoning_effort: self.creation_effort(),
							service_tier: self.service_tier.clone(),
							permission_mode: None,
						},
						start,
						attachments,
						task_references: self.task_references.clone(),
					},
					AgentActionDto::Send { root_id, text } =>
						self.configured_send(root_id, text, attachments),
					action => action,
				};

				if matches!(&action, AgentActionDto::NewConversation { .. }) {
					self.workspace.opening_work = self.selected.clone();
				}

				self.execute(action, Some(text), cx);
			},
			Err(message) => {
				self.feedback = Feedback::error(message);

				cx.notify();
			},
		}
	}

	fn command_connection_ready(&self) -> bool {
		!self.connection_initializing() && self.read_connection_ready()
	}

	fn read_connection_ready(&self) -> bool {
		if self.workspace_connecting() {
			return false;
		}

		*self.displayed_load_state() == LoadState::Ready
			|| (self.state == LoadState::Loading
				&& self.status_before_refresh.is_none()
				&& self.snapshot.is_some())
	}

	pub(super) fn steer_identity(
		&self,
		action: &AgentActionDto,
		key: &IdempotencyKey,
	) -> Option<decodex_protocol::AgentSteerIdentity> {
		let AgentActionDto::Steer { work_id, turn_id, .. } = action else { return None };
		let work =
			self.snapshot.as_ref()?.work_items.iter().find(|work| work.id == work_id.as_str())?;

		Some(decodex_protocol::AgentSteerIdentity {
			work_id: work_id.clone(),
			thread_id: WireText::new(work.codex_thread_id.clone()?).ok()?,
			turn_id: turn_id.clone(),
			submission_id: key.clone(),
		})
	}

	fn execute(&mut self, action: AgentActionDto, draft: Option<String>, cx: &mut Context<Self>) {
		self.submit_command(action, draft, None, cx);
	}

	fn submit_command(
		&mut self,
		mut action: AgentActionDto,
		draft: Option<String>,
		retry: Option<(IdempotencyKey, DesktopMessage)>,
		cx: &mut Context<Self>,
	) {
		if matches!(
			&action,
			AgentActionDto::Send { .. }
				| AgentActionDto::RetryInput { .. }
				| AgentActionDto::SendConfigured { .. }
				| AgentActionDto::Steer { .. }
				| AgentActionDto::NativeAgentInput { .. }
				| AgentActionDto::AnswerQuestion { .. }
				| AgentActionDto::SkipQuestion { .. }
		) {
			self.reset_recap();
			self.reset_sample();
			self.reset_prompt_edit();
		}
		if self.draft_quit_in_progress() {
			return;
		}

		if let AgentActionDto::Interrupt { work_id, turn_id } = action {
			self.request_interrupt(work_id, turn_id, cx);

			return;
		}

		if self.sending || self.uncertain {
			return;
		}

		let Some(profile) = self.profile.clone() else {
			self.feedback = Feedback::error("No service profile is configured.");

			cx.notify();

			return;
		};

		if !self.command_connection_ready() {
			self.feedback = Feedback::error(
				"Connection unavailable. Your draft is in this window. Refresh before sending.",
			);

			cx.notify();

			return;
		}

		let (execution_intent, speed_fallback) = self.prepare_submission_speed(&mut action, cx);
		let key = IdempotencyKey::new(unique_command()).expect("bounded command identity");
		let pending = PendingCommand {
			key: Some(key.clone()),
			steer: self.steer_identity(&action, &key),
			execution_intent,
			speed_fallback,
			epoch: self.command_epoch,
			attachments: draft.as_ref().map(|_| self.attachments.clone()),
			references: draft.as_ref().map(|_| self.task_references.clone()),
			owner: self.visible_composer_owner(),
			draft,
		};
		let message = retry.as_ref().map(|(_, message)| message.clone()).or_else(|| {
			draft_for_message(&action, pending.draft.as_deref(), pending.owner.as_deref())
		});

		if let Some(mut message) = message {
			if retry.is_none() {
				message.thread_id = match &action {
					AgentActionDto::NativeAgentInput { thread_id, .. } => Some(thread_id.clone()),
					AgentActionDto::NewConversation { .. }
					| AgentActionDto::Start(_)
					| AgentActionDto::StartConfigured { .. } => None,
					_ => self
						.conversation_work()
						.and_then(|work| work.codex_thread_id)
						.and_then(|thread| WireText::new(thread).ok()),
				};
			}

			message.state = DesktopMessageState::Sending;
			message.error = None;

			if let Err(error) =
				self.stage_message(&key, message, retry.as_ref().map(|(key, _)| key), cx)
			{
				self.feedback = Feedback::error(error);

				cx.notify();

				return;
			}
		}

		self.capture_send_preview(&pending);

		if pending.draft.is_some() {
			if self.workspace.preview_page == self.conversation_page() {
				self.workspace.preview_page = None;
			}

			self.follow_latest_after_send(cx);
		}

		self.sending = true;
		self.feedback = Feedback::neutral("Sending…");

		if pending.steer.is_some() {
			self.submission.pending = Some(pending.clone());
		}

		self.submission.unconfirmed.push(key.clone());
		self.begin_question_submission(&action, &key, cx);

		self.submission.waiting = Some(QueuedCommand {
			profile,
			action,
			key,
			pending,
			runtime_source: self.snapshot.as_ref().and_then(|s| s.runtime_source.clone()),
		});

		self.save_draft_document(cx);
		cx.notify();
	}

	fn dispatch_saved_command(&mut self, queued: QueuedCommand, cx: &mut Context<Self>) {
		if self.command_epoch != queued.pending.epoch
			|| self.profile.as_ref() != Some(&queued.profile)
		{
			return;
		}

		// Only this live write-ahead slot proves that dispatch never started. Restored
		// Sending/Unconfirmed records still require receipt reconciliation, not replay.
		let followup = matches!(
			queued.action,
			AgentActionDto::Send { .. } | AgentActionDto::SendConfigured { .. }
		) && queued.pending.draft.is_some();
		if followup && !self.queued_followup_matches(&queued) {
			self.finish_command(
				queued.pending,
				Err("Not sent: the conversation or connection identity changed. Draft kept.".into()),
				cx,
			);
			return;
		}
		if !self.command_connection_ready() || (followup && !self.waiting_followup_ready()) {
			if followup && queued.runtime_source.is_some() {
				self.submission.waiting = Some(queued);
				self.feedback = Feedback::neutral("Waiting for connection. Nothing sent yet");
				cx.notify();
				return;
			}
			self.finish_command(
				queued.pending,
				Err("Connection changed before sending. Draft kept.".into()),
				cx,
			);

			return;
		}
		let QueuedCommand { profile, action, key, pending, .. } = queued;

		let request = cx.background_executor().spawn(async move {
			let runtime = Builder::new_current_thread()
				.enable_all()
				.build()
				.map_err(|_| "Cannot create client runtime".to_string())?;

			runtime
				.block_on(AgentClient::new(profile).execute(action, key))
				.map_err(|error| format!("Not sent. {}", super::startup_failure(error)))
		});

		self.submission.command = Some(cx.spawn(async move |surface, cx| {
			let result = request.await;
			let _ = surface.update(cx, |surface, cx| {
				surface.finish_command(pending, result, cx);
			});
		}));

		cx.notify();
	}

	fn queued_followup_matches(&self, queued: &QueuedCommand) -> bool {
		self.snapshot.as_ref().and_then(|s| s.runtime_source.as_ref())
			== queued.runtime_source.as_ref()
			&& !self.selected_is_archived()
			&& !self.uncertain
			&& self.retained_messages().iter().any(|(key, message)| {
				key == &queued.key
					&& message.state == DesktopMessageState::Sending
					&& self.local_message_target_matches(message)
			})
	}

	fn waiting_for_reconnect(&self) -> bool {
		self.submission.waiting.is_some() && !self.waiting_followup_ready()
	}

	fn waiting_followup_ready(&self) -> bool {
		self.command_connection_ready()
			&& self.composer_unavailable_reason().is_none()
			&& self.request.is_none()
			&& !self.snapshot.as_ref().is_some_and(|snapshot| {
				snapshot.pending_events.iter().any(|event| {
					Some(&event.work_item_id) == self.selected.as_ref()
						&& event.event_kind.ends_with("_pending")
				})
			})
			&& !self.conversation_work().is_some_and(|work| self.has_active_compaction(&work))
	}

	fn cancel_waiting_send(&mut self, cx: &mut Context<Self>) {
		self.cancel_queued_command(cx);
		self.save_draft_document(cx);
		cx.notify();
	}

	fn finish_command(
		&mut self,
		pending: PendingCommand,
		result: Result<AgentCommandResponse, String>,
		cx: &mut Context<Self>,
	) {
		if self.command_epoch != pending.epoch {
			return;
		}

		self.sending = false;

		if !matches!(
			&result,
			Ok(AgentCommandResponse::Accepted { .. }
				| AgentCommandResponse::PotentiallyDispatched { .. })
		) {
			self.restore_question_submission(pending.key.as_ref());
		}

		self.finish_send_preview(
			&pending,
			matches!(&result, Ok(AgentCommandResponse::Accepted { .. })),
		);
		self.settle_message(pending.key.as_ref(), &result);

		if !matches!(&result, Ok(AgentCommandResponse::PotentiallyDispatched { .. })) {
			self.submission.unconfirmed.retain(|key| Some(key) != pending.key.as_ref());
		}
		// A different command must not erase an unresolved steering receipt.
		if !matches!(&result, Ok(AgentCommandResponse::PotentiallyDispatched { .. }))
			&& pending.steer.is_some()
			&& self.submission.pending.as_ref().and_then(|saved| saved.steer.as_ref())
				== pending.steer.as_ref()
		{
			self.submission.pending = None;
		}

		let current_owner = self.visible_composer_owner();
		let same_owner = current_owner == pending.owner
			|| (pending.owner.is_none()
				&& matches!(&result, Ok(AgentCommandResponse::Accepted { work_id }) if current_owner.as_deref()==Some(work_id.as_str())));

		if !same_owner
			&& matches!(&result, Ok(AgentCommandResponse::Accepted { .. }))
			&& let Some(owner) = &pending.owner
			&& self.draft_profiles.texts.get(owner).map(String::as_str) == pending.draft.as_deref()
		{
			self.draft_profiles.texts.remove(owner);
		}
		if matches!(&result, Ok(AgentCommandResponse::Accepted { .. }))
			&& let Some(sent) = &pending.attachments
		{
			if same_owner {
				self.attachments.retain(|file| !sent.contains(file));
			} else if let Some(files) =
				pending.owner.as_ref().and_then(|id| self.draft_profiles.files.get_mut(id))
			{
				files.retain(|file| !sent.contains(file));
			}
		}
		if matches!(&result, Ok(AgentCommandResponse::Accepted { .. }))
			&& let Some(sent) = &pending.references
		{
			self.clear_sent_task_references(sent, same_owner, pending.owner.as_deref());
		}
		if matches!(&result, Ok(AgentCommandResponse::Accepted { .. })) {
			self.draft_profiles
				.execution
				.accepted(pending.execution_intent.as_ref(), pending.speed_fallback);
		}

		self.finish_assistant_speed_command(pending.key.as_ref(), &result);
		self.apply_command_result(
			result,
			if same_owner { pending.draft.as_deref() } else { None },
			cx,
		);
		self.save_draft_document(cx);
		self.refresh(cx);
		cx.notify();
	}

	fn apply_command_result(
		&mut self,
		result: Result<AgentCommandResponse, String>,
		draft: Option<&str>,
		cx: &mut Context<Self>,
	) {
		let surface = self;

		match result {
			Ok(AgentCommandResponse::Accepted { .. }) => {
				surface.feedback = if draft.is_some() {
					Feedback::neutral("Message saved. Waiting for agent…")
				} else {
					Feedback::default()
				};

				if draft == Some(surface.composer.read(cx).content()) {
					surface.composer.update(cx, |input, cx| {
						input.clear(cx);
						input.set_placeholder("Message", cx);
					});
				}
			},
			Ok(AgentCommandResponse::Rejected { error }) =>
				surface.feedback = Feedback::error(command_rejection_message(&error)),
			Ok(AgentCommandResponse::PotentiallyDispatched { .. }) => {
				surface.uncertain = true;
				surface.feedback = Feedback::warning(DELIVERY_UNCONFIRMED);
			},
			Err(message) => surface.feedback = Feedback::error(message),
		}
	}

	fn cancel_queued_command(&mut self, _cx: &Context<Self>) {
		if let Some(queued) = self.submission.waiting.take() {
			self.finish_send_preview(&queued.pending, false);
			self.restore_question_submission(Some(&queued.key));
			self.settle_message(
				queued.pending.key.as_ref(),
				&Err("Not sent: the connection changed before dispatch.".into()),
			);
			self.submission.unconfirmed.retain(|key| key != &queued.key);

			if queued.pending.steer.is_some() {
				self.submission.pending = None;
			}

			self.sending = false;
			self.feedback = Feedback::error("Nothing sent. Input kept.");
		}
	}

	fn reset_profile_panels(&mut self, cx: &mut Context<Self>) {
		self.workspace.navigation = Default::default();
		self.assistant_settings = Default::default();
		self.workspace.archives = Default::default();
		self.workspace.registration = None;
		self.work_board.clear(cx);
		self.clear_activity_detail();
		self.reset_resources();
		self.clear_usage_estimate();
		self.reset_integrations();
		self.resource_form.feedback.clear();
		self.resource_form.title.update(cx, |input, cx| input.clear(cx));
		self.resource_form.url.update(cx, |input, cx| input.clear(cx));
		self.reset_capabilities();

		if self.composer_manager.is_some() {
			self.service_tier = None;
		}

		self.reset_model_settings();
		self.reset_live_reviewer();
		self.reset_permission_profiles();
		self.reset_task_models();
		self.reset_hook_settings();
		self.reset_app_exposure();
		self.reset_voice_settings();
		self.reset_search_settings();
		self.reset_context_settings();
		self.reset_memory_summary();
		self.reset_usage_evidence();
		self.reset_skill_picker();
		self.reset_recap();
		self.reset_sample();
		self.reset_prompt_edit();
		self.reset_attached_branches();
		self.reset_native_goal();
		self.reset_read_state();
	}

	pub(crate) fn bind_profile(&mut self, profile: Option<ClientProfile>, cx: &mut Context<Self>) {
		self.startup_snapshot = None;
		self.reset_automatic_recap();
		self.close_native_agent(cx);
		self.reset_native_agents();
		self.cancel_queued_command(cx);

		self.command_epoch += 1;
		self.submission.command = None;
		self.submission.receipt_task = None;

		if self.sending {
			self.uncertain = true;
			self.sending = false;
			self.feedback = Feedback::warning(DELIVERY_UNCONFIRMED);
		}

		self.question_notices = Default::default();

		self.async_question_submissions.clear();
		self.bind_drafts(profile.as_ref(), cx);

		let epoch = self.timeline.native.epoch + 1;

		self.timeline.native = Default::default();
		self.timeline.native.epoch = epoch;

		self.timeline.native_cache.clear();

		self.generation += 1;
		self.refresh_failures = 0;
		self.task = None;
		self.profile = profile;
		self.output_stream = Default::default();
		self.interrupting = None;
		self.interrupt_task = None;
		self.timeline.read_at = None;

		self.reset_profile_panels(cx);

		self.snapshot = None;

		self.workspace.pages.clear();
		self.native_agents.pages.clear();
		self.native_agents.timelines.clear();
		self.workspace.closing_pages.clear();
		self.workspace.ending_side_chats.clear();
		self.workspace.page_views.clear();
		self.workspace.collaboration_open_pages.clear();
		self.workspace.agent_tree_visible = false;

		self.workspace.graph_expanded = false;

		self.timeline.cache.clear();
		self.timeline.marks.clear();

		self.timeline.marks_work = None;

		self.timeline.older_history.clear();

		self.older_task = None;
		self.timeline.loading_older = false;
		self.timeline.older_retry_after = None;

		self.timeline.scroll.clear();
		self.timeline.follow_paused.clear();

		self.workspace.graph_scope = None;
		self.workspace.graph_selected = None;
		self.history = None;
		self.history_task = None;
		self.request = None;
		self.request_task = None;

		self.question_timers.clear();

		self.mcp_form_event = None;
		self.mcp_url_opened = None;

		self.mcp_inputs.clear();
		self.mcp_answers.clear();

		self.misalignment_reviewed = None;
		self.guardian = Default::default();
		self.archive = Default::default();
		self.selected = self.composer_manager.clone();
		// Binding restores local state. The retained-session owner starts the first
		// read after its connection is online, not while the daemon is starting.
		self.state = if self.profile.is_some() { LoadState::Idle } else { LoadState::Unavailable };
		self.status_before_refresh = None;
		self.poll_task = Some(cx.spawn(async move |surface, cx| {
			loop {
				cx.background_executor().timer(Duration::from_millis(500)).await;

				if surface
					.update(cx, |surface, cx| {
						surface.save_draft_document(cx);

						if should_poll_snapshot(surface.profile.is_some(), &surface.state) {
							surface.refresh(cx);
						}

						surface.load_archive_state(false, cx);

						if surface.guardian_needs_refresh() {
							surface.load_guardian_reviews(cx);
						}
					})
					.is_err()
				{
					break;
				}
			}
		}));

		cx.notify();
	}

	fn disconnect_panels(&mut self) {
		self.assistant_settings = Default::default();
		self.interrupt_automatic_recap();
		self.reset_native_agents();
		self.guardian_disconnected();
		self.reset_resources();
		self.reset_integrations();
		self.reset_model_settings();
		self.reset_live_reviewer();
		self.reset_permission_profiles();
		self.reset_task_models();
		self.reset_hook_settings();
		self.reset_app_exposure();
		self.reset_voice_settings();
		self.reset_search_settings();
		self.reset_context_settings();
		self.reset_memory_summary();
		self.reset_usage_evidence();
		self.reset_skill_picker();
		self.reset_recap();
		self.reset_sample();
		self.reset_prompt_edit();
		self.reset_attached_branches();
		self.reset_native_goal();
		self.reset_read_state();

		self.question_notices = Default::default();

		self.clear_activity_detail();
		self.clear_usage_estimate();
	}

	pub(crate) fn mark_stale(&mut self, cx: &mut Context<Self>) {
		self.startup_snapshot = None;
		self.history_task = None;
		self.disconnect_panels();
		self.reset_capabilities();

		self.output_stream = Default::default();
		self.generation += 1;

		self.archive_disconnected();

		self.task = None;
		self.state =
			if self.snapshot.is_some() { LoadState::Stale } else { LoadState::Unavailable };

		cx.notify();
	}

	pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
		self.refresh_with(None, cx);
	}

	pub(super) fn refresh_online(&mut self, generation: u64, cx: &mut Context<Self>) {
		let request = self
			.startup_snapshot
			.take()
			.and_then(|read| read.take(generation, self.profile.as_ref()));
		self.refresh_with(request, cx);
	}

	fn refresh_with(&mut self, request: Option<SnapshotRead>, cx: &mut Context<Self>) {
		self.refresh_steer_receipt(cx);

		if self.state == LoadState::Loading {
			return;
		}

		let Some(profile) = self.profile.clone() else {
			self.state = LoadState::Unavailable;

			cx.notify();

			return;
		};

		self.status_before_refresh = Some(self.state.clone());

		let background = self.state == LoadState::Ready && self.snapshot.is_some();

		self.state = LoadState::Loading;
		self.generation += 1;

		let generation = self.generation;
		let request = if let Some(mut request) = request {
			if let Some(result) = (&mut request).now_or_never() {
				self.finish_snapshot_read(result, cx);
				return;
			}
			request
		} else {
			request_snapshot(profile, cx.background_executor(), false)
		};

		self.task = Some(cx.spawn(async move |surface, cx| {
			let result = request.await;
			let _ = surface.update(cx, |surface, cx| {
				if surface.generation != generation {
					return;
				}

				surface.finish_snapshot_read(result, cx);
			});
		}));

		if !background {
			cx.notify();
		}
	}

	fn finish_snapshot_read(
		&mut self,
		result: Result<(AgentSnapshotResult, Option<HistoryRequest>), ()>,
		cx: &mut Context<Self>,
	) {
		// Normal navigation adopts the read only if it restores the same local conversation.
		let workspace = result.map(|(workspace, history)| {
			self.startup_history = history;
			workspace
		});
		self.finish_snapshot_refresh(workspace, cx);
		self.startup_history = None;
	}

	fn finish_snapshot_refresh(
		&mut self,
		result: Result<AgentSnapshotResult, ()>,
		cx: &mut Context<Self>,
	) {
		crate::frame_trace::startup_once!("workspace-snapshot-received");
		let previous = self.displayed_load_state().clone();
		let changed = match &result {
			Ok(AgentSnapshotResult::Available(snapshot)) =>
				self.snapshot.as_ref() != Some(snapshot),
			Ok(AgentSnapshotResult::AccountQuotaRecovery(recovery)) =>
				previous != LoadState::AccountQuotaRecovery(*recovery),
			_ => true,
		};

		self.apply_refreshed_snapshot(result, cx);

		if self.command_connection_ready() && self.submission.waiting.is_some() {
			self.save_draft_document(cx);
		}

		if self.read_connection_ready()
			&& (changed || self.timeline.read_at.is_none_or(|at| at.elapsed().as_secs() >= 2))
		{
			self.load_history(cx);
		}
		if !self.connection_initializing() {
			self.refresh_native_goal(cx);
			self.refresh_read_state(cx);
			self.refresh_dock_evidence(cx);
			self.refresh_factory_briefs(cx);
			self.refresh_deliveries(cx);

			self.load_capabilities(cx);
			if !self.creation_defaults_applied {
				self.apply_creation_defaults(cx);
			}

			self.sync_request(cx);
			self.refresh_composer_model_settings(cx);
			self.refresh_conversation_cost(cx);
			self.tick_question_timeout(cx);
		}
		self.observe_prompt_completion(cx);
		// Background reads keep recovery and question timers live. An identical
		// snapshot must not invalidate every presentation pane twice a second.
		if changed || previous != *self.displayed_load_state() || self.request.is_some() {
			cx.notify();
		}
	}

	fn apply_refreshed_snapshot(
		&mut self,
		result: Result<AgentSnapshotResult, ()>,
		cx: &mut Context<Self>,
	) {
		let first_snapshot = self.snapshot.is_none();
		let owner = self.visible_composer_owner();
		let previous_selection = self.selected.clone();

		if let Ok(AgentSnapshotResult::Available(snapshot)) = &result
			&& self.voice_owner().is_some_and(|voice| {
				snapshot.archived_work_ids.iter().any(|id| id == voice)
					// A local Live draft is unpublished until speech arrives. Its absence
					// is removal only after a prior snapshot actually contained it.
					|| (self.snapshot.as_ref().is_some_and(|previous| {
						previous.work_items.iter().any(|work| work.id == voice)
					}) && !snapshot.work_items.iter().any(|work| work.id == voice))
			}) {
			self.stop_voice(cx);
		}

		let ready = match &result {
			Ok(AgentSnapshotResult::Available(snapshot)) if !snapshot.connection_initializing =>
				Some(snapshot),
			_ => None,
		};
		let removed = ready.is_some_and(|snapshot| {
			!self.is_new_conversation()
				&& [self.selected.as_ref(), owner.as_ref()].into_iter().flatten().any(|id| {
					self.snapshot.as_ref().is_some_and(|previous| {
						previous.work_items.iter().any(|work| &work.id == id)
					}) && (snapshot.archived_work_ids.contains(id)
						|| !snapshot.work_items.iter().any(|work| &work.id == id))
				})
		});

		if removed {
			self.cancel_dictation(cx);

			// Bind an initial root editor before replacing the snapshot that identifies it.
			self.composer_manager = owner.clone();

			self.remember_draft_document(cx);
		}

		self.remember_native_draft(cx);

		if let Some(snapshot) = ready {
			self.retire_archived_messages(snapshot, cx);
		}

		let restore_editor = ready.is_some() && self.has_conversation_editor();
		self.apply_result(result);
		if restore_editor && self.selected.is_none() {
			// An archived or missing editor stays with its original conversation.
			// Reuse the independent local draft, even when other chats are active.
			self.new_work_conversation(cx);
		}
		if first_snapshot && let Some(id) = self.selected.clone() {
			if self.composer_manager.is_none()
				&& self.conversation_record(&id).is_some_and(|work| {
					work.parent_goal_id.is_none() || work.kind == AgentWorkKindDto::Manager
				}) {
				// The restored draft already belongs to this selected conversation.
				// Bind it directly so settings and input do not target the unused Assistant.
				self.composer_manager = Some(id.clone());
			}
			self.reveal_navigation_conversation(&id, cx);
		}

		let recovered_selection = previous_selection != self.selected;

		if (removed || recovered_selection) && !self.is_new_conversation() {
			if let Some(selected) = self.selected.clone() {
				// Use normal navigation to park the outgoing draft and restore the target's.
				self.open_page(&selected, cx);
			} else {
				self.close_native_agent(cx);

				self.history = None;
				self.request = None;
				self.request_task = None;
			}

			self.remember_draft_document(cx);
		}

		self.observe_assistant_setup(cx);
		self.continue_memory_setup(cx);
		self.open_registered_thread(cx);
	}

	fn has_conversation_editor(&self) -> bool {
		self.selected.is_some()
			|| self.composer_manager.is_some()
			|| self.workspace.new_conversation.is_some()
	}

	fn restore_snapshot_selection(&mut self, snapshot: &AgentSnapshotDto) {
		let active = |id: &str| {
			!snapshot.archived_work_ids.contains(id)
				&& snapshot.work_items.iter().any(|work| work.id == id)
		};
		if self.is_new_conversation()
			|| snapshot.connection_initializing
			|| self.selected.as_deref().is_some_and(active)
			|| self
				.workspace
				.archives
				.viewed_work()
				.is_some_and(|work| self.selected.as_ref() == Some(&work.id))
		{
			return;
		}

		let previous_page = self.conversation_page();
		let unbound = !self.has_conversation_editor();
		self.selected = self
			.selected
			.as_ref()
			.and_then(|id| self.snapshot.as_ref()?.side_chat_sources.get(id))
			.filter(|root| active(root))
			.cloned()
			.or_else(|| self.composer_manager.as_ref().filter(|owner| active(owner)).cloned())
			.or_else(|| {
				// Preserve the exact target for delivery reconciliation across windows.
				self.submission.pending.as_ref()?.owner.as_ref().filter(|id| active(id)).cloned()
			});
		if unbound && self.selected.is_none() {
			self.selected = first_active_root(snapshot).map(|work| work.id.clone());
		}
		self.restore_collaboration_sidebar(previous_page);
	}

	fn apply_result(&mut self, result: Result<AgentSnapshotResult, ()>) {
		if !matches!(&result, Ok(AgentSnapshotResult::Available(_))) {
			self.disconnect_panels();
		}

		match result {
			Ok(AgentSnapshotResult::Available(snapshot)) => {
				self.invalidate_snapshot_panels(&snapshot);
				self.renew_assistant_draft_binding(&snapshot);

				if self.snapshot.as_ref().is_some_and(|old| {
					old.runtime_source != snapshot.runtime_source
						|| old.work_items.iter().enumerate().any(|(index, work)| {
							// The service normally retains row order between snapshots.
							let current = snapshot
								.work_items
								.get(index)
								.filter(|current| current.id == work.id)
								.or_else(|| {
									snapshot.work_items.iter().find(|current| current.id == work.id)
								});
							current.is_none_or(|current| {
								current.codex_thread_id != work.codex_thread_id
							})
						})
				}) {
					self.clear_activity_detail();
				}

				self.refresh_failures = 0;

				if self.interrupting.as_ref().is_some_and(|(id, turn)| {
					snapshot
						.work_items
						.iter()
						.any(|w| &w.id == id && w.active_turn_id.as_ref() != Some(turn))
				}) {
					self.interrupting = None;
				}
				if self.feedback.message == "Message saved. Waiting for agent…"
					&& snapshot.work_items.iter().any(|work| {
						Some(&work.id) == self.selected.as_ref()
							&& (work.dispatch_state != AgentDispatchStateDto::Idle
								|| !snapshot.pending_events.iter().any(|event| {
									event.work_item_id == work.id
										&& event.event_kind == "user_message"
										&& !event.delivery_claimed
								}))
					}) {
					self.feedback.clear();
				}

				self.invalidate_native_timeline(&snapshot);

				self.restore_snapshot_selection(&snapshot);
				self.draft_profiles
					.chat_folders
					.retain(|id, _| !snapshot.work_items.iter().any(|item| &item.id == id));
				// A saved first message promotes the local editor to a real conversation,
				// including when acceptance was recovered after restarting the app.
				if self
					.workspace
					.new_conversation
					.as_ref()
					.is_some_and(|id| snapshot.work_items.iter().any(|work| &work.id == id))
				{
					self.workspace.new_conversation = None;
					self.workspace.new_conversation_permissions = None;
				}

				if let Some(profile) = &self.profile {
					self.handoffs.observe(profile.draft_scope_key(), &snapshot);
				}

				self.snapshot = Some(snapshot);
				self.state = LoadState::Ready;
			},
			Ok(AgentSnapshotResult::CapacityExceeded {
				work_items,
				dependencies,
				pending_events,
			}) => {
				self.snapshot = None;
				self.selected = None;
				self.state = LoadState::Capacity {
					work: work_items,
					edges: dependencies,
					events: pending_events,
				};
			},
			Ok(AgentSnapshotResult::AccountQuotaRecovery(recovery)) => {
				self.state = LoadState::AccountQuotaRecovery(recovery);
			},
			Ok(AgentSnapshotResult::Unavailable) => {
				self.state =
					if self.snapshot.is_some() { LoadState::Stale } else { LoadState::Unavailable };
			},
			Err(()) => {
				self.refresh_failures = self.refresh_failures.saturating_add(1);

				let previous = self.displayed_load_state().clone();
				let confirmed = previous == LoadState::Ready;

				self.state = if matches!(previous, LoadState::AccountQuotaRecovery(_)) {
					previous
				} else if self.snapshot.is_some() && confirmed && self.refresh_failures < 3 {
					LoadState::Ready
				} else if self.snapshot.is_some() {
					LoadState::Stale
				} else {
					LoadState::Unavailable
				};
			},
		}
	}

	fn invalidate_snapshot_panels(&mut self, snapshot: &AgentSnapshotDto) {
		if self.snapshot.as_ref().is_some_and(|old| {
			old.runtime_source != snapshot.runtime_source
				|| old.assistant.agent_id != snapshot.assistant.agent_id
		}) {
			self.assistant_settings = Default::default();
		}
		self.invalidate_native_agents(snapshot);
		self.invalidate_guardian(snapshot);
		self.invalidate_resources(snapshot);
		self.invalidate_integrations(snapshot);
		self.invalidate_usage_estimate(snapshot);
		self.invalidate_model_settings(snapshot);
		self.invalidate_live_reviewer_for_snapshot(snapshot);
		self.invalidate_permission_profiles(snapshot);
		self.invalidate_task_models(snapshot);
		self.invalidate_hook_settings(snapshot);
		self.invalidate_app_exposure(snapshot);
		self.invalidate_voice_settings(snapshot);
		self.invalidate_search_settings(snapshot);
		self.invalidate_context_settings(snapshot);
		self.invalidate_memory_summary(snapshot);
		self.invalidate_attached_branches(snapshot);
		self.invalidate_usage_evidence(snapshot);
		self.invalidate_recap(snapshot);
		self.invalidate_sample(snapshot);
		self.invalidate_prompt_edit(snapshot);
		self.invalidate_native_goal(snapshot);
		self.invalidate_read_state(snapshot);
	}

	fn displayed_load_state(&self) -> &LoadState {
		if self.state == LoadState::Loading {
			self.status_before_refresh.as_ref().unwrap_or(&self.state)
		} else {
			&self.state
		}
	}

	fn thread_in_use(&self, work: &str) -> bool {
		self.snapshot.as_ref().is_some_and(|snapshot| {
			snapshot.pending_events.iter().any(|event| {
				event.work_item_id == work && event.event_kind == "thread_in_use_needs_attention"
			})
		})
	}

	pub(crate) fn operation_notices(&self) -> Vec<(&'static str, String)> {
		let histories =
			self.history.iter().map(|(_, history)| history).chain(self.timeline.cache.values());
		let missing = self.token_statistics_gap();
		let mut notices: Vec<_> =
			[("Review", &self.guardian.feedback), ("Task resources", &self.resource_form.feedback)]
				.into_iter()
				.filter(|(_, detail)| !detail.is_empty())
				.map(|(title, detail)| (title, detail.clone()))
				.collect();
		let mut seen = std::collections::BTreeSet::new();

		if missing > 0 {
			let conversations = if missing == 1 { "conversation" } else { "conversations" };

			notices.push((
				"Token statistics unavailable",
				format!("Token data unavailable for {missing} completed {conversations}."),
			));
		}

		for history in histories {
			if let AgentHistoryResult::Available { entries, .. } = history {
				for entry in entries.iter().filter(|entry| startup_feature_warning(entry)) {
					if seen.insert(entry.text.clone()) {
						notices.push(("Experimental Codex features", entry.text.clone()));
					}
				}
			}
		}
		for (entries, _) in self.timeline.older_history.values() {
			for entry in entries.iter().filter(|entry| startup_feature_warning(entry)) {
				if seen.insert(entry.text.clone()) {
					notices.push(("Experimental Codex features", entry.text.clone()));
				}
			}
		}

		notices
	}

	pub(crate) fn status_notice(&self) -> Option<(&'static str, String, bool)> {
		if self.connection_initializing() {
			return None;
		}
		if !self.sending
			&& !self.feedback.is_empty()
			&& self.feedback.message != "Message saved. Waiting for agent…"
		{
			return Some((
				if self.uncertain { "Check delivery" } else { "Message status" },
				self.feedback.message.clone(),
				false,
			));
		}
		if self.selected.as_deref().is_some_and(|work| self.thread_in_use(work)) {
			return Some(("In use by another app", String::new(), false));
		}

		let title = match self.displayed_load_state() {
			LoadState::Stale => "Updates paused",
			LoadState::Unavailable => "Connection unavailable",
			LoadState::AccountQuotaRecovery(_) => "Account needs attention",
			LoadState::Capacity { .. } => "Work view unavailable",
			_ => {
				let pending = self.snapshot.as_ref()?.pending_events.iter().find(|event| {
					Some(&event.work_item_id) == self.selected.as_ref()
						&& (event.event_kind.ends_with("_needs_attention")
							|| event.event_kind.ends_with("_failed"))
				})?;

				return Some((
					"Work needs attention",
					format!("{}: {}", pending.work_item_id, pending.event_kind.replace('_', " ")),
					false,
				));
			},
		};

		Some((
			title,
			self.status_text(),
			self.profile.is_some() && self.state != LoadState::Loading,
		))
	}

	fn status_text(&self) -> String {
		match self.displayed_load_state() {
			LoadState::Idle => "Refresh to load your work.".into(),
			LoadState::Loading =>
				if self.snapshot.is_some() { "Refreshing…" } else { "Loading work…" }.into(),
			LoadState::Ready => "Up to date".into(),
			LoadState::Unavailable => if self.profile.is_none() {
				"Service not configured."
			} else {
				"Reconnecting… Work may still be running."
			}
			.into(),
			LoadState::Stale => "Updates paused. Retrying…".into(),
			LoadState::AccountQuotaRecovery(recovery) =>
				workspace::quota_recovery_message(*recovery).into(),
			LoadState::Capacity { work, edges, events } => format!(
				"Display limit reached: {work} tasks, {edges} dependencies, {events} pending events."
			),
		}
	}

	fn details(
		&self,
		snapshot: &AgentSnapshotDto,
		work: &AgentWorkItemDto,
		cx: &mut Context<Self>,
	) -> impl IntoElement {
		gpui::div()
			.id("agent-work-detail")
			.flex()
			.flex_col()
			.gap_3()
			.p_5()
			.min_w_0()
			.when(
				snapshot.pending_events.iter().any(|event| {
					event.work_item_id == work.id
						&& ["permission_pending", "user_input_pending", "server_request_pending"]
							.contains(&event.event_kind.as_str())
				}),
				|panel| panel.child(self.pending_panel(snapshot, work, cx)),
			)
			.child(self.misalignment_panel(work, cx))
			.child(self.guardian_panel(work, cx))
			.child(self.request_panel(snapshot, work, cx))
			.child(self.history_panel(work, cx))
	}

	pub(super) fn prefetch_older_history(&mut self, cx: &mut Context<Self>) {
		if self.prefetch_native_history(cx) {
			return;
		}
		if self.history_prefetch_needed() {
			self.load_older_history(cx);
		}
	}

	pub(super) fn history_viewport_underfilled(&self, work: &str) -> bool {
		self.timeline.scroll.get(work).is_some_and(|scroll| {
			f32::from(scroll.bounds().size.height) > 0. && f32::from(scroll.max_offset().y) <= 1.
		})
	}

	fn history_prefetch_needed(&self) -> bool {
		if self.timeline.loading_older || self.timeline.older_scroll_anchor.is_some() {
			return false;
		}

		let Some(id) = self.selected.as_ref().filter(|id| {
			self.timeline.follow_paused.contains(*id) || self.history_viewport_underfilled(id)
		}) else {
			return false;
		};
		let Some((owner, AgentHistoryResult::Available { next_before, .. })) =
			self.history.as_ref()
		else {
			return false;
		};

		if owner != id
			|| self
				.timeline
				.older_history
				.get(id)
				.map_or(*next_before, |(_, cursor)| *cursor)
				.is_none()
		{
			return false;
		}

		self.timeline.scroll.get(id).is_some_and(|scroll| {
			let height = f32::from(scroll.bounds().size.height);

			height > 0. && -f32::from(scroll.offset().y) <= (height * 0.6).clamp(240., 600.)
		})
	}

	fn load_older_history(&mut self, cx: &mut Context<Self>) {
		if self.timeline.loading_older
			|| self.timeline.older_retry_after.is_some_and(|at| at > std::time::Instant::now())
		{
			return;
		}

		let (Some(profile), Some((id, AgentHistoryResult::Available { next_before, .. }))) =
			(self.profile.clone(), self.history.as_ref())
		else {
			return;
		};

		if self.selected.as_ref() != Some(id) {
			return;
		}

		let before =
			self.timeline.older_history.get(id).map_or(*next_before, |(_, cursor)| *cursor);
		let Some(before) = before else {
			return;
		};
		let id = id.clone();
		let Ok(work) = EntityId::new(id.clone()) else {
			return;
		};

		self.timeline.loading_older = true;

		let request = cx.background_executor().spawn(async move {
			let runtime = Builder::new_current_thread().enable_all().build().ok()?;

			runtime.block_on(AgentClient::new(profile).history_page(work, Some(before))).ok()
		});

		self.older_task = Some(cx.spawn(async move |surface, cx| {
			let result = request.await;
			let _ = surface.update(cx, |s, cx| {
				s.timeline.loading_older = false;

				if let Some(AgentHistoryResult::Available { entries, next_before, .. }) = result
					&& next_before.is_none_or(|next| next < before)
				{
					s.timeline.older_retry_after = None;

					if s.selected.as_ref() == Some(&id)
						&& s.timeline.follow_paused.contains(&id)
						&& let Some(scroll) = s.timeline.scroll.get(&id)
					{
						s.timeline.older_scroll_anchor = Some(activity::HistoryScrollAnchor {
							work: id.clone(),
							offset: f32::from(scroll.offset().y),
							maximum: f32::from(scroll.max_offset().y),
							message: s
								.timeline
								.marks
								.iter()
								.next()
								.map(|(id, mark)| (id.clone(), mark.position.get())),
						});
					}
					if s.selected.as_ref() == Some(&id)
						&& !s.timeline.follow_paused.contains(&id)
						&& let Some(scroll) = s.timeline.scroll.get(&id)
					{
						scroll.scroll_to_bottom();
					}

					let page = s.timeline.older_history.entry(id).or_default();

					page.0.extend(entries);
					page.0.sort_by_key(|entry| entry.id);
					page.0.dedup_by_key(|entry| entry.id);

					page.1 = next_before;
				} else {
					s.timeline.older_retry_after =
						Some(std::time::Instant::now() + Duration::from_secs(3));
				}

				cx.notify();
			});
		}));

		cx.notify();
	}

	fn history_panel(&self, work: &AgentWorkItemDto, cx: &mut Context<Self>) -> impl IntoElement {
		if let Some(history) = self.item_context_history(work, cx) {
			return history;
		}
		if self.native_agents.selected.is_some() {
			return self.history_activity(
				gpui::div().w_full().min_w_0().children(self.native_timeline_panel(work, cx)),
				work,
				cx,
			);
		}

		let panel = self.saved_history_panel(work, cx);

		if work.codex_thread_id.is_some() {
			return self.history_activity(panel, work, cx);
		}
		let mut panel = panel.debug_selector(|| "saved-local-history".into());
		let mut may_prepend = false;

		match self.history.as_ref().filter(|(id, _)| id == &work.id).map(|(_, history)| history) {
			Some(AgentHistoryResult::Available {
				entries, has_more, next_before, live, ..
			}) => {
				let older = self.timeline.older_history.get(&work.id);
				may_prepend = older.map_or(*next_before, |(_, cursor)| *cursor).is_some();

				if *has_more && next_before.is_none() {
					panel = panel.child(muted("Some saved message text is shortened."));
				}

				let mut saved = std::collections::BTreeMap::new();

				if let Some((entries, _)) = older {
					for entry in entries {
						saved.insert(entry.id, entry);
					}
				}

				for entry in entries {
					saved.insert(entry.id, entry);
				}

				panel = panel.children(self.progress_history(
					saved.values().copied().collect(),
					work,
					cx,
				));

				let live = self.streamed_output(work).unwrap_or(live.as_slice());

				for message in live.iter().filter(|message| {
					work.active_turn_id.as_deref().is_none_or(|turn| turn == message.turn_id)
				}) {
					let identity =
						format!("live-{}-{}-{}", work.id, message.turn_id, message.item_id);
					let answer = message.kind == AgentLiveMessageKind::AgentMessage;
					let streamed = StreamingText::output(
						if answer {
							markdown::response_text(&message.text)
						} else {
							message.text.clone()
						},
						identity.clone(),
						false,
					)
					.into_any_element();
					let body = if answer {
						speech_bubble("assistant", &message.text, &identity, Some(streamed))
					} else {
						gpui::div()
							.w_full()
							.py(gpui::px(2.))
							.children(
								(message.kind == AgentLiveMessageKind::ReasoningSummary)
									.then(|| muted("Reasoning summary")),
							)
							.child(streamed)
					};

					panel = panel.child(body.when(message.truncated, |row| {
						row.child(muted("Preview shortened. Waiting for saved result."))
					}));
				}
			},
			Some(AgentHistoryResult::Unavailable) =>
				panel = panel.child(muted("Messages unavailable. Retrying…")),
			None => {},
		}

		let ready = self.history.as_ref().is_some_and(|(id, _)| id == &work.id);

		gpui::div().w_full().min_w_0().child(ui_loading::history(
			format!("local-history-{}", work.id),
			ready,
			self.history_task.is_none()
				&& !self.timeline.loading_older
				&& self.timeline.older_scroll_anchor.is_none()
				&& !self.history_viewport_fill_ready(),
			may_prepend,
			self.timeline.scroll.get(&work.id).cloned().unwrap_or_default(),
			gpui::px(self.workspace_composer_clearance()),
			self.history_activity(panel, work, cx),
		))
	}

	fn saved_history_panel(&self, work: &AgentWorkItemDto, cx: &mut Context<Self>) -> Div {
		gpui::div()
			.w_full()
			.min_w_0()
			.flex_none()
			.flex()
			.flex_col()
			.gap(gpui::px(MESSAGE_GAP))
			.when(
				self.prompt_editor_visible(&work.id)
					&& !self.blocked_fork_review_visible()
					&& !self.side_chat_status_visible(),
				|panel| panel.child(self.prompt_edit_panel(&work.id, cx)),
			)
			.children(self.native_timeline_panel(work, cx))
	}

	fn history_activity(
		&self,
		mut panel: Div,
		work: &AgentWorkItemDto,
		cx: &mut Context<Self>,
	) -> Div {
		let active = self.response_in_progress(work)
			|| (self.native_agents.selected.is_none()
				&& self.selected.as_ref() == Some(&work.id)
				&& (self.sending || self.feedback.message == "Message saved. Waiting for agent…"));
		let (activity, completed_turn) = self.working_presentation(work);
		let turn = (active
			&& (self.native_agents.selected.is_some()
				|| self.composer_unavailable_reason().is_none()
				|| activity == crate::ui_cloudlet::State::Attention))
			.then(|| work.active_turn_id.clone().unwrap_or_else(|| work.id.clone()))
			.or_else(|| self.uncommitted_reply_turn(work));
		let footer_progress =
			completed_turn.as_deref().and_then(|turn| self.final_footer_progress(turn));

		if self.native_agents.selected.is_none() && !self.native_history_active(work) {
			panel = panel.children(self.send_previews(&work.id));
		}

		// The composer supplies part of the shared reading gap. Keep the total
		// spacing the same as between messages, including after a saved input.
		panel = gpui::div()
			.w_full()
			.flex()
			.flex_col()
			.pb(gpui::px(MESSAGE_GAP - COMPOSER_TOP_GAP))
			.child(panel)
			.child(Working {
				activity,
				completed_turn,
				footer_progress,
				key: format!(
					"working-{}-{}",
					work.id,
					work.codex_thread_id.as_deref().unwrap_or_default()
				),
				turn,
			});

		if active
			&& self.native_history_active(work)
			&& work.active_turn_id.is_some()
			&& self.timeline.native.safety_buffering_turn_id == work.active_turn_id
		{
			panel = panel.child(
				gpui::div()
					.id("native-safety-buffering")
					.role(Role::Status)
					.child(muted("Waiting for provider safety checks…")),
			);
		}

		// Delivery records describe separate inputs. Keep them outside the response footer.
		if self.native_agents.selected.is_none() && work.codex_thread_id.is_some() {
			panel = panel.children(self.native_receipts_panel(work, cx));
		}
		for card in self.local_message_cards(cx) {
			panel = panel.child(gpui::div().mt(gpui::px(MESSAGE_GAP)).child(card));
		}

		panel.when(self.native_agents.selected.is_none(), |p| {
			p.relative()
				.children(self.live_chat_caption(&work.id, cx))
				.children(self.live_voice_scroll_observer(&work.id, cx))
		})
	}

	fn capacity_retry_control(
		&self,
		work_id: String,
		event_id: i64,
		cx: &mut Context<Self>,
	) -> impl IntoElement {
		self.workspace_action(
			format!("cancel-capacity-retry-{event_id}"),
			"Cancel automatic retry".into(),
			move |s, cx| {
				if let Ok(work_id) = EntityId::new(work_id.clone()) {
					s.execute(AgentActionDto::CancelCapacityRetry { work_id, event_id }, None, cx);
				}
			},
			cx,
		)
	}

	fn pending_panel(
		&self,
		snapshot: &AgentSnapshotDto,
		work: &AgentWorkItemDto,
		cx: &mut Context<Self>,
	) -> impl IntoElement {
		let mut panel = gpui::div().flex().flex_col().gap_2();

		for event in snapshot
			.pending_events
			.iter()
			.filter(|event| event.work_item_id == work.id && event.event_kind.ends_with("_pending"))
		{
			let id = event.id;

			panel = panel.child(
				gpui::div()
					.id(SharedString::from(format!("review-request-{id}")))
					.role(Role::Button)
					.tab_index(0)
					.aria_label("Review request")
					.cursor_pointer()
					.text_color(ui_theme::rgb(BLUE))
					.on_click(cx.listener(move |s, _, _, cx| s.load_request(id, cx)))
					.child(if event.event_kind == "user_input_pending" {
						"Answer a question"
					} else {
						"Review requested access"
					})
					.smooth(),
			);
		}

		panel
	}

	fn relation(
		&self,
		label: &str,
		snapshot: &AgentSnapshotDto,
		id: &str,
		cx: &mut Context<Self>,
	) -> impl IntoElement {
		let selected = id.to_owned();
		let keyboard_id = selected.clone();

		gpui::div()
			.id(SharedString::from(format!("agent-relation-{label}-{id}")))
			.role(Role::Button)
			.tab_index(28)
			.cursor_pointer()
			.text_color(ui_theme::rgb(BLUE))
			.on_click(cx.listener(move |surface, _, _, cx| {
				surface.open_page(&selected, cx);
				cx.notify();
			}))
			.on_key_down(cx.listener(move |surface, event: &KeyDownEvent, _, cx| {
				if ["enter", "space"].contains(&event.keystroke.key.as_str()) {
					surface.open_page(&keyboard_id, cx);
					cx.notify();
				}
			}))
			.child(format!(
				"{label} → {}",
				snapshot
					.work_items
					.iter()
					.find(|w| w.id == id)
					.map(|w| self.work_label(w))
					.unwrap_or_else(|| id.into())
			))
	}

	fn render_preferences(&self, cx: &mut Context<Self>) -> impl IntoElement {
		let selected_work = self.selected.as_ref().and_then(|selected| {
			self.snapshot.as_ref()?.work_items.iter().find(|work| &work.id == selected)
		});
		gpui::div()
			.w_full()
			.flex()
			.flex_col()
			.gap(gpui::px(6.0))
			.px(gpui::px(0.0))
			.py(gpui::px(0.0))
			.child(
				gpui::div()
					.id("agent-advanced-preferences")
					.role(Role::Button)
					.aria_label("New agent defaults")
					.aria_expanded(self.workspace.setup_expanded)
					.tab_index(0)
					.h(gpui::px(32.0))
					.flex()
					.items_center()
					.cursor_pointer()
					.rounded(gpui::px(6.0))
					.hover(|s| s.bg(ui_theme::rgba(HOVER_FILL)))
					.on_click(cx.listener(|s, _, _, cx| {
						s.workspace.setup_expanded = !s.workspace.setup_expanded;

						cx.notify();
					}))
					.on_key_down(cx.listener(|s, event: &KeyDownEvent, _, cx| {
						if ["enter", "space"].contains(&event.keystroke.key.as_str()) {
							s.workspace.setup_expanded = !s.workspace.setup_expanded;

							cx.notify();
						}
					}))
					.w_full()
					.justify_between()
					.child("New agent defaults")
					.child(workspace_symbols::icon(Symbol::ChevronDown))
					.smooth(),
			)
			.children(match self.current_model_catalog(cx) {
				Some(decodex_protocol::AgentCapabilitiesResult::Available {
					memory_enabled: Some(enabled),
					..
				}) => Some(
					gpui::div()
						.h(gpui::px(26.))
						.flex()
						.items_center()
						.justify_between()
						.child(muted("Codex memory"))
						.child(muted(if *enabled { "On" } else { "Off" })),
				),
				_ => None,
			})
			.child(ui_motion::disclosure(
				"agent-advanced-motion",
				self.workspace.setup_expanded,
				self.render_setup_controls(cx),
			))
			.when_some(self.selected.as_ref(), |panel, work| {
				panel
					.child(ui_theme::menu_separator())
					.child(self.resources_panel(work, cx))
					.child(self.integrations_panel(work, cx))
					.child(self.voice_settings_panel(work, cx))
					.child(self.search_settings_panel(work, cx))
					.child(self.context_settings_panel(work, cx))
					.child(ui_theme::menu_separator())
					.child(self.memory_summary_panel(work, cx))
					.child(self.attached_branches_panel(work, cx))
					.child(self.transcript_panel(cx))
					.child(ui_theme::menu_separator())
					.child(self.agent_usage_panel(work, cx))
					.child(ui_theme::menu_separator())
					.child(self.read_state_panel(cx))
					.child(self.native_goal_panel(cx))
					.when_some(selected_work, |panel, item| {
						panel.child(
							gpui::div()
								.flex()
								.flex_col()
								.gap_2()
								.child(self.model_settings_panel(item, cx))
								.child(self.live_reviewer_panel(item, cx))
								.child(self.task_models_panel(item, cx))
								.child(self.hook_settings_panel(item, cx)),
						)
					})
			})
	}

	fn render_setup_controls(&self, cx: &mut Context<Self>) -> impl IntoElement {
		let account = self
			.accounts
			.iter()
			.find(|(id, _)| id == self.account.read(cx).content())
			.map_or("Automatic routing", |(_, label)| label.as_str());

		gpui::div()
			.flex()
			.flex_col()
			.gap_2()
			.child(
				gpui::div()
					.flex()
					.items_center()
					.gap_2()
					.child(gpui::div().w(gpui::px(72.)).child(muted("Directory")))
					.child(gpui::div().flex_1().min_w_0().child(self.cwd.clone())),
			)
			.child(self.workspace_action(
				"agent-default-account".into(),
				format!("Account: {account}"),
				|s, cx| s.cycle_account(cx),
				cx,
			))
	}
}

impl AgentSurface {
	fn render_workspace_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
		frame_trace::surface_render("workspace");
		self.receive_local_history(cx);

		let old_focus = self.conversation_composer().focus_handle(cx);

		self.sync_question_editor(cx);

		let focus = self.conversation_composer().focus_handle(cx);

		if old_focus != focus && old_focus.is_focused(window) {
			window.focus(&focus, cx);
		}

		self.observe_recap_focus(window, cx);
		self.observe_navigation_pins(window, cx);

		self.render_workspace(window, cx)
	}
}

impl Render for AgentSurface {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		self.start_navigation_clock(cx);
		gpui::div()
			.relative()
			.size_full()
			.child(self.presentations.workspace.clone())
			.child(self.render_global_commands(window, cx))
	}
}

struct ResourceForm {
	feedback: String,
	title: Entity<ComposerInput>,
	url: Entity<ComposerInput>,
}
impl ResourceForm {
	fn new(cx: &mut Context<AgentSurface>) -> Self {
		Self {
			feedback: String::new(),
			title: resource_field("Link title", "Resource title", cx),
			url: resource_field("https://…", "Resource URL", cx),
		}
	}
}

#[cfg(all(target_os = "macos", not(test)))]
#[derive(Default)]
struct NativeControls {
	composer: native_composer::NativeComposer,
	menu: native_menu::NativeMenu,
}

struct SurfacePresentations {
	workspace: Entity<crate::ui_frame::Presentation<AgentSurface>>,
	transcript: Entity<crate::ui_frame::Presentation<AgentSurface>>,
	sidebar: Entity<crate::ui_frame::Presentation<AgentSurface>>,
	graph: Entity<crate::ui_frame::Presentation<AgentSurface>>,
	graph_actors: Entity<crate::ui_frame::Presentation<AgentSurface>>,
	graph_foreground: Entity<crate::ui_frame::Presentation<AgentSurface>>,
	activity: Entity<crate::ui_frame::Presentation<AgentSurface>>,
}
impl SurfacePresentations {
	fn new(cx: &mut Context<AgentSurface>) -> Self {
		let owner = cx.entity();
		let workspace_presentation =
			crate::ui_frame::Presentation::new(&owner, AgentSurface::render_workspace_view, cx);
		let transcript_presentation =
			crate::ui_frame::Presentation::new(&owner, AgentSurface::render_transcript_view, cx);
		let sidebar_presentation = crate::ui_frame::Presentation::new(
			&owner,
			|s, window, cx| {
				frame_trace::surface_render("sidebar");

				s.workspace_sidebar(window, cx)
			},
			cx,
		);
		let graph_presentation = crate::ui_frame::Presentation::new(
			&owner,
			|s, _, cx| {
				frame_trace::surface_render("graph");

				s.prepare_graph_layers();

				s.handoff_canvas(cx)
			},
			cx,
		);
		let graph_actors_presentation =
			crate::ui_frame::Presentation::new(&owner, |s, _, _| s.render_graph_actors(), cx);
		let graph_foreground_presentation = crate::ui_frame::Presentation::new(
			&owner,
			|s, _, cx| s.render_graph_foreground(cx),
			cx,
		);
		let activity_presentation = crate::ui_frame::Presentation::new(
			&owner,
			|s, _, cx| {
				frame_trace::surface_render("activity");

				s.agent_tree(cx)
			},
			cx,
		);

		Self {
			workspace: workspace_presentation,
			transcript: transcript_presentation,
			sidebar: sidebar_presentation,
			graph: graph_presentation,
			graph_actors: graph_actors_presentation,
			graph_foreground: graph_foreground_presentation,
			activity: activity_presentation,
		}
	}
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Catalog {
	Archived,
	Codex,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CatalogEvent {
	Open(Catalog),
	Close,
	OpenSettings(crate::shell::Destination),
	OpenAgentSettings,
	OpenAssistantChat,
}
impl gpui::EventEmitter<CatalogEvent> for AgentSurface {}

struct OpenReport {
	path: std::path::PathBuf,
	content: Option<std::io::Result<std::sync::Arc<str>>>,
	scroll: gpui::ScrollHandle,
	_read: Task<()>,
}

pub(super) struct ReportOpened;
impl gpui::EventEmitter<ReportOpened> for AgentSurface {}

fn catalog_action(
	button: gpui::Stateful<gpui::Div>,
	cx: &Context<AgentSurface>,
	action: impl Fn(&mut AgentSurface, &mut Window, &mut Context<AgentSurface>) + 'static,
) -> AnyElement {
	let action = std::rc::Rc::new(action);
	let click = action.clone();
	button
		.on_click(cx.listener(move |s, event: &gpui::ClickEvent, window, cx| {
			cx.stop_propagation();
			// A double-click must not activate a new action in the same slot.
			if event.click_count() <= 1 {
				click(s, window, cx);
			}
		}))
		.on_key_down(cx.listener(move |s, key: &gpui::KeyDownEvent, window, cx| {
			if !key.is_held && ["enter", "space"].contains(&key.keystroke.key.as_str()) {
				cx.stop_propagation();
				action(s, window, cx);
			}
		}))
		.into_any_element()
}

impl AgentSurface {
	fn clear_catalog_search(
		&self,
		input: &Entity<ComposerInput>,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let input = input.clone();
		catalog_action(
			ui_theme::settings_button("catalog-clear-search", "Clear search"),
			cx,
			move |_, window, cx| {
				input.update(cx, |input, cx| input.clear(cx));
				window.focus(&input.focus_handle(cx), cx);
			},
		)
	}

	pub(crate) fn render_catalog(
		&mut self,
		catalog: Catalog,
		width: Pixels,
		cx: &mut Context<Self>,
	) -> AnyElement {
		match catalog {
			Catalog::Archived => self.render_archive_catalog(width, cx),
			Catalog::Codex => self.render_thread_registration(width, cx),
		}
	}

	pub(crate) fn close_catalog(&mut self, cx: &mut Context<Self>) {
		self.workspace.registration = None;
		self.clear_archive_selection();
		cx.notify();
	}
}

struct WorkspaceView {
	navigation: navigation_sidebar::State,
	attached: attached_branches::Panel,
	archives: archive::Catalog,
	registration: Option<thread_registration::Panel>,
	catalog_grouping: thread_registration::Grouping,
	portfolio_mode: bool,
	focused_work: bool,
	work_detail: Option<String>,
	work_evidence: Option<WorkPortfolio>,
	work_read_error: Option<String>,
	assistant_open: Option<assistant_settings::PendingSetup>,
	assistant_memory_action: Option<RagflowComponentAction>,
	private_detail_text: Option<(String, String)>,
	contribution_detail: Option<String>,
	guardian_open: bool,
	project_lead_picker: Option<String>,
	arrival: WorkspaceArrival,
	new_conversation: Option<String>,
	browsing: bool,
	automations_open: bool,
	workspace_filter: Option<String>,
	list_status: list_status::Filters,
	new_conversation_workspace: Option<String>,
	new_conversation_permissions: Option<PermissionMode>,
	folder_error: Option<String>,
	workspace_picker: Option<bool>,
	workspace_search: Option<Entity<ComposerInput>>,
	opening_work: Option<String>,
	composer_overlay_height: f32,
	pages: Vec<String>,
	preview_page: Option<String>,
	closing_pages: HashSet<String>,
	ending_side_chats: HashSet<String>,
	graph_visible: bool,
	graph_expanded: bool,
	chat_expanded: bool,
	dock_completed: bool,
	dock_record: Option<String>,
	page_views: std::collections::BTreeMap<String, PageView>,
	collaboration_open_pages: HashSet<String>,
	graph_scope: Option<String>,
	graph_selected: Option<String>,
	graph_zoom: f32,
	graph_display_zoom: f32,
	graph_pan: (f32, f32),
	graph_inset: (f32, f32),
	graph_fit_zoom: f32,
	graph_drag: Option<Point<Pixels>>,
	agent_tree_visible: bool,
	sidebar_visible: bool,
	sidebar_peek: bool,
	sidebar_forced_open: std::cell::Cell<bool>,
	sidebar_preview_presentation: std::cell::Cell<bool>,
	sidebar_hover_intent: ui_motion::HoverIntent<()>,
	sidebar_width: f32,
	sidebar_motion: RefCell<Option<Tween>>,
	right_slot_motion: RefCell<Option<Tween>>,
	sidebar_content_motion: RefCell<Option<Tween>>,
	right_content_motion: RefCell<Option<Tween>>,
	panel_frame: Cell<Option<workspace_size::PanelFrame>>,
	panel_floating_modes: Cell<[bool; 2]>,
	work_progress_expanded: bool,
	agent_panel_width: f32,
	graph_panel_height: f32,
	focused_panel: Option<workspace_size::Panel>,
	panel_drag: Option<(workspace_size::Panel, f32, f32)>,
	connection_details_expanded: bool,
	details_visible: bool,
	details_focus_requested: Cell<bool>,
	setup_expanded: bool,
}
impl Default for WorkspaceView {
	fn default() -> Self {
		Self {
			attached: Default::default(),
			navigation: Default::default(),
			archives: Default::default(),
			arrival: Default::default(),
			portfolio_mode: false,
			focused_work: false,
			registration: None,
			catalog_grouping: Default::default(),
			work_detail: None,
			work_evidence: None,
			work_read_error: None,
			assistant_open: None,
			assistant_memory_action: None,
			private_detail_text: None,
			contribution_detail: None,
			guardian_open: false,
			project_lead_picker: None,
			new_conversation: None,
			browsing: false,
			automations_open: false,
			workspace_filter: None,
			list_status: Default::default(),
			new_conversation_workspace: None,
			new_conversation_permissions: None,
			folder_error: None,
			workspace_picker: None,
			workspace_search: None,
			opening_work: None,
			composer_overlay_height: 0.,
			pages: vec![],
			preview_page: None,
			closing_pages: Default::default(),
			ending_side_chats: Default::default(),
			graph_visible: false,
			graph_expanded: false,
			chat_expanded: false,
			dock_completed: true,
			dock_record: None,
			page_views: Default::default(),
			collaboration_open_pages: Default::default(),
			graph_scope: None,
			graph_selected: None,
			graph_zoom: 0.85,
			graph_display_zoom: 0.85,
			graph_pan: (0.0, 0.0),
			graph_inset: (0.0, 0.0),
			graph_fit_zoom: 1.,
			graph_drag: None,
			agent_tree_visible: false,
			sidebar_visible: true,
			sidebar_peek: false,
			sidebar_forced_open: std::cell::Cell::new(false),
			sidebar_preview_presentation: std::cell::Cell::new(false),
			sidebar_hover_intent: Default::default(),
			sidebar_width: PanelDefaults::configured().sidebar.into(),
			sidebar_motion: Default::default(),
			right_slot_motion: Default::default(),
			sidebar_content_motion: Default::default(),
			right_content_motion: Default::default(),
			panel_frame: Default::default(),
			panel_floating_modes: Default::default(),
			work_progress_expanded: false,
			agent_panel_width: PanelDefaults::configured().sidebar.into(),
			graph_panel_height: f32::from(PanelDefaults::configured().dock).max(320.),
			focused_panel: None,
			panel_drag: None,
			connection_details_expanded: false,
			details_visible: false,
			details_focus_requested: Cell::new(false),
			setup_expanded: false,
		}
	}
}

#[derive(Default)]
struct TimelineView {
	native: Timeline,
	native_cache: std::collections::BTreeMap<(String, String), Timeline>,
	marks: std::collections::BTreeMap<HistoryKey, HistoryMark>,
	marks_work: Option<(String, bool)>,
	marks_revision: Option<(u64, u64)>,
	selected: Option<HistoryKey>,
	latest_follow_work: Option<String>,
	hover: Option<usize>,
	navigation: Option<HistoryNavigation>,
	wheel_scroll: Option<WheelScroll>,
	read_at: Option<std::time::Instant>,
	cache: std::collections::BTreeMap<String, AgentHistoryResult>,
	scroll: std::collections::BTreeMap<String, ScrollHandle>,
	voice_min_height: std::collections::BTreeMap<String, Rc<ReadingSpace>>,
	follow_paused: std::collections::BTreeSet<String>,
	expanded_progress: std::collections::BTreeSet<String>,
	expanded_records: std::collections::BTreeSet<String>,
	transcript_busy: bool,
	transcript_failed: bool,
	older_history: std::collections::BTreeMap<String, (Vec<AgentHistoryEntryDto>, Option<i64>)>,
	loading_older: bool,
	older_retry_after: Option<std::time::Instant>,
	older_scroll_anchor: Option<activity::HistoryScrollAnchor>,
}
impl TimelineView {
	fn scroll_for(&self, selected: Option<&str>) -> ScrollHandle {
		self.scroll.get(selected.unwrap_or_default()).cloned().unwrap_or_default()
	}
}

struct AgentInputs {
	model: Entity<ComposerInput>,
	cwd: Entity<ComposerInput>,
	composer: Entity<ComposerInput>,
}

#[derive(Clone)]
struct QueuedCommand {
	profile: ClientProfile,
	action: AgentActionDto,
	key: IdempotencyKey,
	pending: PendingCommand,
	runtime_source: Option<EntityId>,
}

#[derive(Clone)]
struct PendingCommand {
	key: Option<IdempotencyKey>,
	steer: Option<decodex_protocol::AgentSteerIdentity>,
	epoch: u64,
	execution_intent: Option<(String, u64)>,
	speed_fallback: Option<ServiceTier>,
	draft: Option<String>,
	owner: Option<String>,
	attachments: Option<Vec<AgentAttachmentDto>>,
	references: Option<Vec<AgentTaskReferenceDto>>,
}

#[derive(Clone)]
struct RequestReadSource {
	profile_epoch: u64,
	runtime_source: Option<EntityId>,
	event: AgentPendingEventDto,
}

pub(crate) fn grouped_count(value: u64) -> String {
	let digits = value.to_string();
	let mut label = String::with_capacity(digits.len() + digits.len() / 3);
	for (index, digit) in digits.chars().enumerate() {
		if index > 0 && (digits.len() - index).is_multiple_of(3) {
			label.push(',');
		}
		label.push(digit);
	}
	label
}

pub(crate) fn compact_tokens(value: u64) -> String {
	let (divisor, suffix) = if value >= 999_950_000 {
		(1_000_000_000.0, "B")
	} else if value >= 999_950 {
		(1_000_000.0, "M")
	} else if value >= 1_000 {
		(1_000.0, "K")
	} else {
		return value.to_string();
	};
	let text = format!("{:.1}", value as f64 / divisor);

	format!("{}{suffix}", text.trim_end_matches(".0"))
}

fn should_poll_snapshot(has_profile: bool, state: &LoadState) -> bool {
	has_profile && !matches!(state, LoadState::Idle | LoadState::Loading)
}

// This startup advisory describes the Codex environment, not a failed turn.
// Keep the original stored record, but present it once in the notification center.
fn startup_feature_warning(entry: &AgentHistoryEntryDto) -> bool {
	entry.kind == "execution_notice"
		&& entry.text.starts_with("Codex warning: Under-development features enabled:")
}

fn draft_for_message(
	action: &AgentActionDto,
	text: Option<&str>,
	owner: Option<&str>,
) -> Option<DesktopMessage> {
	if !matches!(
		action,
		AgentActionDto::Start(_)
			| AgentActionDto::StartConfigured { .. }
			| AgentActionDto::NewConversation { .. }
			| AgentActionDto::Send { .. }
			| AgentActionDto::SendConfigured { .. }
			| AgentActionDto::Steer { .. }
			| AgentActionDto::NativeAgentInput { .. }
	) {
		return None;
	}

	let text = text?;
	let owner = match action {
		AgentActionDto::NewConversation { work_id, .. } => Some(work_id.clone()),
		AgentActionDto::Start(start) | AgentActionDto::StartConfigured { start, .. } =>
			Some(start.root_id.clone()),
		AgentActionDto::Send { root_id, .. } | AgentActionDto::SendConfigured { root_id, .. } =>
			Some(root_id.clone()),
		AgentActionDto::Steer { work_id, .. }
		| AgentActionDto::NativeAgentInput { work_id, .. } => Some(work_id.clone()),
		_ => owner.and_then(|owner| EntityId::new(owner).ok()),
	};

	Some(DesktopMessage {
		action: action.clone(),
		owner,
		thread_id: None,
		text: text.into(),
		state: DesktopMessageState::Sending,
		error: None,
	})
}

fn unique_command() -> String {
	static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

	let time = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();

	format!(
		"gpui-agent-{}-{time}-{}",
		process::id(),
		NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
	)
}

fn offered_decisions(method: &str, request: &str) -> Vec<String> {
	if method != "item/commandExecution/requestApproval" {
		return vec![];
	}

	let Ok(value) = serde_json::from_str::<serde_json::Value>(request) else {
		return vec![];
	};

	if value.get("availableDecisions").is_none_or(serde_json::Value::is_null) {
		return vec!["accept".into(), "decline".into()];
	}

	value
		.get("availableDecisions")
		.and_then(|value| value.as_array())
		.into_iter()
		.flatten()
		.filter_map(|value| value.as_str())
		.filter(|value| ["accept", "acceptForSession", "decline", "cancel"].contains(value))
		.map(str::to_owned)
		.collect()
}

fn next_check_text(due: i64) -> String {
	let now = SystemTime::now()
		.duration_since(UNIX_EPOCH)
		.map(|time| time.as_micros() as i64)
		.unwrap_or(0);
	let seconds = due.saturating_sub(now) / 1_000_000;

	if seconds <= 0 {
		"Due now".into()
	} else if seconds < 60 {
		format!("In {seconds} seconds")
	} else if seconds < 3_600 {
		format!("In {} minutes", seconds / 60)
	} else if seconds < 86_400 {
		format!("In {} hours", seconds / 3_600)
	} else {
		format!("In {} days", seconds / 86_400)
	}
}

fn command_rejection_message(error: &CommandError) -> String {
	match error {
		CommandError::ExpectedRevisionMismatch { .. } => "State changed. Refresh and retry.".into(),
		CommandError::IdempotencyConflict =>
			"Request conflicts with an earlier operation. Refresh before retrying.".into(),
		CommandError::IdempotencyCapacityExceeded { .. } =>
			"Request limit reached. Restart Decodex before retrying.".into(),
		CommandError::ApplicationUnavailable { message } => message.as_str().into(),
		CommandError::ConversationUnavailable { .. } =>
			"Codex unavailable. Check Diagnostics.".into(),
		CommandError::AcceptanceUnknown =>
			"Acceptance unconfirmed. Check status before retrying.".into(),
		CommandError::ConversationRecoveryRequired { action } =>
			super::recovery_action_label(*action).into(),
		CommandError::SharedLoginReplacementRequired { .. } =>
			"Open Accounts to confirm the sign-in change.".into(),
		CommandError::AccountCommandRejected { rejection, .. } =>
			super::account_rejection_label(*rejection).into(),
	}
}

pub(crate) fn selectable_prose(key: String, text: String) -> AnyElement {
	SelectableText::plain(key, text).into_any_element()
}

fn muted(text: impl Into<SharedString>) -> impl IntoElement {
	gpui::div()
		.text_size(typography::text_size(CAPTION_SIZE))
		.text_color(ui_theme::rgb(TEXT_MUTED))
		.child(text.into())
}

fn auth_recovery_entry(entry: &AgentHistoryEntryDto) -> Div {
	let id = entry.id;

	gpui::div()
		.w_full()
		.flex()
		.flex_col()
		.gap_1()
		.debug_selector(move || format!("auth-recovery-receipt-{id}"))
		.child(muted("Recorded provider sign-in event"))
		.child(entry.text.clone())
}

fn history_entry(entry: &AgentHistoryEntryDto) -> Div {
	if entry.kind == "auth_recovery" {
		return auth_recovery_entry(entry);
	}

	history_entry_with_key(entry, &entry.id.to_string())
}

fn history_entry_with_key(entry: &AgentHistoryEntryDto, identity: &str) -> Div {
	history_entry_with_metrics(entry, identity, None)
}

fn history_entry_with_metrics(
	entry: &AgentHistoryEntryDto,
	identity: &str,
	metrics: Option<AnyElement>,
) -> Div {
	history_entry_presented(entry, identity, metrics, None, true, None, None)
}

fn speech_bubble(role: &str, text: &str, identity: &str, streamed: Option<AnyElement>) -> Div {
	history_entry_presented(
		&AgentHistoryEntryDto {
			native_source: None,
			turn_id: None,
			weather: Vec::new(),
			receipt: None,
			activity: None,
			usage: None,
			duration_ms: None,
			id: 0,
			kind: role.into(),
			text: text.into(),
			created_at_micros: 0,
		},
		identity,
		None,
		streamed,
		false,
		None,
		None,
	)
}

fn history_entry_presented(
	entry: &AgentHistoryEntryDto,
	identity: &str,
	metrics: Option<AnyElement>,
	streamed_body: Option<AnyElement>,
	show_metadata: bool,
	metadata: Option<FooterPresentation>,
	message_action: Option<AnyElement>,
) -> Div {
	const USER_MESSAGE_MAX_WIDTH: f32 = 520.;

	if matches!(entry.kind.as_str(), "partial_plan" | "partial_answer") {
		return gpui::div()
			.w_full()
			.py_2()
			.child(muted(if entry.kind == "partial_plan" {
				"Unfinished plan"
			} else {
				"Unfinished response"
			}))
			.child(markdown::render(&entry.text, &format!("partial-{}", entry.id)));
	}
	if entry.kind == "user"
		&& let Some(text) = history::handoff(&entry.text)
	{
		return gpui::div().w_full().child(VoiceBlock {
			action: None,
			presentation: None,
			viewport: None,
			key: identity.into(),
			title: "Voice conversation".into(),
			text,
		});
	}

	let user = matches!(entry.kind.as_str(), "user" | "instruction");
	let (input_action, footer_action) =
		if user { (message_action, None) } else { (None, message_action) };
	let visible_text = if entry.kind == "assistant" {
		markdown::response_text(&entry.text)
	} else {
		entry.text.clone()
	};
	if (user || entry.kind == "assistant") && !visible_text.is_empty() {
		crate::frame_trace::startup_once!("message-body-built");
	}

	if matches!(entry.kind.as_str(), "execution_notice" | "capacity_retry_pending" | "stopped") {
		return gpui::div()
			.w_full()
			.py_2()
			.text_size(typography::text_size(11.))
			.text_color(ui_theme::rgb(if entry.kind == "stopped" { TEXT_MUTED } else { WARNING }))
			.child(SelectableText {
				key: format!("notice-{identity}"),
				text: entry.text.clone(),
				highlights: vec![],
				links: vec![],
			});
	}

	gpui::div()
		.w_full()
		.min_w_0()
		.flex_none()
		.flex()
		.when(user, |row| {
			row.group(SharedString::from(format!("history-input-{identity}"))).child(
				gpui::div().flex_1().min_w_0().relative().children(input_action.map(|action| {
					// Use the existing empty space beside the bubble. Hidden controls
					// must not reserve a row or move the next response.
					gpui::div().absolute().right(gpui::px(4.)).top(gpui::px(5.)).child(action)
				})),
			)
		})
		.child(
			gpui::div()
				.min_w_0()
				.when(user, |bubble| {
					bubble
						.max_w(gpui::px(USER_MESSAGE_MAX_WIDTH))
						.px(gpui::px(USER_MESSAGE_INSET))
						.py(gpui::px(7.))
						.rounded(gpui::px(14.))
						.bg(ui_theme::rgba(MESSAGE_MATERIAL))
				})
				.when(!user, |body| body.w_full().pt(gpui::px(2.)))
				.when(entry.kind == "instruction", |body| body.child(muted("Task input")))
				.child(streamed_body.unwrap_or_else(|| {
					let key = format!("message-{identity}");
					if entry.kind == "user" {
						markdown::render_user_message(&visible_text, &key, None)
					} else {
						markdown::render(&visible_text, &key)
					}
				}))
				.children(
					entry
						.weather
						.iter()
						.enumerate()
						.map(|(i, forecast)| weather::render(forecast, &format!("{identity}-{i}"))),
				)
				// Native output keeps its footer mounted through live-to-saved
				// promotion. Paths without completion metadata must not create one.
				.when(!user && (show_metadata || metadata.is_some()), |body| {
					body.child(FinishedFooter {
						visible: show_metadata,
						presentation: metadata,
						child: show_metadata.then(|| {
							response_metrics::footer(entry, identity, metrics, footer_action)
						}),
					})
				})
				.when(user, |bubble| {
					gpui::div()
						.min_w_0()
						.flex_none()
						.max_w(gpui::relative(0.78))
						.flex()
						.child(bubble)
				}),
		)
}

fn reply_metrics(entry: &AgentHistoryEntryDto) -> impl IntoElement {
	ResponseMetrics {
		spend: entry.usage.as_ref().and_then(|u| u.details.as_ref()?.spend.clone()),
		key: format!("local-{}", entry.id),
		duration_ms: entry.duration_ms,
		status: None,
		usage: entry.usage.clone(),
		timing: None,
	}
}

fn resource_field(
	placeholder: &'static str,
	label: &'static str,
	cx: &mut Context<AgentSurface>,
) -> Entity<ComposerInput> {
	cx.new(|cx| ComposerInput::with_placeholder(40, placeholder, label, cx))
}

#[cfg(test)]
#[path = "agent_request_source_tests.rs"]
mod request_source_tests;
#[cfg(test)]
#[path = "agent_wire_test_support.rs"]
mod wire_test_support;
#[cfg(test)]
mod tests {
	use std::{
		cell::Cell,
		fs,
		os::unix::fs::{MetadataExt as _, PermissionsExt as _},
		rc::Rc,
	};

	use gpui::{AppContext as _, Focusable};

	use crate::{
		client_lifecycle::ConnectionView,
		shell::{
			self, Shell,
			agent_surface::{
				self, AgentActionDto, AgentCommandResponse, AgentDispatchStateDto,
				AgentHistoryResult, AgentRequestResult, AgentSnapshotDto, AgentSnapshotResult,
				AgentSurface, AgentWorkItemDto, AgentWorkStatusDto, ClientProfile,
				ConversationWorkingDirectory, EntityId, HistoryText, LoadState, PendingCommand,
				WireText, drafts::tests,
			},
		},
	};
	use decodex_protocol::AgentWorkKindDto;

	struct BubbleGeometry {
		text: String,
		bounds: std::rc::Rc<std::cell::RefCell<Vec<gpui::Bounds<gpui::Pixels>>>>,
	}
	impl gpui::Render for BubbleGeometry {
		fn render(
			&mut self,
			_: &mut gpui::Window,
			_: &mut gpui::Context<Self>,
		) -> impl gpui::IntoElement {
			let bounds = self.bounds.clone();

			super::history_entry(&decodex_protocol::AgentHistoryEntryDto {
				native_source: None,
				turn_id: None,
				weather: Vec::new(),
				receipt: None,
				activity: None,
				id: 1,
				kind: "user".into(),
				text: self.text.clone(),
				created_at_micros: 1,
				duration_ms: None,
				usage: None,
			})
			.on_children_prepainted(move |value, _, _| *bounds.borrow_mut() = value)
		}
	}

	#[gpui::test]
	fn snapshot_reordering_preserves_activity_until_a_native_thread_changes(
		cx: &mut gpui::TestAppContext,
	) {
		let surface = cx.new(AgentSurface::new);
		surface.update(cx, |s, cx| {
			s.visual_workspace_fixture(cx);
			let mut snapshot = s.snapshot.clone().unwrap();
			assert!(snapshot.work_items.len() > 1);
			let revision = s.activity_detail.revision;
			snapshot.work_items.reverse();
			s.apply_result(Ok(AgentSnapshotResult::Available(snapshot.clone())));
			assert_eq!(s.activity_detail.revision, revision);
			snapshot.work_items.reverse();
			snapshot.work_items[0].codex_thread_id = Some("replacement-thread".into());
			s.apply_result(Ok(AgentSnapshotResult::Available(snapshot)));
			assert_eq!(s.activity_detail.revision, revision + 1);
		});
	}

	#[gpui::test]
	fn startup_warnings_are_deduplicated_across_loaded_conversations(
		cx: &mut gpui::TestAppContext,
	) {
		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, cx| {
			s.visual_workspace_fixture(cx);

			let (_, history) = s.history.as_mut().unwrap();
			let AgentHistoryResult::Available { entries, .. } = history else {
				panic!("fixture");
			};
			let mut notice = entries[0].clone();

			notice.kind = "execution_notice".into();
			notice.text = "Codex warning: Under-development features enabled: chronicle.".into();

			assert!(agent_surface::startup_feature_warning(&notice));

			entries.extend([notice.clone(), notice]);
			s.timeline.cache.insert("other-agent".into(), history.clone());

			assert_eq!(
				s.operation_notices()
					.iter()
					.filter(|(title, _)| *title == "Experimental Codex features")
					.count(),
				1
			);

			s.history = None;

			assert_eq!(
				s.operation_notices()
					.iter()
					.filter(|(title, _)| *title == "Experimental Codex features")
					.count(),
				1
			);
		});
	}

	#[gpui::test]
	fn user_bubbles_stay_right_aligned_at_multiple_widths(cx: &mut gpui::TestAppContext) {
		for width in [360.0_f32, 640.0, 1_248.0] {
			for (text, limit) in [
				("1".to_string(), 48.0),
				("请检查布局，保持消息上下衔接。".repeat(60), (width * 0.78).min(520.0)),
			] {
				let bounds = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
				let measured = bounds.clone();
				let (_, visual) = cx.add_window_view(|_, _| BubbleGeometry { text, bounds });

				visual.simulate_resize(gpui::size(gpui::px(width), gpui::px(900.0)));
				visual.update(crate::ui_frame::draw_current_frame);

				let measured = measured.borrow();
				let bubble = measured.last().unwrap();

				assert!((f32::from(bubble.right()) - width).abs() < 2.0, "{bubble:?}");
				assert!(f32::from(bubble.size.width) <= limit + 2.0, "{bubble:?}");
			}
		}
	}

	#[test]
	fn token_counts_use_compact_units() {
		assert_eq!(super::compact_tokens(0), "0");
		assert_eq!(super::compact_tokens(999), "999");
		assert_eq!(super::compact_tokens(1_000), "1K");
		assert_eq!(super::compact_tokens(24_860), "24.9K");
		assert_eq!(super::compact_tokens(999_950), "1M");
		assert_eq!(super::compact_tokens(1_280_000), "1.3M");
		assert_eq!(super::compact_tokens(999_950_000), "1B");
		assert_eq!(super::compact_tokens(2_450_000_000), "2.5B");
	}

	#[gpui::test]
	fn context_is_hidden_without_reported_usage(cx: &mut gpui::TestAppContext) {
		let surface = cx.new(super::AgentSurface::new);

		surface.update(cx, |s, cx| {
			assert!(s.usage_line(cx).is_none());

			s.visual_workspace_fixture(cx);

			assert!(s.usage_line(cx).is_none());

			s.visual_workspace_page("markdown", cx);

			assert!(s.usage_line(cx).is_some());
		});
	}

	#[gpui::test]
	fn focus_message_preserves_draft_and_routes_typing_to_current_editor(
		cx: &mut gpui::TestAppContext,
	) {
		let (surface, visual) = cx.add_window_view(|_, cx| super::AgentSurface::new(cx));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);
			s.composer.update(cx, |input, cx| input.set_content("Keep this draft", cx));
		});
		visual.update(|window, cx| {
			surface.update(cx, |s, cx| s.focus_message(window, cx));
			window.draw(cx).clear(cx);
		});
		visual.simulate_keystrokes("cmd-right !");
		surface.update(visual, |s, cx| {
			assert_eq!(s.composer.read(cx).content(), "Keep this draft!");
			assert!(!s.sending);
		});
	}

	#[gpui::test]
	fn context_usage_stays_inside_the_composer_toolbar(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| super::AgentSurface::new(cx));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);
			s.visual_workspace_page("markdown", cx);
			cx.notify();
		});

		for width in [900., 1_400.] {
			visual.simulate_resize(gpui::size(gpui::px(width), gpui::px(1_000.)));
			visual.update(crate::ui_frame::draw_current_frame);

			let detail =
				visual.debug_bounds("composer-context-detail").expect("visible without hover");
			let composer = visual.debug_bounds("agent-composer").unwrap();

			assert!(detail.top() >= composer.top());
			assert!(detail.bottom() <= composer.bottom());
			assert!(
				detail.right() <= composer.right(),
				"width={width}, detail={detail:?}, composer={composer:?}"
			);
			assert!(detail.left() >= composer.left());

			let send = visual.debug_bounds("composer-send").unwrap();

			assert!(detail.right() <= send.left());
			assert!(detail.bottom() <= gpui::px(1_000.));
		}

		surface.update(visual, |s, cx| {
			s.history = None;

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("composer-context-detail").is_none());
	}

	#[test]
	fn snapshot_poll_waits_for_the_first_online_read_and_does_not_overlap_requests() {
		assert!(agent_surface::should_poll_snapshot(true, &LoadState::Unavailable));
		assert!(agent_surface::should_poll_snapshot(true, &LoadState::Stale));
		assert!(!agent_surface::should_poll_snapshot(true, &LoadState::Idle));
		assert!(!agent_surface::should_poll_snapshot(false, &LoadState::Unavailable));
		assert!(!agent_surface::should_poll_snapshot(true, &LoadState::Loading));
		assert!(agent_surface::should_poll_snapshot(true, &LoadState::Ready));
	}

	#[gpui::test]
	fn unchanged_snapshot_polls_do_not_invalidate_the_workspace(cx: &mut gpui::TestAppContext) {
		let surface = cx.new(|cx| {
			let mut s = AgentSurface::new(cx);

			s.visual_workspace_fixture(cx);

			s
		});
		let notifications = Rc::new(Cell::new(0));

		cx.update(|cx| {
			let notifications = notifications.clone();

			cx.observe(&surface, move |_, _| notifications.set(notifications.get() + 1)).detach();
		});

		for _ in 0..4 {
			surface.update(cx, |s, cx| {
				let snapshot = s.snapshot.clone().expect("fixture snapshot");

				s.status_before_refresh = Some(LoadState::Ready);
				s.state = LoadState::Loading;

				s.finish_snapshot_refresh(Ok(AgentSnapshotResult::Available(snapshot)), cx);
			});

			cx.run_until_parked();
		}

		assert_eq!(notifications.get(), 0, "identical background reads stay quiet");

		surface.update(cx, |s, cx| {
			let mut snapshot = s.snapshot.clone().expect("fixture snapshot");

			snapshot.work_items[0].title.push_str(" changed");
			s.finish_snapshot_refresh(Ok(AgentSnapshotResult::Available(snapshot)), cx);
		});

		cx.run_until_parked();

		assert_eq!(notifications.get(), 1, "changed work must still repaint");

		for _ in 0..3 {
			surface.update(cx, |s, cx| s.finish_snapshot_refresh(Err(()), cx));
			cx.run_until_parked();
		}

		assert_eq!(notifications.get(), 4, "failed reads must repaint invalidated panels");

		surface.update(cx, |s, cx| {
			let snapshot = s.snapshot.clone().expect("retained snapshot");

			s.finish_snapshot_refresh(Ok(AgentSnapshotResult::Available(snapshot)), cx);
		});

		cx.run_until_parked();

		assert_eq!(notifications.get(), 5, "recovery must repaint even with identical work");
	}

	#[gpui::test]
	fn startup_frame_paints_ready_local_history_and_rejects_a_retired_read(
		cx: &mut gpui::TestAppContext,
	) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));
		let pending = |owner: &str, question_scope, result| super::LocalHistoryRead {
			owner: owner.into(),
			question_scope,
			result,
			_wake: gpui::Task::ready(()),
		};
		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);
			let (owner, history) = s.history.take().unwrap();
			s.timeline.cache.clear();
			let (sender, receiver) = tokio::sync::oneshot::channel();
			sender.send(history).unwrap();
			s.history_task = Some(pending(&owner, s.question_notice_scope(&owner), receiver));
		});
		// The fixture has no foreground wake. This draw must consume the worker result.
		visual.update(crate::ui_frame::draw_current_frame);
		assert!(visual.debug_bounds("history-anchor-1").is_some());
		surface.update(visual, |s, cx| {
			assert!(matches!(&s.history, Some((id, AgentHistoryResult::Available { entries, .. })) if id == "agent" && !entries.is_empty()));
			assert!(s.history_task.is_none());
			s.history = None;
			for (id, scope) in [("retired", None), ("agent", Some("retired scope".into()))] {
				let (sender, receiver) = tokio::sync::oneshot::channel();
				sender.send(AgentHistoryResult::Unavailable).unwrap();
				s.history_task = Some(pending(id, scope, receiver));
				s.receive_local_history(cx);
				assert!(s.history.is_none());
				assert!(s.history_task.is_none());
			}
			let (sender, receiver) = tokio::sync::oneshot::channel();
			s.history_task = Some(pending("agent", None, receiver));
			s.mark_stale(cx);
			assert!(sender.send(AgentHistoryResult::Unavailable).is_err());
		});
	}

	#[gpui::test]
	fn startup_history_is_adopted_only_for_the_restored_local_page(cx: &mut gpui::TestAppContext) {
		let (_root, profile, _) = tests::profiles();
		let surface = cx.new(AgentSurface::new);
		surface.update(cx, |s, cx| {
			s.visual_workspace_fixture(cx);
			s.profile = Some(profile);
			let mut snapshot = s.snapshot.take().unwrap();
			let (id, history) = s.history.take().unwrap();
			let owner = super::initial_local_history_owner(&snapshot).unwrap();
			assert_eq!(owner.as_str(), id);
			let (reply, result) = tokio::sync::oneshot::channel();
			reply.send(history.clone()).unwrap();
			let read = super::HistoryRequest {
				owner: owner.clone(),
				result,
				worker: gpui::Task::ready(()),
			};
			s.finish_snapshot_read(
				Ok((AgentSnapshotResult::Available(snapshot.clone()), Some(read))),
				cx,
			);
			s.receive_local_history(cx);
			assert_eq!(s.history.as_ref(), Some(&(id.clone(), history)));
			assert!(s.startup_history.is_none());

			s.selected = Some("flow".into());
			s.timeline.read_at = None;
			let (reply, result) = tokio::sync::oneshot::channel();
			let read = super::HistoryRequest { owner, result, worker: gpui::Task::ready(()) };
			s.finish_snapshot_read(
				Ok((AgentSnapshotResult::Available(snapshot.clone()), Some(read))),
				cx,
			);
			assert!(reply.send(AgentHistoryResult::Unavailable).is_err());
			assert_eq!(s.history_requested_for.as_deref(), Some("flow"));

			snapshot.connection_initializing = true;
			assert!(super::initial_local_history_owner(&snapshot).is_none());
			snapshot.connection_initializing = false;
			snapshot.archived_work_ids.insert(id);
			assert!(super::initial_local_history_owner(&snapshot).is_none());
			snapshot.archived_work_ids.clear();
			let root =
				snapshot.work_items.iter_mut().find(|work| work.parent_goal_id.is_none()).unwrap();
			root.kind = AgentWorkKindDto::Task;
			root.codex_thread_id = Some("native-thread".into());
			assert!(super::initial_local_history_owner(&snapshot).is_none());
		});
	}

	#[gpui::test]
	fn startup_snapshot_uses_only_the_matching_read_and_applies_a_ready_result_inline(
		cx: &mut gpui::TestAppContext,
	) {
		let (_root, profile, other) = tests::profiles();
		let prepared = |read| {
			let (sender, receiver) = tokio::sync::oneshot::channel();
			assert!(sender.send((2, read)).is_ok());
			super::StartupSnapshot { profile: profile.clone(), receiver }
		};
		let ready = || gpui::Task::ready(Ok((AgentSnapshotResult::Unavailable, None)));
		assert!(prepared(ready()).take(1, Some(&profile)).is_none());
		assert!(prepared(ready()).take(2, Some(&other)).is_none());

		let (shell, visual) = cx.add_window_view(|window, cx| {
			Shell::new(window, cx, ConnectionView::Connecting { attempt: 1 })
				.with_agent_profile(Some(profile.clone()), cx)
		});
		let surface = shell.read_with(visual, |shell, _| shell.agent.clone());
		surface.update(visual, |s, _| {
			s.startup_snapshot = Some(prepared(ready()));
		});
		shell.update(visual, |shell, cx| {
			shell.apply_connection_views(
				[
					ConnectionView::Online { generation: 2, applied: None },
					ConnectionView::Online {
						generation: 2,
						applied: Some(decodex_protocol::Cursor(1)),
					},
				],
				cx,
			);
		});
		surface.update(visual, |s, cx| {
			assert_eq!(s.state, LoadState::Unavailable);
			assert!(s.startup_snapshot.is_none());
			assert!(s.task.is_none());

			let (reply, result) = tokio::sync::oneshot::channel();
			let pending = cx.background_executor().spawn(async move { result.await.unwrap() });
			s.startup_snapshot = Some(prepared(pending));
			s.refresh_online(2, cx);
			assert_eq!(s.state, LoadState::Loading);
			s.mark_stale(cx);
			let _ = reply.send(Ok((
				AgentSnapshotResult::CapacityExceeded {
					work_items: 4,
					dependencies: 1,
					pending_events: 0,
				},
				None,
			)));
		});
		visual.run_until_parked();
		surface.read_with(visual, |s, _| assert_eq!(s.state, LoadState::Unavailable));
	}

	#[gpui::test]
	fn startup_waits_for_transport_before_reading_and_keeps_one_loading_surface(
		cx: &mut gpui::TestAppContext,
	) {
		let (_root, profile, _) = tests::profiles();
		let initial = ConnectionView::Connecting { attempt: 1 };
		let (shell, visual) = cx.add_window_view(|window, cx| {
			Shell::new(window, cx, initial).with_agent_profile(Some(profile), cx)
		});
		let agent = shell.read_with(visual, |s, _| s.agent.clone());

		agent.update(visual, |s, cx| {
			s.composer.update(cx, |input, cx| input.set_content("Keep this draft", cx));
		});

		let (sender, mut views) = tokio::sync::mpsc::unbounded_channel();

		for view in [
			initial,
			ConnectionView::OfflineRetrying {
				next_attempt: 2,
				delay: std::time::Duration::from_millis(100),
			},
			ConnectionView::Connecting { attempt: 2 },
		] {
			sender.send(view).unwrap();

			visual.update(|_, cx| shell::publish_views(&shell.downgrade(), None, &mut views, cx));

			visual.executor().advance_clock(std::time::Duration::from_millis(750));
			visual.run_until_parked();
			visual.update(crate::ui_frame::draw_current_frame);

			assert!(visual.debug_bounds("loading-feedback-Opening workspace").is_some());
			assert!(visual.debug_bounds("connection-open-diagnostics").is_none());

			agent.read_with(visual, |s, cx| {
				assert_eq!(s.state, LoadState::Idle);
				assert!(s.task.is_none(), "do not race daemon startup with an Agent query");
				assert_eq!(s.composer.read(cx).content(), "Keep this draft");
			});
		}

		sender.send(ConnectionView::Online { generation: 1, applied: None }).unwrap();

		visual.update(|_, cx| shell::publish_views(&shell.downgrade(), None, &mut views, cx));

		agent.update(visual, |s, cx| {
			assert_eq!(s.state, LoadState::Loading);
			assert!(s.task.is_some(), "online starts the first Agent read immediately");

			// Replace the socket read with controlled native-startup observations.
			s.generation += 1;
			s.task = None;

			s.apply_refreshed_snapshot(
				Ok(AgentSnapshotResult::Available(AgentSnapshotDto {
					agents: Default::default(),
					assistant: Default::default(),
					guardian: Default::default(),
					portfolio: Default::default(),
					archived_work_ids: Default::default(),
					side_chat_sources: Default::default(),
					agent_slots: Default::default(),
					conversation_titles: Default::default(),
					assignment_previews: Default::default(),
					context_references: vec![],
					connection_initializing: true,
					runtime_source: None,
					projects: vec![],
					dependencies: vec![],
					work_items: vec![],
					pending_events: vec![],
				})),
				cx,
			);
			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("loading-feedback-Opening workspace").is_some());
		assert!(visual.debug_bounds("connection-open-diagnostics").is_none());

		agent.update(visual, |s, cx| {
			let mut ready = s.snapshot.clone().unwrap();

			ready.connection_initializing = false;

			s.apply_refreshed_snapshot(Ok(AgentSnapshotResult::Available(ready)), cx);

			assert_eq!(s.composer.read(cx).content(), "Keep this draft");

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("workspace-connecting").is_none());
		assert!(visual.debug_bounds("connection-open-diagnostics").is_none());
	}

	#[gpui::test]
	fn startup_quota_recovery_opens_accounts_without_revealing_unconfirmed_history(
		cx: &mut gpui::TestAppContext,
	) {
		use decodex_protocol::AgentAccountQuotaRecovery;

		let (shell, visual) =
			cx.add_window_view(|window, cx| Shell::new(window, cx, ConnectionView::Stopped));
		let surface = shell.read_with(visual, |s, _| s.agent.clone());
		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);
			s.snapshot.as_mut().unwrap().connection_initializing = true;
			s.composer.update(cx, |input, cx| input.set_content("Keep this draft", cx));
			s.apply_refreshed_snapshot(
				Ok(AgentSnapshotResult::AccountQuotaRecovery(
					AgentAccountQuotaRecovery::Unavailable,
				)),
				cx,
			);
			assert!(!s.command_connection_ready());
			assert!(agent_surface::should_poll_snapshot(true, &s.state));

			s.status_before_refresh = Some(s.state.clone());
			s.state = LoadState::Loading;
			s.apply_refreshed_snapshot(Err(()), cx);
			assert_eq!(s.composer.read(cx).content(), "Keep this draft");
			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);
		assert!(visual.debug_bounds("loading-feedback-Opening workspace").is_none());
		assert!(visual.debug_bounds("connection-open-diagnostics").is_none());
		assert!(visual.debug_bounds("workspace-transcript").is_none());
		assert!(visual.debug_bounds("work-dock").is_none());
		let accounts = visual.debug_bounds("connection-open-accounts").expect("Accounts action");

		visual.simulate_click(accounts.center(), Default::default());
		visual.run_until_parked();
		shell.read_with(visual, |s, _| {
			assert!(s.settings_open());
			assert_eq!(s.settings_selected, shell::Destination::Accounts);
		});
	}

	#[gpui::test]
	fn quota_recovery_preserves_verified_history_and_keeps_the_draft_read_only(
		cx: &mut gpui::TestAppContext,
	) {
		use decodex_protocol::AgentAccountQuotaRecovery;

		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));
		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);
			s.composer.update(cx, |input, cx| input.set_content("Keep this draft", cx));
			let confirmed = s.snapshot.clone().unwrap();
			s.apply_refreshed_snapshot(
				Ok(AgentSnapshotResult::AccountQuotaRecovery(AgentAccountQuotaRecovery::Exhausted)),
				cx,
			);
			assert!(!s.workspace_connecting());
			assert!(!s.command_connection_ready());
			assert_eq!(s.snapshot.as_ref(), Some(&confirmed));
			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);
		assert!(visual.debug_bounds("workspace-transcript").is_some());
		assert!(visual.debug_bounds("connection-open-accounts").is_some());
		assert!(visual.debug_bounds("composer-editor-area").is_none());

		surface.update(visual, |s, cx| {
			let confirmed = s.snapshot.clone().unwrap();
			s.apply_refreshed_snapshot(Ok(AgentSnapshotResult::Available(confirmed)), cx);
			assert!(s.command_connection_ready());
			assert_eq!(s.composer.read(cx).content(), "Keep this draft");
		});
	}

	#[gpui::test]
	fn a_terminal_startup_configuration_error_is_not_hidden_by_loading(
		cx: &mut gpui::TestAppContext,
	) {
		let (_, visual) = cx.add_window_view(|window, cx| {
			crate::shell::Shell::new(
				window,
				cx,
				crate::client_lifecycle::ConnectionView::Incompatible(
					crate::client_lifecycle::CompatibilityReason::Startup(
						decodex_protocol::ClientFailure::ConfigurationMissing,
					),
				),
			)
			.with_agent_profile(None, cx)
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("loading-feedback-Opening workspace").is_none());
		assert!(visual.debug_bounds("connection-open-diagnostics").is_some());

		for width in [360., 1_248., 1_800.] {
			visual.simulate_resize(gpui::size(gpui::px(width), gpui::px(840.)));
			visual.update(crate::ui_frame::draw_frame);

			let canvas = visual.debug_bounds("workspace-connecting").unwrap();
			let notice = visual.debug_bounds("conversation-unavailable").unwrap();
			let action = visual.debug_bounds("connection-open-diagnostics").unwrap();

			assert!((notice.center().x - canvas.center().x).abs() <= gpui::px(1.));
			assert!((notice.center().y - canvas.center().y).abs() <= gpui::px(1.));
			assert!(action.left() >= notice.left() && action.right() <= notice.right());
			assert!((action.center().y - notice.center().y).abs() <= gpui::px(1.));
			assert!(notice.left() >= canvas.left() && notice.right() <= canvas.right());
			assert!(notice.size.width <= gpui::px(440.));
		}
	}

	#[gpui::test]
	fn command_enter_submits_agent_composer_and_keeps_unaccepted_draft(
		cx: &mut gpui::TestAppContext,
	) {
		use gpui::EntityInputHandler as _;

		use crate::ui_feedback::Feedback;

		cx.update(crate::composer_input::bind_keys);

		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));
		let input = surface.update(visual, |surface, cx| {
			surface.apply_result(Ok(AgentSnapshotResult::Available(AgentSnapshotDto {
				agents: Default::default(),
				assistant: Default::default(),
				guardian: Default::default(),
				portfolio: Default::default(),
				archived_work_ids: Default::default(),
				side_chat_sources: Default::default(),
				agent_slots: Default::default(),
				conversation_titles: Default::default(),
				assignment_previews: Default::default(),
				context_references: vec![],
				connection_initializing: false,
				runtime_source: None,
				projects: vec![],
				work_items: vec![],
				dependencies: vec![],
				pending_events: vec![],
			})));
			surface.model.update(cx, |input, cx| input.set_content("fixture-model", cx));
			surface.cwd.update(cx, |input, cx| input.set_content("/Users/tester", cx));
			surface.seed_context(
				Some(ConversationWorkingDirectory::new("/Users/tester").unwrap()),
				vec![],
				cx,
			);
			surface
				.composer
				.update(cx, |input, cx| input.set_content("Please coordinate this goal", cx));

			surface.composer.clone()
		});

		visual.update(|window, cx| {
			window.focus(&input.focus_handle(cx), cx);
			window.draw(cx).clear(cx);
		});
		visual.simulate_keystrokes("cmd-enter");
		surface.update(visual, |surface, cx| {
			assert_eq!(surface.feedback.message, "Refresh account defaults before sending.");
			assert_eq!(surface.composer.read(cx).content(), "Please coordinate this goal");
			assert!(!surface.sending);

			surface.mark_model_intent(cx);
			surface.mark_effort_intent(cx);
			surface.mark_tier_intent();
		});
		visual.simulate_keystrokes("cmd-enter");
		surface.update(visual, |surface, cx| {
			assert_eq!(surface.feedback.message, "No service profile is configured.");
			assert_eq!(surface.composer.read(cx).content(), "Please coordinate this goal");
			assert!(!surface.sending);
			surface.feedback = Feedback::neutral("");
		});
		visual.update(|window, cx| {
			input.update(cx, |input, cx| {
				input.clear(cx);
				input.replace_and_mark_text_in_range(None, "nihao", Some(5..5), window, cx);
			})
		});
		visual.simulate_keystrokes("enter");
		surface.read_with(visual, |surface, _| assert!(surface.feedback.message.is_empty()));
		visual.update(|window, cx| {
			input.update(cx, |input, cx| {
				input.replace_text_in_range(None, "你好", window, cx);
			})
		});
		visual.simulate_keystrokes("shift-enter enter");
		surface.read_with(visual, |surface, cx| {
			assert_eq!(surface.feedback.message, "No service profile is configured.");
			assert_eq!(surface.composer.read(cx).content(), "你好\n");
		});
	}

	#[gpui::test]
	fn context_seed_preserves_user_edits_and_account_choice_uses_real_ids(
		cx: &mut gpui::TestAppContext,
	) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |surface, cx| {
			surface.cwd.update(cx, |input, cx| input.set_content("/Users/chosen", cx));
			surface.seed_context(
				Some(ConversationWorkingDirectory::new("/Users/default").unwrap()),
				vec![("exact-id".into(), "My account".into())],
				cx,
			);

			assert_eq!(surface.cwd.read(cx).content(), "/Users/chosen");
			assert_eq!(surface.model.read(cx).content(), "");

			surface.cycle_account(cx);

			assert_eq!(surface.account.read(cx).content(), "exact-id");

			surface.cycle_account(cx);

			assert!(surface.account.read(cx).content().is_empty());
			assert!(!surface.workspace.details_visible);
		});
	}

	#[test]
	fn approval_buttons_use_only_the_exact_command_request_choices() {
		assert_eq!(
			agent_surface::offered_decisions(
				"item/commandExecution/requestApproval",
				r#"{"availableDecisions":["decline","accept","acceptForSession",{"acceptWithExecpolicyAmendment":{}}]}"#
			),
			vec!["decline", "accept", "acceptForSession"]
		);
		assert_eq!(
			agent_surface::offered_decisions("item/commandExecution/requestApproval", "{}"),
			vec!["accept", "decline"]
		);
		assert!(
			agent_surface::offered_decisions(
				"item/permissions/requestApproval",
				r#"{"availableDecisions":["accept"]}"#
			)
			.is_empty()
		);
	}

	#[gpui::test]
	fn history_prefetch_fills_a_short_first_screen_without_user_scrolling(
		cx: &mut gpui::TestAppContext,
	) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		visual.simulate_resize(gpui::size(gpui::px(1_400.), gpui::px(1_400.)));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);

			s.workspace.graph_visible = false;

			if let Some((_, AgentHistoryResult::Available { entries, next_before, .. })) =
				&mut s.history
			{
				entries.clear();

				*next_before = Some(1);
			}
		});

		visual.update(crate::ui_frame::draw_current_frame);

		surface.update(visual, |s, _| {
			assert!(!s.timeline.follow_paused.contains("agent"));
			assert!(s.history_viewport_underfilled("agent"));
			assert!(s.history_prefetch_needed());

			s.timeline.loading_older = true;

			assert!(!s.history_prefetch_needed());

			s.timeline.loading_older = false;

			s.timeline.older_history.insert("agent".into(), (vec![], None));

			assert!(!s.history_prefetch_needed());
		});
	}

	#[gpui::test]
	fn history_prefetch_requires_reading_near_top_and_a_remaining_cursor(
		cx: &mut gpui::TestAppContext,
	) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		visual.simulate_resize(gpui::size(gpui::px(1_400.), gpui::px(320.)));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);

			s.workspace.graph_visible = false;

			if let Some((_, AgentHistoryResult::Available { next_before, .. })) = &mut s.history {
				*next_before = Some(1);
			}
		});

		visual.update(crate::ui_frame::draw_current_frame);

		surface.update(visual, |s, _| {
			s.timeline.scroll["agent"].set_offset(gpui::point(gpui::px(0.), gpui::px(-20.)));

			assert!(
				!s.history_prefetch_needed(),
				"startup and bottom-follow must not fetch all history"
			);

			s.timeline.follow_paused.insert("agent".into());

			assert!(s.history_prefetch_needed(), "prefetch before reaching the edge");

			s.timeline.loading_older = true;

			assert!(!s.history_prefetch_needed(), "only one request may be in flight");

			s.timeline.loading_older = false;

			s.timeline.older_history.insert("agent".into(), (vec![], None));

			assert!(!s.history_prefetch_needed(), "stop when history is exhausted");
		});
	}

	#[gpui::test]
	fn completed_dispatch_clears_waiting_feedback_without_observing_running(
		cx: &mut gpui::TestAppContext,
	) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);

			let mut snapshot = s.snapshot.clone().unwrap();

			snapshot.pending_events.clear();

			for work in &mut snapshot.work_items {
				work.dispatch_state = AgentDispatchStateDto::Idle;
				work.active_turn_id = None;
			}

			s.feedback = crate::ui_feedback::Feedback::neutral("Message saved. Waiting for agent…");

			s.apply_result(Ok(AgentSnapshotResult::Available(snapshot)));

			assert!(
				s.feedback.is_empty(),
				"a completed or failed fast turn must not leave a phantom queue"
			);
		});
	}

	#[gpui::test]
	fn pending_capacity_retry_has_an_actionable_cancel_button(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |surface, _| {
			surface.apply_result(Ok(AgentSnapshotResult::Available(AgentSnapshotDto {
				agents: Default::default(),
				assistant: Default::default(),
				guardian: Default::default(),
				portfolio: Default::default(),
				archived_work_ids: Default::default(),
				side_chat_sources: Default::default(),
				agent_slots: Default::default(),
				conversation_titles: Default::default(),
				assignment_previews: Default::default(),
				context_references: vec![],
				connection_initializing: false,
				runtime_source: None,
				projects: vec![],
				work_items: vec![AgentWorkItemDto {
					id: "root".into(),
					parent_goal_id: None,
					kind: AgentWorkKindDto::Goal,
					title: "Agent".into(),
					codex_thread_id: Some("thread".into()),
					active_turn_id: None,
					dispatch_state: AgentDispatchStateDto::Idle,
					status: AgentWorkStatusDto::Open,
					next_check_at_micros: None,
					created_at_micros: 1,
					updated_at_micros: 1,
				}],
				dependencies: vec![],
				pending_events: vec![],
			})));

			surface.history = Some((
				"root".into(),
				AgentHistoryResult::Available {
					questions: vec![],
					expired_question_ids: Vec::new(),
					missing_folder: None,
					questions_truncated: false,
					questions_recovering: false,
					misalignment: None,
					live: vec![],
					next_before: None,
					usage: None,
					entries: vec![decodex_protocol::AgentHistoryEntryDto {
						native_source: None,
						turn_id: None,
						weather: Vec::new(),
						receipt: None,
						activity: None,
						duration_ms: None,
						usage: None,
						id: 7,
						kind: "capacity_retry_pending".into(),
						text: "Model capacity retry 1/3 is pending.".into(),
						created_at_micros: 1,
					}],
					has_more: false,
				},
			));
		});

		visual.update(|window, cx| {
			window.resize(gpui::size(gpui::px(1_180.0), gpui::px(1_200.0)));
			window.draw(cx).clear(cx);
		});

		let bounds =
			visual.debug_bounds("capacity-retry-cancel").expect("visible cancellation control");

		visual.simulate_click(bounds.center(), gpui::Modifiers::default());
		surface.update(visual, |surface, _| {
			assert_eq!(surface.feedback.message, "No service profile is configured.");
			assert!(!surface.sending);
		});
	}

	#[gpui::test]
	fn selected_work_history_and_pending_request_render_together(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |surface, _| {
			surface.apply_result(Ok(AgentSnapshotResult::Available(AgentSnapshotDto {
				agents: Default::default(),
				assistant: Default::default(),
				guardian: Default::default(),
				portfolio: Default::default(),
				archived_work_ids: Default::default(),
				side_chat_sources: Default::default(),
				agent_slots: Default::default(),
				conversation_titles: Default::default(),
				assignment_previews: Default::default(),
				context_references: vec![],
				connection_initializing: false,
				runtime_source: None,
				projects: vec![],
				work_items: vec![AgentWorkItemDto {
					id: "root".into(),
					parent_goal_id: None,
					kind: AgentWorkKindDto::Goal,
					title: "Agent".into(),
					codex_thread_id: Some("thread-real".into()),
					active_turn_id: Some("turn-real".into()),
					dispatch_state: AgentDispatchStateDto::Running,
					status: AgentWorkStatusDto::UserDecision,
					next_check_at_micros: None,
					created_at_micros: 1,
					updated_at_micros: 1,
				}],
				dependencies: vec![],
				pending_events: vec![decodex_protocol::AgentPendingEventDto {
					id: 1,
					source_event_id: "request-source".into(),
					work_item_id: "root".into(),
					event_kind: "permission_pending".into(),
					created_at_micros: 1,
					delivery_claimed: false,
				}],
			})));

			surface.history = Some((
				"root".into(),
				AgentHistoryResult::Available {
					questions: vec![],
					expired_question_ids: Vec::new(),
					missing_folder: None,
					questions_truncated: false,
					questions_recovering: false,
					misalignment: None,
					usage: None,
					entries: vec![decodex_protocol::AgentHistoryEntryDto {
						native_source: None,
						turn_id: None,
						weather: Vec::new(),
						receipt: None,
						activity: None,
						usage: None,
						duration_ms: None,
						id: 1,
						kind: "assistant".into(),
						text: "Waiting for your decision".into(),
						created_at_micros: 1,
					}],
					has_more: false,
					next_before: None,
					live: vec![],
				},
			));
			surface.request = Some(AgentRequestResult::Available {
				work_id: "root".into(),
				event_id: 1,
				method: "item/commandExecution/requestApproval".into(),
				request_json: decodex_protocol::AgentRequestText::new(
					r#"{"command":"pwd","availableDecisions":["accept","decline"]}"#,
				)
				.unwrap(),
			});
		});

		visual.update(|window, cx| {
			window.resize(gpui::size(gpui::px(1_180.0), gpui::px(720.0)));
			window.draw(cx).clear(cx);
		});
	}

	#[gpui::test]
	fn offline_commands_preserve_editable_draft_and_attachments(cx: &mut gpui::TestAppContext) {
		let root = tempfile::tempdir_in("/tmp").unwrap();
		let path = root.path().canonicalize().unwrap();

		fs::create_dir(path.join("server")).unwrap();
		fs::set_permissions(path.join("server"), std::fs::Permissions::from_mode(0o700)).unwrap();

		let uid = fs::metadata(&path).unwrap().uid();
		let config = path.join("config.toml");

		fs::write(&config, format!("version = 1\nactive_profile = \"local\"\ncache = {{}}\n[profiles.local]\nkind = \"local\"\npolicy = \"same_uid\"\nservice_owner_uid = {uid}\nexpected_server_identity = \"018f0f9e-7b6e-4a31-8f4c-1d2e3f405162\"\n")).unwrap();
		fs::set_permissions(config, std::fs::Permissions::from_mode(0o600)).unwrap();

		let profile = ClientProfile::load(&path, None).unwrap();
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |s, cx| {
			s.profile = Some(profile);

			s.composer.update(cx, |input, cx| input.set_content("draft", cx));
			s.attachments.push(decodex_protocol::AgentAttachmentDto {
				path: ConversationWorkingDirectory::new("/tmp/draft.png").unwrap(),
				image: true,
				skill_name: None,
			});
			s.task_references.push(decodex_protocol::AgentTaskReferenceDto {
				work_id: EntityId::new("evidence").unwrap(),
				thread_id: WireText::new("thread").unwrap(),
				title: WireText::new("Evidence").unwrap(),
			});

			for state in [
				LoadState::Stale,
				LoadState::Unavailable,
				LoadState::Idle,
				LoadState::Capacity { work: 1, edges: 0, events: 0 },
			] {
				s.state = state;

				s.execute(
					AgentActionDto::Send {
						root_id: EntityId::new("root").unwrap(),
						text: HistoryText::new("draft").unwrap(),
					},
					Some("draft".into()),
					cx,
				);

				assert!(s.submission.command.is_none());
				assert!(!s.sending);
				assert!(s.feedback.contains("Connection unavailable"));
				assert_eq!(s.attachments.len(), 1);
				assert_eq!(s.task_references.len(), 1);
			}

			s.composer.update(cx, |input, cx| input.set_content("edited offline", cx));

			assert_eq!(s.composer.read(cx).content(), "edited offline");

			s.state = LoadState::Loading;
			s.status_before_refresh = Some(LoadState::Stale);

			assert!(!s.command_connection_ready());

			s.apply_result(Ok(AgentSnapshotResult::Available(AgentSnapshotDto {
				agents: Default::default(),
				assistant: Default::default(),
				guardian: Default::default(),
				portfolio: Default::default(),
				archived_work_ids: Default::default(),
				side_chat_sources: Default::default(),
				agent_slots: Default::default(),
				conversation_titles: Default::default(),
				assignment_previews: Default::default(),
				context_references: vec![],
				connection_initializing: false,
				runtime_source: None,
				projects: vec![],
				work_items: vec![],
				dependencies: vec![],
				pending_events: vec![],
			})));

			assert!(s.command_connection_ready());
			assert!(s.submission.command.is_none(), "fresh readback must not replay the draft");

			s.state = LoadState::Loading;
			s.status_before_refresh = None;

			assert!(s.command_connection_ready(), "normal polling must not disable sending");
		});
	}

	#[gpui::test]
	fn old_service_acceptance_cannot_clear_identical_new_draft(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |s, cx| {
			let file = decodex_protocol::AgentAttachmentDto {
				path: ConversationWorkingDirectory::new("/tmp/draft.png").unwrap(),
				image: true,
				skill_name: None,
			};
			let pending = PendingCommand {
				key: None,
				steer: None,
				execution_intent: None,
				speed_fallback: None,
				epoch: s.command_epoch,
				draft: Some("same draft".into()),
				owner: Some("root".into()),
				attachments: Some(vec![file.clone()]),
				references: None,
			};

			s.sending = true;

			s.composer.update(cx, |input, cx| input.set_content("same draft", cx));
			s.bind_profile(None, cx);

			assert!(s.uncertain);
			assert!(!s.sending);
			assert_eq!(s.composer.read(cx).content(), "same draft");

			s.composer_manager = Some("root".into());
			s.attachments = vec![file];
			s.sending = true;

			let feedback = s.feedback.clone();

			s.finish_command(
				pending,
				Ok(AgentCommandResponse::Accepted { work_id: EntityId::new("root").unwrap() }),
				cx,
			);

			assert!(s.sending, "old completion must not mutate current command state");
			assert!(s.uncertain);
			assert_eq!(s.feedback, feedback);
			assert_eq!(s.composer.read(cx).content(), "same draft");
			assert_eq!(s.attachments.len(), 1);
		});
	}

	#[gpui::test]
	fn durable_acceptance_clears_only_the_submitted_draft(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |surface, cx| {
			surface.composer.update(cx, |input, cx| input.set_content("edited while sending", cx));
			surface.apply_command_result(
				Ok(AgentCommandResponse::Accepted { work_id: EntityId::new("root").unwrap() }),
				Some("original"),
				cx,
			);

			assert_eq!(surface.composer.read(cx).content(), "edited while sending");

			surface.apply_command_result(
				Ok(AgentCommandResponse::Accepted { work_id: EntityId::new("root").unwrap() }),
				Some("edited while sending"),
				cx,
			);

			assert!(surface.composer.read(cx).content().is_empty());
		});
	}

	#[gpui::test]
	fn unknown_acceptance_preserves_draft_and_blocks_another_send(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |surface, cx| {
			surface.composer.update(cx, |input, cx| input.set_content("do work", cx));
			surface.apply_command_result(
				Ok(AgentCommandResponse::PotentiallyDispatched {
					failure: decodex_protocol::ClientFailure::ProtocolTimeout,
				}),
				Some("do work"),
				cx,
			);

			assert!(surface.uncertain);
			assert_eq!(surface.composer.read(cx).content(), "do work");

			surface.submit(cx);

			assert!(surface.submission.command.is_none());
			assert!(surface.feedback.contains("Delivery unconfirmed"));
		});
	}

	#[gpui::test]
	fn failed_refresh_retains_stale_snapshot_but_capacity_never_shows_partial_graph(
		cx: &mut gpui::TestAppContext,
	) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |surface, _| {
			surface.apply_result(Ok(AgentSnapshotResult::Available(AgentSnapshotDto {
				agents: Default::default(),
				assistant: Default::default(),
				guardian: Default::default(),
				portfolio: Default::default(),
				archived_work_ids: Default::default(),
				side_chat_sources: Default::default(),
				agent_slots: Default::default(),
				conversation_titles: Default::default(),
				assignment_previews: Default::default(),
				context_references: vec![],
				connection_initializing: false,
				runtime_source: None,
				projects: vec![],
				work_items: vec![],
				dependencies: vec![],
				pending_events: vec![],
			})));

			assert_eq!(surface.state, LoadState::Ready);

			surface.apply_result(Err(()));

			assert_eq!(surface.state, LoadState::Ready);
			assert!(surface.status_notice().is_none(), "one read failure is not a disconnect");

			surface.apply_result(Err(()));

			assert_eq!(surface.state, LoadState::Ready);

			surface.apply_result(Err(()));

			assert_eq!(surface.state, LoadState::Stale);
			assert_eq!(surface.status_notice().unwrap().0, "Updates paused");

			surface.status_before_refresh = Some(LoadState::Stale);
			surface.state = LoadState::Loading;

			let notice = surface.status_notice().unwrap();

			assert_eq!(notice.0, "Updates paused");
			assert!(!notice.2, "a running refresh must not offer another retry");

			surface.apply_result(Ok(AgentSnapshotResult::Available(
				surface.snapshot.clone().unwrap(),
			)));

			assert!(surface.status_notice().is_none(), "recovery clears the status");
			assert!(surface.snapshot.is_some());

			surface.apply_result(Ok(AgentSnapshotResult::CapacityExceeded {
				work_items: 101,
				dependencies: 0,
				pending_events: 0,
			}));

			assert!(surface.snapshot.is_none());
			assert!(matches!(
				surface.displayed_load_state(),
				LoadState::Capacity { work: 101, edges: 0, events: 0 }
			));
		});

		visual.update(|window, cx| {
			window.resize(gpui::size(gpui::px(1_180.0), gpui::px(720.0)));
			window.draw(cx).clear(cx);
		});
	}

	#[gpui::test]
	fn saved_service_events_do_not_create_current_alerts_or_cross_conversations(
		cx: &mut gpui::TestAppContext,
	) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |s, _| {
			s.selected = Some("agent".into());
			s.history = Some((
				"agent".into(),
				AgentHistoryResult::Available {
					questions: vec![],
					expired_question_ids: Vec::new(),
					missing_folder: None,
					questions_truncated: false,
					questions_recovering: false,
					misalignment: None,
					usage: None,
					entries: vec![decodex_protocol::AgentHistoryEntryDto {
						native_source: None,
						turn_id: None,
						weather: Vec::new(),
						receipt: None,
						activity: None,
						usage: None,
						duration_ms: None,
						id: 1,
						kind: "system".into(),
						text: "Recovered service event".into(),
						created_at_micros: 1,
					}],
					has_more: false,
					next_before: None,
					live: vec![],
				},
			));
			s.snapshot = Some(AgentSnapshotDto {
				agents: Default::default(),
				assistant: Default::default(),
				guardian: Default::default(),
				portfolio: Default::default(),
				archived_work_ids: Default::default(),
				side_chat_sources: Default::default(),
				agent_slots: Default::default(),
				conversation_titles: Default::default(),
				assignment_previews: Default::default(),
				context_references: vec![],
				connection_initializing: false,
				runtime_source: None,
				projects: vec![],
				work_items: vec![],
				dependencies: vec![],
				pending_events: vec![],
			});

			assert!(s.status_notice().is_none());

			s.snapshot.as_mut().unwrap().pending_events.push(
				decodex_protocol::AgentPendingEventDto {
					id: 2,
					source_event_id: "failure".into(),
					work_item_id: "agent".into(),
					event_kind: "recovery_needs_attention".into(),
					created_at_micros: 2,
					delivery_claimed: false,
				},
			);

			assert_eq!(s.status_notice().unwrap().0, "Work needs attention");

			s.snapshot.as_mut().unwrap().pending_events[0].event_kind =
				"thread_in_use_needs_attention".into();

			assert_eq!(s.status_notice().unwrap().0, "In use by another app");
			assert!(s.thread_in_use("agent"));
			assert!(!s.thread_in_use("another-agent"));

			s.selected = Some("another-agent".into());

			assert!(
				s.status_notice().is_none(),
				"another conversation's lock is not a current notice"
			);

			s.snapshot.as_mut().unwrap().pending_events[0].event_kind =
				"event_processing_failed".into();

			assert!(s.status_notice().is_none(), "another conversation's failure stays scoped");

			s.selected = Some("agent".into());
			s.snapshot.as_mut().unwrap().pending_events[0].event_kind =
				"thread_in_use_needs_attention".into();

			s.snapshot.as_mut().unwrap().pending_events.clear();

			assert!(!s.thread_in_use("agent"));
			assert!(s.status_notice().is_none());

			s.selected = Some("another-agent".into());
		});
	}

	#[gpui::test]
	fn unconfigured_refresh_has_explicit_unavailable_state(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |surface, cx| {
			surface.refresh(cx);

			assert_eq!(surface.state, LoadState::Unavailable);
			assert!(surface.snapshot.is_none());
			assert!(surface.task.is_none());
		});
	}
}
