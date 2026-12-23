//! Production GPUI window, navigation, focus, and lifecycle rendering boundary.
#[path = "agent_surface.rs"] pub(crate) mod agent_surface;
#[cfg(any(test, target_os = "macos"))]
#[path = "menubar_panel.rs"]
pub(crate) mod menubar_panel;
#[path = "workspace_symbols.rs"] pub(crate) mod workspace_symbols;

#[path = "shell_account_activity.rs"] mod account_activity;
#[path = "account_feedback.rs"] mod account_feedback;
#[path = "account_identity.rs"] mod account_identity;
#[path = "shell_diagnostics.rs"] mod diagnostics;
#[path = "shell_menubar_accounts.rs"] mod menubar_accounts;
#[cfg(all(target_os = "macos", not(test)))]
#[path = "shell_native_status.rs"]
mod native_status;
#[path = "native_titlebar.rs"] mod native_titlebar;
#[path = "shell_navigation.rs"] mod navigation;
#[path = "ordinary_drafts.rs"] mod ordinary_drafts;
#[path = "shell_overlay.rs"] mod overlay;
#[path = "quota_meter.rs"] mod quota_meter;
#[path = "shell_reset_cards.rs"] mod reset_cards;
#[path = "shell_status.rs"] mod status;

pub(crate) use self::{
	native_titlebar::Titlebar,
	status::{count_preference as notification_count_preference, question_notice_preference},
};
pub(crate) use crate::keyboard_shortcuts::{self as shortcuts, OpenSideChat};

use std::{
	array,
	cell::RefCell,
	collections::{HashMap, HashSet, hash_map::Entry},
	future::Future,
	iter,
	pin::{self, Pin},
	sync::{
		Arc,
		atomic::{AtomicBool, Ordering},
		mpsc::{self, Receiver},
	},
	time::Duration,
};

use gpui::{
	Animation, AnimationExt, AnyElement, AnyWindowHandle, App, AppContext as _, AsyncApp,
	BackgroundExecutor, BoxShadow, ClipboardItem, Context, CursorStyle, Div, Entity, FocusHandle,
	Focusable, FontWeight, Global, Hsla, KeyBinding, KeyDownEvent, MouseButton, Render, Rgba, Role,
	ScrollHandle, SharedString, Stateful, Subscription, Task, WeakEntity, Window,
	WindowControlArea,
	accesskit::Toggled,
	ease_in_out,
	prelude::{
		FluentBuilder, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
		Styled,
	},
};
use tokio::{
	runtime::Builder,
	sync::{mpsc::UnboundedReceiver, watch, watch::Sender},
	time,
};

#[cfg(test)]
use crate::client_lifecycle::{CompatibilityReason, QuarantineReason, QuarantineRecovery};
#[cfg(feature = "visual-capture")] use crate::history_pager::HistoryCursorObservation;
use crate::{
	account_login::AccountLoginController,
	account_profile::{AccountProfileController, AccountProfileLoadState, AccountProfileSnapshot},
	accounts::{
		self, AccountCommandState, AccountInputError, AccountsController, AccountsLoadState,
		AccountsSnapshot,
	},
	client_lifecycle::{ClientLifecycle, ConnectionView, LifecycleCancellation},
	component_runtime::{self, StartupSetup},
	composer_input::{self, ComposerEvent, ComposerInput, MAX_COMPOSER_BYTES, SubmitComposer},
	conversations::{
		ConversationCommandState, ConversationInputError, ConversationRefreshState, Conversations,
		ConversationsLoadState, ConversationsSnapshot, QueuedConversationSubmission,
	},
	desktop_settings::{DesktopSettingsController, DesktopSettingsSnapshot},
	frame_trace,
	health_query::{HealthLoadState, HealthQuery, HealthSnapshot},
	history_pager::{HistoryLoadState, HistoryPageSource, HistoryPager, HistorySnapshot},
	session_settings,
	settings_surface::{OpenReview, SettingsCategory, SettingsSurface},
	ui_feedback::{self, Feedback, Tone},
	ui_layout, ui_loading,
	ui_motion::{self, HoverHint as _, SmoothControl},
	ui_theme::{
		self, ACCENT, ACTION_GROUP_GAP, AGENT_SIDEBAR_MATERIAL, BLUE, CANVAS, CHROME_CONTROL_SIZE,
		COMPOSER_MATERIAL, CONTENT_MATERIAL, CONTROL_GROUP_HEIGHT, CONTROL_INSET, CONTROL_MARGIN,
		CONTROL_SELECTED_FILL, CONTROL_SELECTED_HOVER, ColorScheme, HEADING_SIZE, INFO,
		MAIN_WINDOW_MIN_HEIGHT, MAIN_WINDOW_MIN_WIDTH, MOTION_PANEL, PANEL_DIVIDER, PRESSED_FILL,
		SELECTED_BORDER, SELECTED_FILL, SETTINGS_GROUP_GAP, SETTINGS_HELP_SIZE, SETTINGS_INSET,
		SETTINGS_LABEL_SIZE, SETTINGS_WIDTH, SIDEBAR_MATERIAL, SURFACE_RAISED_MATERIAL, TEXT,
		TEXT_FAINT, typography, window_chrome,
	},
};
use account_activity::AccountActivity;
use account_identity::Emails;
use agent_surface::{AgentSurface, ReportOpened, StartupSnapshot, catalog_browser};
#[cfg(any(test, feature = "visual-capture"))] use decodex_protocol::AccountRoutingControlDto;
#[cfg(feature = "visual-capture")] use decodex_protocol::ConversationHistoryPage;
#[cfg(any(test, feature = "visual-capture"))] use decodex_protocol::Cursor;
use decodex_protocol::{
	AccountCommandRejectionDto, AccountDto, AccountLifecycleReadinessDto, AccountLoginInstallMode,
	AccountLoginMethod, AccountLoginStart, AccountLoginState, AccountLoginStatus,
	AccountObservedStateDto, AccountOperationKindDto, AccountOperationPhaseDto,
	AccountProfileResult, AccountQuotaStateDto, AccountQuotaWindowDto, AppServerCapability,
	ClientFailure, ClientProfile, ConversationNativeSettings, ConversationRecoveryAction,
	ConversationState, ConversationSummary, DeferredCodexAccountSwitchState, DesktopOrdinaryDraft,
	DoctorComponent, DoctorIssue, DoctorStatus, EntityId, EntityRevision, HistoryItemDto,
	HistoryItemKindDto, HistoryItemStatusDto, HistoryPayloadDto, HistoryTurnRole, IdempotencyKey,
	NativeProcessDiagnostics, Sha256Digest, WireText,
};
#[cfg(feature = "visual-capture")] use decodex_protocol::{ConversationTitle, ProviderThreadId};
use diagnostics::Diagnostics;
use menubar_accounts::MenuAccounts;
use overlay::WorkspaceOverlay;
use quota_meter::ResetFill;

gpui::actions!(
	decodex_shell,
	[
		/// Reload workspace reads without restarting execution.
		ReloadWorkspace,
		/// Close Settings or hide the workspace while keeping the menu bar available.
		CloseWindow,
		FocusNext,
		FocusPrevious,
		ActivateDestination,
		ActivateAgent,
		ActivateConversations,
		ActivateHealth,
		ActivateSettings,
		RefreshHealth,
		ToggleSidebar,
		ShrinkPanel,
		GrowPanel,
		ResetPanel,
		ShrinkPanels,
		GrowPanels,
		ResetPanels,
		ToggleInspector,
		ToggleGraph,
		ToggleContentFullscreen,
		DismissStatus,
		NavigateBack,
		NavigateForward,
		InterruptReply,
		AcceptSuggestion,
		NextMatch,
		PreviousMatch,
		CloseFind,
		MoveAccountUp,
		MoveAccountDown,
		FindConversation,
		OpenGlobalCommands,
		SelectPreviousConversation,
		SelectNextConversation,
		ActivateConversationRow,
	]
);

// Match the gap below floating controls to their inset from the window edge.
const WINDOW_CONTROLS_CLEARANCE: f32 = CONTROL_MARGIN * 2.0 + CONTROL_GROUP_HEIGHT;
// Reserve the system titlebar area, including AppKit's window-sharing indicator.
const NATIVE_WINDOW_CONTROLS_RESERVE: f32 = 74.;
const WORKBENCH_SESSION_SIDEBAR_WIDTH: f32 = 248.0;
const WORKBENCH_INSPECTOR_WIDTH: f32 = 344.0;
const LIFECYCLE_POLL: Duration = Duration::from_millis(40);
const HIDDEN_LIFECYCLE_POLL: Duration = Duration::from_millis(500);
const HEALTH_CORE_COMPONENTS: [DoctorComponent; 8] = [
	DoctorComponent::Configuration,
	DoctorComponent::ProductStore,
	DoctorComponent::Conversation,
	DoctorComponent::Protocol,
	DoctorComponent::ProtocolVersion,
	DoctorComponent::ServerIdentity,
	DoctorComponent::SharedCodexHome,
	DoctorComponent::CredentialVault,
];
const WB_CANVAS: u32 = CANVAS;
const WB_TEXT: u32 = TEXT;
const WB_TEXT_MUTED: u32 = crate::ui_theme::TEXT_MUTED;
const WB_TEXT_FAINT: u32 = TEXT_FAINT;
const WB_ACCENT: u32 = ACCENT;
const WB_BLUE: u32 = BLUE;
const WB_WARNING: u32 = crate::ui_theme::WARNING;
const SETTINGS_NAV_ROW_HEIGHT: f32 = 30.;
const SETTINGS_NAV_ROW_GAP: f32 = 3.;
const SETTINGS_SECTIONS: [(Destination, Option<SettingsCategory>, &str); 7] = [
	(Destination::Settings, Some(SettingsCategory::General), "General"),
	(Destination::Accounts, None, "Accounts"),
	(Destination::Settings, Some(SettingsCategory::Agents), "Agents"),
	(Destination::Settings, Some(SettingsCategory::Appearance), "Appearance"),
	(Destination::Settings, Some(SettingsCategory::Shortcuts), "Shortcuts"),
	(Destination::Settings, Some(SettingsCategory::Components), "Components"),
	(Destination::Health, None, "Diagnostics"),
];

/// One window-owned production shell. Connection ownership lives at application scope.
pub(crate) struct Shell {
	overlay: Option<WorkspaceOverlay>,
	overlay_focus: FocusHandle,
	overlay_parent: AnyWindowHandle,
	overlay_capture_focus: bool,
	overlay_return_focus: Option<(AnyWindowHandle, FocusHandle)>,
	ordinary_last: Option<DesktopOrdinaryDraft>,
	ordinary_owner: Option<EntityId>,
	ordinary_syncing: bool,
	reset_cards: reset_cards::ResetCardsPanel,
	menu_accounts: MenuAccounts,
	workspace_visible: bool,
	controller_poll_visible: Sender<bool>,
	settings_navigation: navigation::NavigationHistory,
	settings_selected: Destination,
	selected: Destination,
	inspector_tab: InspectorTab,
	left_sidebar_visible: bool,
	left_sidebar_mounted: bool,
	left_sidebar_motion_generation: u64,
	inspector_visible: bool,
	inspector_mounted: bool,
	inspector_motion_generation: u64,
	connection: ConnectionView,
	root_focus: FocusHandle,
	destination_focus: Vec<FocusHandle>,
	settings_focus: [FocusHandle; SETTINGS_SECTIONS.len()],
	refresh_focus: FocusHandle,
	composer: Entity<ComposerInput>,
	agent: Entity<AgentSurface>,
	settings: Entity<SettingsSurface>,
	account_login: Option<Arc<AccountLoginController>>,
	account_login_status: Option<AccountLoginStatus>,
	account_login_error: Option<SharedString>,
	account_login_target: Option<EntityId>,
	account_login_updates: Option<Receiver<Result<AccountLoginStatus, ClientFailure>>>,
	account_login_task: Option<Task<()>>,
	account_login_cancellation: Option<Arc<AtomicBool>>,
	opened_account_login_url: Option<String>,
	pending_account_logout: Option<(EntityId, EntityRevision, std::time::Instant)>,
	account_profile_controller: AccountProfileController,
	account_profile: AccountProfileSnapshot,
	expanded_accounts: HashSet<EntityId>,
	account_activity: HashMap<EntityId, AccountActivity>,
	account_emails: Emails,
	desktop_settings: DesktopSettingsController,
	desktop_settings_snapshot: DesktopSettingsSnapshot,
	accounts_controller: AccountsController,
	accounts: AccountsSnapshot,
	account_status: Option<SharedString>,
	account_status_target: Option<EntityId>,
	health_query: HealthQuery,
	health: HealthSnapshot,
	diagnostics: Diagnostics,
	conversations: Conversations,
	quick: ConversationsSnapshot,
	history_pager: Option<HistoryPager>,
	history: Option<HistorySnapshot>,
	opened_history: Option<EntityId>,
	deferred_provider_refresh: Option<EntityId>,
	last_provider_sync: Option<std::time::Instant>,
	creating_new: bool,
	pending_submission: Option<PendingComposerSubmission>,
	input_status: Option<SharedString>,
	titlebar: native_titlebar::Titlebar,
	performance: Entity<crate::ui_performance::PerformanceIsland>,
	navigation: navigation::NavigationHistory,
	status_open: bool,
	dismissed_notifications: RefCell<HashSet<(String, String)>>,
	#[cfg(all(target_os = "macos", not(test)))]
	native_status: native_status::NativeStatus,
}
impl Shell {
	pub(crate) fn debug_reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.overlay.is_none() && self.agent.update(cx, |surface, cx| surface.debug_reload(cx)) {
			let agent = self.agent.clone();

			window.on_next_frame(move |_, cx| agent.update(cx, |surface, cx| surface.refresh(cx)));
		}
	}

	pub(crate) fn drafts_ready_for_quit(&mut self, cx: &mut Context<Self>) -> bool {
		self.sync_ordinary_drafts(cx);

		self.agent.update(cx, |surface, cx| surface.drafts_ready_for_quit(cx))
	}

	pub(crate) fn flush_drafts_for_quit(&mut self, cx: &mut Context<Self>) -> Task<bool> {
		self.sync_ordinary_drafts(cx);

		self.agent.update(cx, |surface, cx| surface.flush_drafts_for_quit(cx))
	}

	#[cfg(test)]
	pub(crate) fn with_agent_profile(
		mut self,
		profile: Option<ClientProfile>,
		cx: &mut Context<Self>,
	) -> Self {
		self.bind_agent_profile(profile, cx);

		self
	}

	fn bind_agent_profile(&mut self, profile: Option<ClientProfile>, cx: &mut Context<Self>) {
		self.account_emails = Default::default();

		self.expanded_accounts.clear();
		self.account_activity.clear();

		self.reset_cards = Default::default();
		self.reset_cards.profile = profile.clone();

		let cwd = self.conversations.working_directory();
		let connection = self.connection;

		self.agent.update(cx, |surface, cx| {
			surface.bind_profile(profile, cx);
			surface.seed_context(cwd, vec![], cx);

			match connection {
				ConnectionView::Online { .. } => surface.refresh(cx),
				ConnectionView::Connecting { .. } | ConnectionView::OfflineRetrying { .. } => {},
				_ => surface.mark_stale(cx),
			}
		});
		self.reset_ordinary_draft_binding(cx);
	}

	fn create_agent(cx: &mut Context<Self>) -> Entity<AgentSurface> {
		let agent = cx.new(AgentSurface::new);

		cx.subscribe(&agent, |shell, _, event: &agent_surface::CatalogEvent, cx| match *event {
			agent_surface::CatalogEvent::Open(catalog) =>
				shell.show_overlay(WorkspaceOverlay::Catalog(catalog), cx),
			agent_surface::CatalogEvent::Close
				if matches!(shell.overlay, Some(WorkspaceOverlay::Catalog(_))) =>
				shell.close_overlay(cx),
			agent_surface::CatalogEvent::Close => {},
			agent_surface::CatalogEvent::OpenSettings(destination) =>
				shell.open_settings(destination, cx),
			agent_surface::CatalogEvent::OpenAgentSettings => {
				shell.settings.update(cx, SettingsSurface::open_assistant_speed);

				if shell.settings_open() {
					shell.select_settings_section(Destination::Settings, cx);
				}

				shell.open_settings(Destination::Settings, cx);
			},
			agent_surface::CatalogEvent::OpenAssistantChat => {
				shell.close_overlay(cx);
				shell.select_destination(Destination::Agent, cx);
				shell.agent.update(cx, AgentSurface::open_assistant);
			},
		})
		.detach();
		cx.subscribe(&agent, |shell, _, _: &ReportOpened, cx| {
			shell.show_overlay(WorkspaceOverlay::Report, cx);
		})
		.detach();

		agent
	}

	fn create_composer(cx: &mut Context<Self>) -> Entity<ComposerInput> {
		let composer = cx.new(|cx| ComposerInput::new(Destination::ALL.len() as isize + 1, cx));

		cx.subscribe(&composer, |shell, _, _: &ComposerEvent, cx| {
			shell.input_status = None;

			shell.sync_ordinary_drafts(cx);
			cx.notify();
		})
		.detach();

		composer
	}

	fn create_settings(
		settings_controller: DesktopSettingsController,
		agent: &Entity<AgentSurface>,
		cx: &mut Context<Self>,
	) -> Entity<SettingsSurface> {
		let settings = cx.new(|cx| SettingsSurface::new(settings_controller, cx));

		cx.subscribe(&settings, |shell, _, review: &OpenReview, cx| {
			shell.close_overlay(cx);
			shell.select_destination(Destination::Agent, cx);
			shell.agent.update(cx, |agent, cx| agent.open_portfolio_work(review.0.clone(), cx));
		})
		.detach();
		cx.observe(&settings, |shell, _, cx| {
			shell.set_account_views_active(shell.account_views_visible(), cx);
		})
		.detach();
		settings.update(cx, |settings, cx| {
			settings.bind_native_agent(agent.clone(), cx);
			settings.bind_agent(agent, cx);
		});

		settings
	}

	fn observe_startup(cx: &mut Context<Self>) {
		let preparation = component_runtime::shared(cx);
		let mut updates = preparation.subscribe();

		if !matches!(preparation.startup_setup(), StartupSetup::Ready) {
			cx.spawn(async move |shell, cx| {
				while updates.changed().await.is_ok() {
					let ready = updates.borrow_and_update().workspace_ready();

					if shell.update(cx, |_, cx| cx.notify()).is_err() || ready {
						break;
					}
				}
			})
			.detach();
		}
	}

	fn bind_workspace_actions(&self, root: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
		root.when(self.overlay.is_some(), |root| {
			root.on_action(cx.listener(|shell, _: &CloseWindow, _, cx| {
				shell.close_overlay(cx);
				cx.stop_propagation();
			}))
		})
		.on_action(cx.listener(Self::dismiss_workspace_status))
		.on_key_down(cx.listener(Self::interrupt_reply))
		.capture_key_down(cx.listener(|shell, event: &KeyDownEvent, _, cx| {
			if !event.is_held
				&& shortcuts::matches(&InterruptReply, &event.keystroke, cx)
				&& shell.dismiss_open_activity(cx)
			{
				cx.stop_propagation();
			}
		}))
		.on_action(
			cx.listener(|s, _: &NavigateBack, window, cx| s.navigate_history(false, window, cx)),
		)
		.on_action(
			cx.listener(|s, _: &NavigateForward, window, cx| s.navigate_history(true, window, cx)),
		)
		.on_action(cx.listener(Self::activate_health))
		.on_action(cx.listener(Self::activate_settings))
		.when(self.overlay.is_none(), |root| {
			root.key_context("Conversations")
				.child(navigation::mouse_navigation(
					cx.entity().downgrade(),
					Self::navigate_history,
				))
				.on_action(cx.listener(Self::activate_conversations))
				.on_action(cx.listener(Self::activate_agent))
				.on_action(cx.listener(Self::toggle_sidebar))
				.on_action(cx.listener(|s, _: &ShrinkPanel, window, cx| {
					if s.selected == Destination::Agent {
						s.agent.update(cx, |a, cx| a.resize_panel(-24.0, false, false, window, cx));
						cx.stop_propagation();
					}
				}))
				.on_action(cx.listener(|s, _: &GrowPanel, window, cx| {
					if s.selected == Destination::Agent {
						s.agent.update(cx, |a, cx| a.resize_panel(24.0, false, false, window, cx));
						cx.stop_propagation();
					}
				}))
				.on_action(cx.listener(|s, _: &ResetPanel, window, cx| {
					if s.selected == Destination::Agent {
						s.agent.update(cx, |a, cx| a.resize_panel(0.0, true, false, window, cx));
						cx.stop_propagation();
					}
				}))
				.on_action(cx.listener(|s, _: &ShrinkPanels, window, cx| {
					if s.selected == Destination::Agent {
						s.agent.update(cx, |a, cx| a.resize_panel(-24.0, false, true, window, cx));
						cx.stop_propagation();
					}
				}))
				.on_action(cx.listener(|s, _: &GrowPanels, window, cx| {
					if s.selected == Destination::Agent {
						s.agent.update(cx, |a, cx| a.resize_panel(24.0, false, true, window, cx));
						cx.stop_propagation();
					}
				}))
				.on_action(cx.listener(|s, _: &ResetPanels, window, cx| {
					if s.selected == Destination::Agent {
						s.agent.update(cx, |a, cx| a.resize_panel(0.0, true, true, window, cx));
						cx.stop_propagation();
					}
				}))
				.on_action(cx.listener(Self::toggle_inspector))
				.on_action(cx.listener(Self::toggle_graph))
				.on_action(cx.listener(Self::toggle_content_fullscreen))
				.on_action(cx.listener(Self::select_previous_conversation))
				.on_action(cx.listener(Self::select_next_conversation))
				.on_action(cx.listener(Self::submit_composer))
				.on_action(cx.listener(|s, _: &OpenSideChat, window, cx| {
					if s.selected == Destination::Agent {
						s.agent
							.update(cx, |agent, cx| agent.open_side_chat_from_keyboard(window, cx));
					}
				}))
				.on_action(cx.listener(|s, _: &FindConversation, window, cx| {
					if s.selected == Destination::Agent {
						s.agent.update(cx, |agent, cx| agent.open_conversation_find(window, cx));
					}
				}))
		})
	}

	pub(crate) fn new(
		window: &mut Window,
		cx: &mut Context<Self>,
		connection: ConnectionView,
	) -> Self {
		let workspace_visible = window.is_visible();
		let (controller_poll_visible, _) = watch::channel(workspace_visible);

		Self::observe_visibility(window, cx);

		let destination_focus = Destination::ALL
			.iter()
			.enumerate()
			.map(|(index, _)| cx.focus_handle().tab_index(index as isize).tab_stop(true))
			.collect::<Vec<_>>();
		let refresh_focus =
			cx.focus_handle().tab_index(Destination::ALL.len() as isize).tab_stop(true);
		let root_focus = cx.focus_handle();
		let composer = Self::create_composer(cx);
		let agent = Self::create_agent(cx);
		let titlebar = native_titlebar::Titlebar::default();
		let performance = cx.new(|cx| {
			crate::ui_performance::PerformanceIsland::new(cx).with_titlebar(titlebar.clone())
		});

		Self::observe_agent_activity(&agent, cx);

		let desktop_settings = DesktopSettingsController::production();
		let desktop_settings_snapshot = desktop_settings.snapshot();
		let account_profile_controller = AccountProfileController::production();
		let account_profile = account_profile_controller.snapshot();
		let settings = Self::create_settings(desktop_settings.clone(), &agent, cx);

		Self::observe_startup(cx);

		let accounts_controller = AccountsController::production();
		let accounts = accounts_controller.snapshot();
		let health_query = HealthQuery::production();
		let health = health_query.snapshot();
		let conversations = Conversations::production();

		conversations.activate();

		let quick = conversations.snapshot();

		window.focus(&root_focus, cx);
		Self {
			performance,
			workspace_visible,
			controller_poll_visible,
			settings_navigation: navigation::NavigationHistory::new(),
			settings_selected: Destination::Settings,
			selected: Destination::Agent,
			inspector_tab: InspectorTab::Context,
			left_sidebar_visible: true,
			left_sidebar_mounted: true,
			left_sidebar_motion_generation: 0,
			inspector_visible: true,
			inspector_mounted: true,
			inspector_motion_generation: 0,
			connection,
			root_focus,
			destination_focus,
			settings_focus: array::from_fn(|index| {
				cx.focus_handle().tab_index(index as isize).tab_stop(true)
			}),
			refresh_focus,
			composer,
			agent,
			settings,
			account_login: None,
			account_login_status: None,
			account_login_error: None,
			account_login_target: None,
			account_login_updates: None,
			account_login_task: None,
			account_login_cancellation: None,
			opened_account_login_url: None,
			pending_account_logout: None,
			reset_cards: reset_cards::ResetCardsPanel::default(),
			menu_accounts: Default::default(),
			overlay: None,
			overlay_parent: window.window_handle(),
			overlay_focus: cx.focus_handle(),
			overlay_capture_focus: false,
			overlay_return_focus: None,
			account_profile_controller,
			account_profile,
			expanded_accounts: Default::default(),
			account_activity: Default::default(),
			account_emails: Default::default(),
			desktop_settings,
			desktop_settings_snapshot,
			accounts_controller,
			accounts,
			account_status: None,
			account_status_target: None,
			health_query,
			health,
			diagnostics: Default::default(),
			conversations,
			quick,
			history_pager: None,
			history: None,
			opened_history: None,
			deferred_provider_refresh: None,
			last_provider_sync: None,
			creating_new: true,
			pending_submission: None,
			ordinary_last: None,
			ordinary_owner: None,
			ordinary_syncing: false,
			input_status: None,
			titlebar,
			navigation: navigation::NavigationHistory::new(),
			status_open: false,
			dismissed_notifications: Default::default(),
			#[cfg(all(target_os = "macos", not(test)))]
			native_status: Default::default(),
		}
	}

	fn observe_visibility(window: &mut Window, cx: &mut Context<Self>) {
		cx.observe_window_visibility(window, |shell, visibility, _, _| {
			shell.workspace_visible = visibility.is_visible();

			shell.update_controller_poll_visibility();
		})
		.detach();
	}

	fn observe_agent_activity(agent: &Entity<AgentSurface>, cx: &mut Context<Self>) {
		cx.observe(agent, |shell, _, cx| {
			let statistics = shell.agent.read(cx).work_statistics();

			shell.performance.update(cx, |island, cx| island.set_work(statistics, cx));
			shell.record_navigation(cx);
			shell.sync_ordinary_drafts(cx);
			cx.notify();
		})
		.detach();
	}

	pub(crate) fn was_launched_as_login_item(&self, cx: &App) -> bool {
		self.settings.read(cx).was_launched_as_login_item()
	}

	#[cfg(feature = "visual-capture")]
	#[allow(dead_code)]
	pub(crate) fn visual_workbench(window: &mut Window, cx: &mut Context<Self>) -> Self {
		let conversation_id = EntityId::new("10000000-0000-4000-8000-000000000001")
			.expect("visual conversation identity is bounded");
		let second_conversation_id = EntityId::new("10000000-0000-4000-8000-000000000002")
			.expect("visual conversation identity is bounded");
		let third_conversation_id = EntityId::new("10000000-0000-4000-8000-000000000003")
			.expect("visual conversation identity is bounded");
		let runtime_session_id = EntityId::new("20000000-0000-4000-8000-000000000001")
			.expect("visual runtime identity is bounded");
		let active_turn_id = EntityId::new("30000000-0000-4000-8000-000000000001")
			.expect("visual turn identity is bounded");
		let task = |conversation_id: EntityId,
		            title: &str,
		            runtime_id: &str,
		            state: ConversationState,
		            active_turn_id: Option<EntityId>,
		            revision: u64| {
			ConversationSummary::new(
				conversation_id,
				ConversationTitle::new(title).expect("visual title is valid"),
				Some(
					ProviderThreadId::new(format!("thread-{revision}"))
						.expect("visual thread is valid"),
				),
				EntityRevision(revision),
				1_786_000_000_000_000 + i64::try_from(revision).unwrap_or_default(),
				Some(EntityId::new(runtime_id).expect("visual runtime identity is bounded")),
				Some(EntityRevision(revision)),
				state,
				active_turn_id,
				None,
			)
			.expect("visual Conversation projection is valid")
		};
		let mut shell = Self::new(
			window,
			cx,
			ConnectionView::Online { generation: 7, applied: Some(Cursor(42)) },
		);

		shell.quick = ConversationsSnapshot {
			model_review_message: None,
			catalog: None,
			load: ConversationsLoadState::Ready,
			command: ConversationCommandState::Idle,
			command_conversation_id: None,
			submission_result_generation: 0,
			last_submission_accepted: false,
			refresh: ConversationRefreshState::Idle,
			tasks: vec![
				task(
					conversation_id.clone(),
					"Redesign the Codex Workbench",
					runtime_session_id.as_str(),
					ConversationState::Running,
					Some(active_turn_id),
					14,
				),
				task(
					second_conversation_id.clone(),
					"Harden conversation recovery",
					"20000000-0000-4000-8000-000000000002",
					ConversationState::Ready,
					None,
					8,
				),
				task(
					third_conversation_id.clone(),
					"Review account routing",
					"20000000-0000-4000-8000-000000000003",
					ConversationState::Ready,
					None,
					5,
				),
			],
			selected: Some(conversation_id.clone()),
			live_deltas: Vec::new(),
			can_submit: true,
			initial_defaults_ready: false,
			model_settings_ready: false,
			execution: decodex_protocol::ConversationExecutionSettings::new(
				decodex_protocol::ConversationModel::new("gpt-5.6-sol")
					.expect("visual model identifier is valid"),
				decodex_protocol::ConversationReasoningEffort::High,
				decodex_protocol::ServiceTier::standard(),
			),
		};

		shell.visual_accounts_and_health();
		shell.visual_history(conversation_id, runtime_session_id);

		shell
	}

	#[cfg(any(test, feature = "visual-capture"))]
	fn visual_accounts_and_health(&mut self) {
		let visual_account =
			|id: &str, alias: &str, used_five_hour: u8, used_seven_day: u8, revision: u64| {
				AccountDto {
					account_id: EntityId::new(id).expect("visual account identity is canonical"),
					alias: WireText::new(alias).expect("visual account alias is bounded"),
					enabled: true,
					account_revision: EntityRevision(revision),
					observed_state: AccountObservedStateDto::Available,
					lifecycle_readiness: AccountLifecycleReadinessDto::Ready,
					credential_binding: None,
					unsettled_operation: None,
					credits: None,
					five_hour_quota: AccountQuotaWindowDto {
						duration_minutes: 300,
						observed_at_unix_micros: Some(1_786_000_000_000_000),
						result: AccountQuotaStateDto::Current {
							used_percent: used_five_hour,
							resets_at_unix_micros: 1_786_018_000_000_000,
						},
					},
					seven_day_quota: AccountQuotaWindowDto {
						duration_minutes: 10_080,
						observed_at_unix_micros: Some(1_786_000_000_000_000),
						result: AccountQuotaStateDto::Current {
							used_percent: used_seven_day,
							resets_at_unix_micros: 1_786_604_800_000_000,
						},
					},
				}
			};
		let primary = visual_account("70000000-0000-4000-8000-000000000001", "Primary", 64, 28, 12);
		let mut reserve =
			visual_account("70000000-0000-4000-8000-000000000002", "Build reserve", 18, 9, 7);

		reserve.five_hour_quota.result = AccountQuotaStateDto::NotApplicable;

		let mut research =
			visual_account("70000000-0000-4000-8000-000000000003", "Research reserve", 91, 55, 4);

		research.observed_state = AccountObservedStateDto::AuthFailed;
		self.accounts = AccountsSnapshot {
			load: AccountsLoadState::Ready,
			command: AccountCommandState::Idle,
			accounts: vec![primary.clone(), reserve.clone(), research.clone()],
			routing: Some(AccountRoutingControlDto {
				revision: EntityRevision(6),
				mode: decodex_protocol::AccountSelectionModeDto::Balanced,
				order: vec![primary.account_id, reserve.account_id, research.account_id],
			}),
			rejection: None,
			replacement: None,
			can_manage: true,
			can_switch_codex: true,
			codex_switch_success_alias: None,
			confirmed_codex_account: None,
			pending_codex_switch: None,
			deferred_codex_switch: None,
			codex_switch_event: None,
		};

		self.seed_account_activity();
		self.reset_cards.seed_visual(&self.accounts.accounts);

		let health_checks = DoctorComponent::ALL
			.into_iter()
			.map(|component| {
				let check = decodex_protocol::DoctorCheck::new(component, DoctorStatus::Ready);

				if diagnostics::SIMULATIONS.contains(&component) {
					check.with_evidence(decodex_protocol::DoctorEvidence::Simulation)
				} else if component == DoctorComponent::PluginReadiness {
					check.with_evidence(decodex_protocol::DoctorEvidence::CodexPlugins {
						installed: 3,
						enabled: 2,
						partial: false,
						egm: decodex_protocol::EgmStatus::Enabled,
					})
				} else {
					check
				}
			})
			.collect();

		self.health = HealthSnapshot {
			load: HealthLoadState::Ready,
			report: Some(
				decodex_protocol::DoctorReport::new(
					decodex_protocol::ServerId::new("visual-health")
						.expect("visual health server identity is bounded"),
					decodex_protocol::CURRENT_VERSION,
					health_checks,
				)
				.expect("visual health report is complete"),
			),
			can_refresh: true,
		};
	}

	#[cfg(feature = "visual-capture")]
	fn visual_history(&mut self, conversation_id: EntityId, runtime_session_id: EntityId) {
		let item = |history_item_id: &str,
		            turn_id: &str,
		            role: &str,
		            kind: &str,
		            text: &str,
		            revision: u64| {
			serde_json::from_value(serde_json::json!({
				"history_item_id": history_item_id,
				"turn_id": turn_id,
				"runtime_session_id": runtime_session_id.as_str(),
				"turn_role": role,
				"possible_side_effects": "none",
				"kind": kind,
				"status": "completed",
				"payload": {"kind": "inline", "data": {"text": text}},
				"media_type": "text/plain",
				"metadata": {},
				"revision": revision
			}))
			.expect("visual history item is valid")
		};
		let page = ConversationHistoryPage {
			items: vec![
				item(
					"history-01",
					"turn-01",
					"user",
					"message",
					"The current interface still feels like a demo. Redesign it around the actual Codex workflow and keep the ontology context useful, not decorative.",
					1,
				),
				item(
					"history-02",
					"turn-01",
					"assistant",
					"message",
					"I’ll make the conversation the primary surface, keep work details in a secondary view, and bind the inspector to the current Work Item. The UI will not invent diff data that the app-server does not provide.",
					2,
				),
				item(
					"history-03",
					"turn-01",
					"tool",
					"tool_call",
					"Inspected Shell, Conversations, Agent, and HistoryPager ownership boundaries",
					3,
				),
				item(
					"history-04",
					"turn-01",
					"assistant",
					"message",
					"The first pass is now a compact Workbench: integrated title bar, horizontal sessions, dense transcript, floating composer, and a real Work Item inspector. Agent coordinates work and its dependencies.",
					4,
				),
				item(
					"history-05",
					"turn-02",
					"user",
					"message",
					"Keep the visual language quiet and professional. The information architecture should make coordinated work clear.",
					5,
				),
				item(
					"history-06",
					"turn-02",
					"tool",
					"tool_result",
					"GPUI check passed for the redesigned shell",
					6,
				),
				item(
					"history-07",
					"turn-02",
					"assistant",
					"message",
					"I’m tightening spacing and hierarchy against the reference now, then I’ll capture the same state for a direct visual comparison.",
					7,
				),
			],
			next_cursor: None,
		};

		self.history = Some(HistorySnapshot {
			conversation_id: Some(conversation_id.clone()),
			view_generation: 1,
			load: HistoryLoadState::Visible,
			visible: Some(page.into()),
			visible_source: Some(HistoryPageSource::FreshServer),
			next_cursor: None,
			cursor: HistoryCursorObservation::NoContinuationObserved,
			cache_diagnostic: None,
			retained_pages: 1,
			retained_items: 7,
			retained_bytes: 1_836,
			can_show_previous: false,
			can_show_next: false,
			can_retry: false,
			last_stale_cancellation: None,
		});
		self.opened_history = Some(conversation_id);
		self.creating_new = false;
	}

	#[cfg(feature = "visual-capture")]
	#[allow(
		dead_code,
		reason = "the production binary shares this feature with the dedicated visual-capture binary"
	)]
	pub(crate) fn visual_destination(
		destination: Destination,
		left_sidebar_visible: bool,
		inspector_visible: bool,
		window: &mut Window,
		cx: &mut Context<Self>,
	) -> Self {
		let mut shell = Self::visual_workbench(window, cx);

		if destination.is_settings() {
			shell.settings_selected = destination;

			shell.show_overlay(WorkspaceOverlay::Settings, cx);
		} else {
			shell.selected = destination;
		}
		if destination == Destination::Settings {
			#[cfg(feature = "visual-capture")]
			if let Ok(mode) = std::env::var("DECODEX_VISUAL_NATIVE_DEFAULTS") {
				shell.agent.update(cx, |surface, cx| {
					surface.visual_workspace_fixture(cx);
					surface.visual_context_settings(mode == "expanded", cx);
				});
			}

			shell.settings.update(cx, |settings, _| {
				settings.category =
					match std::env::var("DECODEX_VISUAL_SETTINGS_CATEGORY").as_deref() {
						Ok("shortcuts") => SettingsCategory::Shortcuts,
						Ok("appearance") => SettingsCategory::Appearance,
						Ok("agents") => SettingsCategory::Agents,
						Ok("components") => SettingsCategory::Components,
						_ => SettingsCategory::General,
					};
			});

			if let Ok(state) = std::env::var("DECODEX_VISUAL_RAGFLOW") {
				shell.agent.update(cx, |surface, cx| {
					if ["saved", "confirm"].contains(&state.as_str()) {
						surface.visual_ragflow_saved(cx);
					} else {
						surface.visual_ragflow_settings(cx);
					}
					if state == "confirm" {
						surface.ragflow_component_action(
							agent_surface::RagflowComponentAction::RequestReset,
							cx,
						);
					}
				});
				shell.settings.update(cx, |settings, _| settings.visual_ragflow_settings());
			}

			if std::env::var_os("DECODEX_VISUAL_MANAGED_COMPONENTS").is_some() {
				shell.settings.update(cx, |settings, _| settings.visual_managed_components());
			}
		}
		if destination == Destination::Accounts
			&& std::env::var_os("DECODEX_VISUAL_ACCOUNTS_EXPANDED").is_some()
		{
			shell
				.expanded_accounts
				.extend(shell.accounts.accounts.iter().take(2).map(|a| a.account_id.clone()));
		}
		if destination == Destination::Agent {
			shell.connection = ConnectionView::Stopped;
			shell.agent.update(cx, |surface, cx| {
				surface.visual_workspace_fixture(cx);

				if let Ok(page) = std::env::var("DECODEX_VISUAL_WORKSPACE_PAGE") {
					surface
						.visual_workspace_page(if page == "status" { "empty" } else { &page }, cx);

					if page == "status" {
						surface.mark_stale(cx);
					}
				}
			});
		}

		shell.status_open = std::env::var("DECODEX_VISUAL_WORKSPACE_PAGE")
			.is_ok_and(|page| page == "status")
			|| std::env::var_os("DECODEX_VISUAL_STATUS").is_some();
		shell.left_sidebar_visible = left_sidebar_visible;
		shell.left_sidebar_mounted = left_sidebar_visible;
		shell.inspector_visible = inspector_visible;
		shell.inspector_mounted = inspector_visible;

		shell
	}

	fn focus_next(&mut self, _: &FocusNext, window: &mut Window, cx: &mut Context<Self>) {
		window.focus_next(cx);
		cx.stop_propagation();
	}

	fn focus_previous(&mut self, _: &FocusPrevious, window: &mut Window, cx: &mut Context<Self>) {
		window.focus_prev(cx);
		cx.stop_propagation();
	}

	fn activate_destination(
		&mut self,
		_: &ActivateDestination,
		window: &mut Window,
		cx: &mut Context<Self>,
	) {
		if let Some(index) =
			self.destination_focus.iter().position(|handle| handle.is_focused(window))
		{
			self.select_destination(Destination::ALL[index], cx);
		}
	}

	fn select_destination(&mut self, destination: Destination, cx: &mut Context<Self>) {
		if destination.is_settings() {
			self.open_settings(destination, cx);

			return;
		}
		if self.selected == destination {
			return;
		}

		self.record_navigation(cx);

		if self.selected == Destination::Conversations {
			self.conversations.deactivate();
		}
		if self.selected == Destination::Agent {
			self.agent.update(cx, |surface, cx| {
				surface.cancel_automation_jump();
				surface.stop_voice(cx);
			});
		}

		self.selected = destination;

		if destination == Destination::Agent {
			let cwd = self.conversations.working_directory();
			let accounts = self
				.accounts
				.accounts
				.iter()
				.map(|account| {
					(account.account_id.as_str().to_owned(), account.alias.as_str().to_owned())
				})
				.collect();

			self.agent.update(cx, |surface, cx| surface.seed_context(cwd, accounts, cx));
			self.agent.update(cx, AgentSurface::refresh);
		}
		if destination == Destination::Conversations {
			self.conversations.activate();

			self.last_provider_sync = None;
		}

		self.health = self.health_query.snapshot();

		self.record_navigation(cx);
		cx.notify();
	}

	fn activate_agent(&mut self, _: &ActivateAgent, _: &mut Window, cx: &mut Context<Self>) {
		self.select_destination(Destination::Agent, cx);
	}

	fn activate_conversations(
		&mut self,
		_: &ActivateConversations,
		_: &mut Window,
		cx: &mut Context<Self>,
	) {
		self.select_destination(Destination::Conversations, cx);
		cx.stop_propagation();
	}

	fn activate_health(&mut self, _: &ActivateHealth, _: &mut Window, cx: &mut Context<Self>) {
		self.open_settings(Destination::Health, cx);
		cx.stop_propagation();
	}

	fn set_left_sidebar_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
		if self.left_sidebar_visible == visible {
			return;
		}

		self.left_sidebar_visible = visible;
		self.left_sidebar_mounted = true;
		self.left_sidebar_motion_generation = self.left_sidebar_motion_generation.wrapping_add(1);

		let generation = self.left_sidebar_motion_generation;

		if !visible {
			cx.spawn(async move |shell, cx| {
				cx.background_executor().timer(MOTION_PANEL + Duration::from_millis(24)).await;

				let _ = shell.update(cx, |shell, cx| {
					if !shell.left_sidebar_visible
						&& shell.left_sidebar_motion_generation == generation
					{
						shell.left_sidebar_mounted = false;

						cx.notify();
					}
				});
			})
			.detach();
		}

		cx.notify();
	}

	fn set_inspector_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
		if self.inspector_visible == visible {
			return;
		}

		self.inspector_visible = visible;
		self.inspector_mounted = true;
		self.inspector_motion_generation = self.inspector_motion_generation.wrapping_add(1);

		let generation = self.inspector_motion_generation;

		if !visible {
			cx.spawn(async move |shell, cx| {
				cx.background_executor().timer(MOTION_PANEL + Duration::from_millis(24)).await;

				let _ = shell.update(cx, |shell, cx| {
					if !shell.inspector_visible && shell.inspector_motion_generation == generation {
						shell.inspector_mounted = false;

						cx.notify();
					}
				});
			})
			.detach();
		}

		cx.notify();
	}

	fn toggle_sidebar(&mut self, _: &ToggleSidebar, window: &mut Window, cx: &mut Context<Self>) {
		if self.selected == Destination::Agent {
			self.agent.update(cx, |agent, cx| agent.toggle_workspace_sidebar(window, cx));
		}
		if self.selected != Destination::Agent {
			self.set_left_sidebar_visible(!self.left_sidebar_visible, cx);
		}

		cx.stop_propagation();
	}

	fn toggle_inspector(
		&mut self,
		_: &ToggleInspector,
		window: &mut Window,
		cx: &mut Context<Self>,
	) {
		if self.selected == Destination::Agent {
			self.agent.update(cx, |agent, cx| agent.toggle_agent_tree(window, cx));
		}
		if self.selected == Destination::Conversations {
			self.set_inspector_visible(!self.inspector_visible, cx);
		}

		cx.stop_propagation();
	}

	fn interrupt_reply(
		&mut self,
		event: &KeyDownEvent,
		window: &mut Window,
		cx: &mut Context<Self>,
	) {
		if !shortcuts::matches(&InterruptReply, &event.keystroke, cx) || event.is_held {
			return;
		}
		if self.overlay.is_some() {
			self.escape_overlay(cx);
			cx.stop_propagation();

			return;
		}
		if self.selected == Destination::Agent {
			if self.agent.read(cx).automations_visible() {
				self.agent.update(cx, AgentSurface::dismiss_automation_detail);
				cx.stop_propagation();

				return;
			}
			if self.agent.update(cx, |agent, cx| agent.dismiss_workspace_overlays(window, cx)) {
				cx.stop_propagation();

				return;
			}
			if self.status_open {
				self.status_open = false;

				cx.notify();

				return;
			}

			self.agent.update(cx, AgentSurface::escape_interrupt);
			cx.stop_propagation();
		}
	}

	fn dismiss_open_activity(&mut self, cx: &mut Context<Self>) -> bool {
		self.overlay.is_none()
			&& self.performance.update(cx, crate::ui_performance::PerformanceIsland::dismiss_open)
	}

	fn toggle_content_fullscreen(
		&mut self,
		_: &ToggleContentFullscreen,
		window: &mut Window,
		cx: &mut Context<Self>,
	) {
		if self.selected == Destination::Agent {
			self.agent.update(cx, AgentSurface::toggle_focused_content);
			window.focus(&self.root_focus, cx);
		}

		cx.stop_propagation();
	}

	fn toggle_graph(&mut self, _: &ToggleGraph, window: &mut Window, cx: &mut Context<Self>) {
		if self.selected == Destination::Agent {
			self.agent.update(cx, AgentSurface::toggle_workspace_graph);
			window.focus(&self.root_focus, cx);
		}

		cx.stop_propagation();
	}

	fn activate_settings(&mut self, _: &ActivateSettings, _: &mut Window, cx: &mut Context<Self>) {
		self.open_settings(Destination::Settings, cx);
	}

	fn refresh_health(&mut self, _: &RefreshHealth, _: &mut Window, cx: &mut Context<Self>) {
		self.request_health_refresh(cx);
	}

	fn request_health_refresh(&mut self, cx: &mut Context<Self>) {
		if self.health_query.refresh() {
			self.health = self.health_query.snapshot();
			self.diagnostics.copied = false;

			cx.notify();
		}
	}

	fn bind_health_query(&mut self, health_query: HealthQuery, cx: &mut Context<Self>) {
		self.health_query = health_query;

		if self.settings_open() && self.settings_selected == Destination::Health {
			self.health_query.activate();
		}

		self.health = self.health_query.snapshot();

		cx.notify();
	}

	fn bind_desktop_settings(
		&mut self,
		desktop_settings: DesktopSettingsController,
		cx: &mut Context<Self>,
	) {
		self.desktop_settings = desktop_settings.clone();
		self.desktop_settings_snapshot = desktop_settings.snapshot();

		self.settings.update(cx, |settings, cx| {
			settings.bind_controller(desktop_settings, cx);
		});
	}

	fn bind_account_profile(
		&mut self,
		account_profile: AccountProfileController,
		cx: &mut Context<Self>,
	) {
		self.account_profile_controller = account_profile;

		self.account_profile_controller.observe_account_rows(self.account_views_visible());

		self.account_profile = self.account_profile_controller.snapshot();

		cx.notify();
	}

	fn bind_conversations(
		&mut self,
		conversations: Conversations,
		history_pager: HistoryPager,
		cx: &mut Context<Self>,
	) {
		self.conversations.deactivate();

		self.conversations = conversations;

		self.reset_ordinary_draft_binding(cx);

		self.history_pager = Some(history_pager);

		if self.selected == Destination::Conversations {
			self.conversations.activate();

			self.last_provider_sync = None;
		}

		self.synchronize_conversations(cx);
		self.reconcile_pending_submission(cx);
		cx.notify();
	}

	fn bind_accounts(&mut self, accounts: AccountsController, cx: &mut Context<Self>) {
		self.accounts_controller.deactivate();

		self.accounts_controller = accounts;
		self.account_status = None;
		self.account_status_target = None;
		self.menu_accounts.overview_prepared_for = None;

		self.set_account_views_active(self.account_views_visible(), cx);
		self.synchronize_accounts();
		cx.notify();
	}

	fn synchronize_accounts(&mut self) {
		self.accounts = self.accounts_controller.snapshot();
	}

	fn account_views_visible(&self) -> bool {
		self.menu_accounts.visible
			|| (self.settings_open() && self.settings_selected == Destination::Accounts)
	}

	fn set_account_views_active(&self, active: bool, cx: &App) {
		if active || self.settings.read(cx).prepares_menu_bar_accounts() {
			self.accounts_controller.activate();
		} else {
			self.accounts_controller.deactivate();
		}

		self.account_profile_controller.observe_account_rows(active);
	}

	fn set_account_enabled(
		&mut self,
		account_id: &EntityId,
		enabled: bool,
		cx: &mut Context<Self>,
	) {
		self.account_status_target = Some(account_id.clone());
		self.account_status = self
			.accounts_controller
			.set_enabled(account_id, enabled)
			.err()
			.map(account_input_error_label)
			.map(Into::into);

		self.synchronize_accounts();
		cx.notify();
	}

	fn switch_codex_account(
		&mut self,
		account_id: &EntityId,
		replace_shared_login: Option<Sha256Digest>,
		cx: &mut Context<Self>,
	) {
		let result =
			self.accounts_controller.switch_codex_account(account_id, replace_shared_login);

		self.finish_codex_switch_action(account_id, result, cx);
	}

	fn toggle_deferred_codex_account_switch(
		&mut self,
		account_id: &EntityId,
		cx: &mut Context<Self>,
	) {
		let result = self.accounts_controller.toggle_deferred_codex_account_switch(account_id);

		self.finish_codex_switch_action(account_id, result, cx);
	}

	fn finish_codex_switch_action(
		&mut self,
		account_id: &EntityId,
		result: Result<(), AccountInputError>,
		cx: &mut Context<Self>,
	) {
		self.pending_account_logout = None;
		self.account_status_target = Some(account_id.clone());

		if result.is_ok() {
			self.invalidate_codex_projection();
		}

		self.account_status = result.err().map(account_input_error_label).map(Into::into);

		self.synchronize_accounts();
		self.poll_menu_accounts(cx);
		cx.notify();
	}

	fn account_logout_armed(&self, account: &AccountDto) -> bool {
		self.pending_account_logout.as_ref().is_some_and(|(id, revision, deadline)| {
			*id == account.account_id
				&& *revision == account.account_revision
				&& *deadline > std::time::Instant::now()
		})
	}

	fn logout_account(&mut self, account_id: &EntityId, cx: &mut Context<Self>) {
		self.account_status_target = Some(account_id.clone());

		let Some(account) =
			self.accounts.accounts.iter().find(|account| &account.account_id == account_id)
		else {
			return;
		};

		if !self.account_logout_armed(account) {
			self.pending_account_logout = Some((
				account_id.clone(),
				account.account_revision,
				std::time::Instant::now() + Duration::from_secs(5),
			));
			self.account_status = Some(
				"Remove this account and its saved sign-in from Decodex? Click again to confirm."
					.into(),
			);

			cx.notify();

			return;
		}

		self.pending_account_logout = None;
		self.account_status = self
			.accounts_controller
			.logout(account_id)
			.err()
			.map(account_input_error_label)
			.map(Into::into);

		self.synchronize_accounts();
		cx.notify();
	}

	fn move_account(&mut self, account_id: &EntityId, offset: isize, cx: &mut Context<Self>) {
		self.account_status_target = Some(account_id.clone());
		self.account_status = self
			.accounts_controller
			.move_account(account_id, offset)
			.err()
			.map(account_input_error_label)
			.map(Into::into);

		self.synchronize_accounts();
		cx.notify();
	}

	fn toggle_account_activity(&mut self, account: EntityId, cx: &mut Context<Self>) {
		if self.expanded_accounts.remove(&account) {
			self.reset_cards.cancel_confirmation_for(&account);
		} else {
			self.expanded_accounts.insert(account);
		}

		self.refresh_expanded_activity(self.settings.read(cx).prepares_menu_bar_accounts());
		cx.notify();
	}

	fn refresh_expanded_activity(&mut self, menu_bar_enabled: bool) {
		self.expanded_accounts
			.retain(|id| self.accounts.accounts.iter().any(|a| &a.account_id == id));
		// Account revisions also change when routing refreshes credentials. Keep saved
		// usage by account ID while the new revision's observation is in flight.
		self.account_activity
			.retain(|id, _| self.accounts.accounts.iter().any(|a| &a.account_id == id));

		if self.account_profile.load == AccountProfileLoadState::Loading {
			return;
		}

		let account_settings =
			self.settings_open() && self.settings_selected == Destination::Accounts;
		let prefetch_generation = match self.connection {
			ConnectionView::Online { generation, .. }
				if menu_bar_enabled
					&& self.accounts.load == AccountsLoadState::Ready
					&& self.menu_accounts.overview_prepared_for != Some(generation) =>
				Some(generation),
			_ => None,
		};
		let needs_initial_read = |account: &AccountDto| {
			self.account_activity
				.get(&account.account_id)
				.is_none_or(|activity| activity.current(account).is_none())
		};

		if let Some(generation) = prefetch_generation
			&& !self.accounts.accounts.is_empty()
			&& !self.accounts.accounts.iter().any(needs_initial_read)
		{
			self.menu_accounts.overview_prepared_for = Some(generation);

			if self.account_activity.values().any(|activity| activity.usage().is_some())
				&& self
					.accounts
					.accounts
					.iter()
					.all(|account| self.account_activity[&account.account_id].usage_loaded(account))
			{
				crate::startup_once!("menu-overview-ready");
			}
		}

		let now = std::time::Instant::now();
		let next = self.accounts.accounts.iter().find(|account| {
			let visible = self.menu_accounts.visible
				|| (account_settings && self.expanded_accounts.contains(&account.account_id));
			let stale = self
				.account_activity
				.get(&account.account_id)
				.is_some_and(|activity| activity.read_due(now));

			((visible || prefetch_generation.is_some()) && needs_initial_read(account))
				|| (visible && stale)
		});

		if let Some(account) = next {
			let selected = self.account_profile_controller.snapshot();

			if selected.selected.as_ref() == Some(&account.account_id)
				&& selected.selected_revision == Some(account.account_revision)
			{
				if self
					.account_activity
					.get(&account.account_id)
					.is_some_and(|activity| activity.observation_pending())
				{
					self.account_profile_controller.reread_cached();
				} else {
					self.account_profile_controller.refresh();
				}
			} else {
				self.account_profile_controller
					.select_at_revision(account.account_id.clone(), account.account_revision);
			}

			self.account_profile = self.account_profile_controller.snapshot();

			if matches!(
				self.account_profile.load,
				AccountProfileLoadState::Offline | AccountProfileLoadState::Refused
			) {
				self.record_account_activity(self.account_profile.clone());
			}
		} else if !self.menu_accounts.visible
			&& (!account_settings || self.expanded_accounts.is_empty())
		{
			self.account_profile_controller.close();

			self.account_profile = self.account_profile_controller.snapshot();
		}

		self.update_controller_poll_visibility();
	}

	fn record_account_activity(&mut self, snapshot: AccountProfileSnapshot) {
		let Some(id) = snapshot.selected.as_ref() else { return };

		if !self.accounts.accounts.iter().any(|account| {
			&account.account_id == id
				&& Some(account.account_revision) == snapshot.selected_revision
		}) {
			return;
		}

		match self.account_activity.entry(id.clone()) {
			Entry::Occupied(mut entry) => entry.get_mut().update(snapshot),
			Entry::Vacant(entry) => {
				entry.insert(AccountActivity::new(snapshot));
			},
		}
	}

	fn start_account_enrollment(&mut self, method: AccountLoginMethod, cx: &mut Context<Self>) {
		if self.account_login_task.is_none() {
			self.account_login_target = None;
		}

		let start = account_login_start(method, None);

		self.start_account_login(start, cx);
	}

	fn start_account_reauthentication(
		&mut self,
		account_id: EntityId,
		expected_revision: EntityRevision,
		recovery_operation_id: Option<EntityId>,
		cx: &mut Context<Self>,
	) {
		if self.account_login_task.is_none() {
			self.account_login_target = Some(account_id.clone());
		}

		let start = account_login_start(
			AccountLoginMethod::DeviceCode,
			Some((account_id, expected_revision, recovery_operation_id)),
		);

		self.start_account_login(start, cx);
	}

	fn start_account_login(
		&mut self,
		start: Result<AccountLoginStart, SharedString>,
		cx: &mut Context<Self>,
	) {
		if self.account_login_task.is_some() {
			self.account_login_error = Some("An account login is already active.".into());

			cx.notify();

			return;
		}

		let Some(controller) = self.account_login.clone() else {
			self.account_login_error = Some("Sign-in service unavailable.".into());

			cx.notify();

			return;
		};
		let Ok(start) = start else {
			self.account_login_error = start.err();

			cx.notify();

			return;
		};
		let cancellation = Arc::new(AtomicBool::new(false));
		let task_cancellation = Arc::clone(&cancellation);
		let (updates, receiver) = mpsc::channel();

		self.account_login_status = None;
		self.account_login_error = None;
		self.opened_account_login_url = None;
		self.account_login_updates = Some(receiver);
		self.account_login_cancellation = Some(cancellation);
		self.account_login_task = Some(cx.background_executor().spawn(async move {
			let runtime = Builder::new_current_thread()
				.enable_all()
				.build()
				.expect("build the bounded account-login runtime");

			runtime.block_on(async move {
				let mut status = match controller.start(start).await {
					Ok(status) => status,
					Err(failure) => {
						let _ = updates.send(Err(failure));

						return;
					},
				};

				loop {
					let terminal = matches!(
						status.state,
						AccountLoginState::Completed
							| AccountLoginState::Failed
							| AccountLoginState::Cancelled
					);
					let session_id = status.session_id.clone();

					if updates.send(Ok(status)).is_err() || terminal {
						return;
					}

					time::sleep(Duration::from_millis(350)).await;

					let next = if task_cancellation.load(Ordering::Acquire) {
						controller.cancel(session_id).await
					} else {
						controller.status(session_id).await
					};

					match next {
						Ok(next) => status = next,
						Err(failure) => {
							let _ = updates.send(Err(failure));

							return;
						},
					}
				}
			});
		}));

		cx.notify();
	}

	fn cancel_account_login(&mut self, cx: &mut Context<Self>) {
		if let Some(cancellation) = &self.account_login_cancellation {
			cancellation.store(true, Ordering::Release);

			self.account_login_error = Some("Cancelling sign-in…".into());

			cx.notify();
		}
	}

	fn poll_account_login(&mut self, cx: &mut Context<Self>) {
		let updates = self
			.account_login_updates
			.as_ref()
			.map(|receiver| receiver.try_iter().collect::<Vec<_>>())
			.unwrap_or_default();

		if updates.is_empty() {
			return;
		}

		for update in updates {
			match update {
				Ok(status) => {
					if let Some(url) = status.authorization_url.as_ref()
						&& self.opened_account_login_url.as_deref() != Some(url.as_str())
					{
						self.opened_account_login_url = Some(url.as_str().to_owned());

						cx.open_url(url.as_str());
					}

					let terminal = matches!(
						status.state,
						AccountLoginState::Completed
							| AccountLoginState::Failed
							| AccountLoginState::Cancelled
					);

					if status.state == AccountLoginState::Completed {
						let _ = self.accounts_controller.refresh();
					}

					self.account_login_error = None;
					self.account_login_status = Some(status);

					if terminal {
						self.account_login_task = None;
						self.account_login_cancellation = None;
						self.account_login_updates = None;
					}
				},
				Err(failure) => {
					self.account_login_error = Some(startup_failure(failure).into());
					self.account_login_task = None;
					self.account_login_cancellation = None;
					self.account_login_updates = None;
				},
			}
		}

		self.synchronize_accounts();
		cx.notify();
	}

	fn copy_account_login_value(&mut self, cx: &mut Context<Self>) {
		let copy = self.account_login_status.as_ref().and_then(|status| {
			status
				.prompt
				.as_ref()
				.map(|prompt| (prompt.user_code.as_str(), "Sign-in code copied."))
				.or_else(|| {
					status
						.authorization_url
						.as_ref()
						.map(|url| (url.as_str(), "Sign-in link copied."))
				})
		});

		if let Some((text, notice)) = copy {
			cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned()));

			self.account_login_error = Some(notice.into());

			cx.notify();
		}
	}

	fn open_account_login_url(&mut self, cx: &mut Context<Self>) {
		let url =
			self.account_login_status.as_ref().and_then(|status| {
				status.authorization_url.as_ref().map(|url| url.as_str()).or_else(|| {
					status.prompt.as_ref().map(|prompt| prompt.verification_url.as_str())
				})
			});

		if let Some(url) = url {
			cx.open_url(url);
		}
	}

	fn synchronize_conversations(&mut self, cx: &mut Context<Self>) {
		self.sync_ordinary_drafts(cx);
		self.conversations.ensure_initial_catalog();
		self.conversations.ensure_model_settings();

		let snapshot = self.conversations.snapshot();
		let selected = snapshot.selected.clone();

		if selected.is_none()
			&& self.opened_history.is_some()
			&& let Some(pager) = self.history_pager.as_ref()
		{
			pager.cancel();

			self.opened_history = None;
		}

		let should_open = selected
			.as_ref()
			.is_some_and(|conversation_id| self.opened_history.as_ref() != Some(conversation_id));

		if should_open
			&& let (Some(pager), Some(conversation_id)) =
				(self.history_pager.as_ref(), selected.clone())
			&& pager.open(conversation_id.clone()).is_ok()
		{
			self.opened_history = Some(conversation_id);
		}
		if self.creating_new && snapshot.selected.is_some() {
			self.creating_new = false;
		}

		self.quick = snapshot;
		self.history = self.history_pager.as_ref().map(HistoryPager::snapshot);

		if deferred_provider_refresh_ready(
			self.deferred_provider_refresh.as_ref(),
			self.quick.selected.as_ref(),
			self.history.as_ref(),
		) {
			self.deferred_provider_refresh = None;

			let _ = self.conversations.refresh_selected_silently();

			self.quick = self.conversations.snapshot();
		}
	}

	fn reconcile_pending_submission(&mut self, cx: &mut Context<Self>) {
		let Some(pending) = self.pending_submission.as_ref() else {
			return;
		};

		if pending.accepted && pending_submission_is_persisted(pending, self.history.as_ref()) {
			self.pending_submission = None;

			return;
		}

		let Some(clear) = pending_submission_clear_decision(
			pending,
			self.quick.submission_result_generation,
			self.quick.last_submission_accepted,
			self.composer.read(cx).content(),
		) else {
			return;
		};

		if !self.quick.last_submission_accepted {
			self.pending_submission = None;

			return;
		}

		if let Some(pending) = self.pending_submission.as_mut() {
			pending.accepted = true;
		}

		if clear {
			self.composer.update(cx, |composer, cx| composer.clear(cx));
		}
		if self
			.pending_submission
			.as_ref()
			.is_some_and(|pending| pending_submission_is_persisted(pending, self.history.as_ref()))
		{
			self.pending_submission = None;
		}
	}

	fn start_new_conversation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		self.record_navigation(cx);
		self.conversations.begin_new();

		self.deferred_provider_refresh = None;

		if let Some(pager) = self.history_pager.as_ref() {
			pager.cancel();
		}

		self.opened_history = None;
		self.creating_new = true;
		self.input_status = None;

		self.synchronize_conversations(cx);
		self.record_navigation(cx);
		window.focus(&self.composer.focus_handle(cx), cx);
		cx.notify();
	}

	fn choose_conversation(
		&mut self,
		conversation_id: EntityId,
		window: &mut Window,
		cx: &mut Context<Self>,
	) {
		self.record_navigation(cx);

		if self.conversations.select(conversation_id.clone()) {
			// The same retained connection serializes provider commands before later queries.
			// Show daemon-owned SQLite history first, then reconcile the provider in background.
			self.deferred_provider_refresh = Some(conversation_id);
			self.creating_new = false;
			self.opened_history = None;
			self.input_status = None;

			self.synchronize_conversations(cx);
			self.record_navigation(cx);
			window.focus(&self.composer.focus_handle(cx), cx);
			cx.notify();
		}
	}

	fn select_adjacent_conversation(&mut self, delta: isize, cx: &mut Context<Self>) {
		if self.selected != Destination::Conversations || self.quick.tasks.is_empty() {
			return;
		}

		let current = self.quick.selected.as_ref().and_then(|selected| {
			self.quick.tasks.iter().position(|task| &task.conversation_id == selected)
		});
		let Some(next) = adjacent_conversation_index(current, self.quick.tasks.len(), delta) else {
			return;
		};
		let conversation_id = self.quick.tasks[next].conversation_id.clone();

		self.record_navigation(cx);

		if self.conversations.select(conversation_id.clone()) {
			self.deferred_provider_refresh = Some(conversation_id);
			self.creating_new = false;
			self.opened_history = None;
			self.input_status = None;

			self.synchronize_conversations(cx);
			self.record_navigation(cx);
			cx.notify();
		}
	}

	fn select_previous_conversation(
		&mut self,
		_: &SelectPreviousConversation,
		_: &mut Window,
		cx: &mut Context<Self>,
	) {
		self.select_adjacent_conversation(-1, cx);
		cx.stop_propagation();
	}

	fn select_next_conversation(
		&mut self,
		_: &SelectNextConversation,
		_: &mut Window,
		cx: &mut Context<Self>,
	) {
		self.select_adjacent_conversation(1, cx);
		cx.stop_propagation();
	}

	fn submit_composer(&mut self, _: &SubmitComposer, window: &mut Window, cx: &mut Context<Self>) {
		self.submit_conversation(window, cx);
		cx.stop_propagation();
	}

	fn submit_conversation(&mut self, _: &mut Window, cx: &mut Context<Self>) {
		if self.composer.read(cx).is_composing() {
			return;
		}

		let creating = self.creating_new || self.quick.selected.is_none();
		let message = self.composer.read(cx).content().to_owned();
		// Read the controller's current terminal-result fence before queueing. The rendered
		// Shell snapshot can be one publication behind a just-settled prior submission.
		let result_generation = self.conversations.snapshot().submission_result_generation;
		let result = if creating {
			self.conversations.create(&message)
		} else {
			self.conversations.submit(&message)
		};

		match result {
			Ok(QueuedConversationSubmission { conversation_id, turn_id }) => {
				self.pending_submission = Some(PendingComposerSubmission {
					content: message,
					result_generation,
					conversation_id,
					turn_id,
					accepted: false,
				});
				self.creating_new = creating;
				self.input_status = None;
			},
			Err(error) => self.input_status = Some(input_error_label(error).into()),
		}

		self.synchronize_conversations(cx);
		self.reconcile_pending_submission(cx);
		cx.notify();
	}

	fn recover_conversation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let state = self.quick.selected_task().map(|task| task.state);
		let action = self.quick.selected_task().and_then(|task| task.recovery_action);

		if state == Some(ConversationState::OutcomeUnknown) {
			self.input_status =
				self.conversations.refresh_selected().err().map(input_error_label).map(Into::into);

			self.synchronize_conversations(cx);
			cx.notify();

			return;
		}
		if action == Some(ConversationRecoveryAction::ReviewModelSettings) {
			self.input_status = if self.quick.model_review_message.is_some() {
				self.conversations
					.confirm_model_review()
					.err()
					.map(input_error_label)
					.map(Into::into)
			} else if self.conversations.refresh_catalog() {
				None
			} else {
				Some("Could not refresh models.".into())
			};

			self.synchronize_conversations(cx);
			cx.notify();

			return;
		}
		if action == Some(ConversationRecoveryAction::StartNewConversation) {
			self.start_new_conversation(window, cx);

			return;
		}

		self.input_status =
			self.conversations.recover_selected().err().map(input_error_label).map(Into::into);

		self.synchronize_conversations(cx);
		cx.notify();
	}

	fn interrupt_conversation(&mut self, _: &mut Window, cx: &mut Context<Self>) {
		if let Err(error) = self.conversations.interrupt() {
			self.input_status = Some(input_error_label(error).into());
		}

		self.synchronize_conversations(cx);
		cx.notify();
	}

	fn refresh_conversation(&mut self, _: &mut Window, cx: &mut Context<Self>) {
		self.input_status =
			self.conversations.refresh_all().err().map(input_error_label).map(Into::into);

		self.synchronize_conversations(cx);
		cx.notify();
	}

	fn archive_conversation(&mut self, _: &mut Window, cx: &mut Context<Self>) {
		self.input_status =
			self.conversations.archive_selected().err().map(input_error_label).map(Into::into);

		self.synchronize_conversations(cx);
		cx.notify();
	}

	fn cycle_conversation_model(&mut self, cx: &mut Context<Self>) {
		self.conversations.cycle_model();
		self.synchronize_conversations(cx);
		cx.notify();
	}

	fn cycle_conversation_effort(&mut self, cx: &mut Context<Self>) {
		self.conversations.cycle_reasoning_effort();
		self.synchronize_conversations(cx);
		cx.notify();
	}

	fn toggle_conversation_fast(&mut self, cx: &mut Context<Self>) {
		self.conversations.toggle_fast();
		self.synchronize_conversations(cx);
		cx.notify();
	}

	fn show_previous_history(&mut self, _: &mut Window, cx: &mut Context<Self>) {
		if let Some(pager) = self.history_pager.as_ref() {
			let _ = pager.show_previous();
		}

		self.synchronize_conversations(cx);
		cx.notify();
	}

	fn show_next_history(&mut self, _: &mut Window, cx: &mut Context<Self>) {
		if let Some(pager) = self.history_pager.as_ref() {
			let _ = pager.show_next();
		}

		self.synchronize_conversations(cx);
		cx.notify();
	}

	fn retry_history(&mut self, _: &mut Window, cx: &mut Context<Self>) {
		if let Some(pager) = self.history_pager.as_ref() {
			let _ = pager.retry();
		}

		self.synchronize_conversations(cx);
		cx.notify();
	}
}

impl Shell {
	fn drop_account(&mut self, drag: &AccountDrag, target: &EntityId, cx: &mut Context<Self>) {
		let Some(routing) = &self.accounts.routing else { return };

		if !self.accounts.can_manage || Some(routing.revision) != drag.revision {
			return;
		}

		let Some(from) = routing.order.iter().position(|id| id == &drag.id) else { return };
		let Some(to) = routing.order.iter().position(|id| id == target) else { return };

		if from != to {
			self.move_account(&drag.id, to as isize - from as isize, cx);
		}
	}
}

impl Shell {
	fn settings_tab_index(&self, cx: &App) -> usize {
		let category = self.settings.read(cx).category;

		SETTINGS_SECTIONS
			.iter()
			.position(|(section, tab, _)| {
				*section == self.settings_selected && tab.is_none_or(|tab| tab == category)
			})
			.expect("Settings destination has a navigation tab")
	}

	fn select_settings_section(&mut self, destination: Destination, cx: &mut Context<Self>) {
		ui_motion::begin_interaction();

		if self.settings_selected != destination {
			self.leave_settings_section(cx);
		}

		self.settings_selected = destination;

		match destination {
			Destination::Accounts => {
				self.set_account_views_active(true, cx);
				self.synchronize_accounts();
			},
			Destination::Health => self.health_query.activate(),
			_ => self.settings.update(cx, SettingsSurface::refresh),
		}

		self.record_settings_navigation(cx);
		cx.notify();
	}

	fn leave_settings_section(&mut self, cx: &mut Context<Self>) {
		self.settings.update(cx, SettingsSurface::close_settings_controls);

		match self.settings_selected {
			Destination::Health => self.health_query.deactivate(),
			Destination::Accounts => {
				self.reset_cards.cancel_confirmation();

				if !self.menu_accounts.visible {
					self.set_account_views_active(false, cx);
				}
			},
			_ => {},
		}
	}

	fn settings_open(&self) -> bool {
		self.overlay == Some(WorkspaceOverlay::Settings)
	}

	fn open_settings(&mut self, section: Destination, cx: &mut Context<Self>) {
		let opening = !self.settings_open();

		if opening || section != Destination::Settings {
			self.select_settings_section(section, cx);
		}
		if opening {
			self.settings_navigation = navigation::NavigationHistory::for_settings(self, cx);
		}

		self.show_overlay(WorkspaceOverlay::Settings, cx);
	}

	fn render_settings_content(
		&mut self,
		window: &mut Window,
		cx: &mut Context<Self>,
	) -> AnyElement {
		settings_workspace_content(self, self.refresh_focus.clone(), window, cx)
	}
}

impl Shell {
	fn dismiss_workspace_status(
		&mut self,
		_: &DismissStatus,
		window: &mut Window,
		cx: &mut Context<Self>,
	) {
		if self.overlay.is_some() {
			self.escape_overlay(cx);
			cx.stop_propagation();

			return;
		}

		self.agent.update(cx, |agent, cx| {
			agent.dismiss_navigation_confirmation(cx);
			agent.dismiss_workspace_overlays(window, cx);
		});

		if self.status_open {
			self.status_open = false;

			cx.notify();
		}
	}
}

impl Shell {
	fn update_controller_poll_visibility(&self) {
		let preparing_overview = self.account_profile.load == AccountProfileLoadState::Loading
			&& matches!(self.connection, ConnectionView::Online { generation, .. }
				if self.menu_accounts.overview_prepared_for != Some(generation));
		let visible = self.workspace_visible || self.menu_accounts.visible || preparing_overview;

		self.controller_poll_visible.send_if_modified(|current| {
			if *current == visible {
				return false;
			}

			*current = visible;

			true
		});
	}
}

impl Shell {
	pub(crate) fn apply_connection_view(&mut self, view: ConnectionView, cx: &mut Context<Self>) {
		self.apply_connection_views([view], cx);
	}

	fn apply_connection_views(
		&mut self,
		views: impl IntoIterator<Item = ConnectionView>,
		cx: &mut Context<Self>,
	) {
		let mut changed = false;

		for view in views {
			if connection_requires_recovery(self.connection, view) {
				self.account_activity.clear();
				self.agent.update(cx, AgentSurface::mark_stale);
			}

			changed |= self.connection != view;
			self.connection = view;
		}

		if changed {
			// All queued transitions participate in recovery. Read once for the final live state.
			if let ConnectionView::Online { generation, .. } = self.connection {
				crate::startup_once!("shell-online");

				self.agent.update(cx, |s, cx| s.refresh_online(generation, cx));
			}

			cx.notify();
		}
	}
}

impl Shell {
	fn codex_switch_control(&self, account: &AccountDto) -> CodexSwitchControl {
		let current = self.is_current_codex_account(account);
		let request = self.accounts.deferred_switch_for(&account.account_id);
		let submitting = self.accounts.codex_switch_pending(&account.account_id);
		let cancellable = matches!(request, Some(DeferredCodexAccountSwitchState::Waiting));
		let applying = self
			.accounts
			.deferred_codex_switch
			.as_ref()
			.is_some_and(|pending| pending.state == DeferredCodexAccountSwitchState::Applying);
		let label = if submitting {
			"Updating Codex account switch…"
		} else {
			match request {
				Some(DeferredCodexAccountSwitchState::Waiting) =>
					"Waiting for ChatGPT and Codex to quit. Click to cancel.",
				Some(DeferredCodexAccountSwitchState::Applying) => "Switching Codex account…",
				Some(DeferredCodexAccountSwitchState::Blocked {
					reason: AccountCommandRejectionDto::AuthSourceAccountUnknown,
				}) => "Review the current Codex sign-in",
				_ if current => "Current Codex account",
				Some(DeferredCodexAccountSwitchState::Blocked { .. }) =>
					"Retry Codex account switch",
				None => "Switch Codex to this account",
			}
		};
		let available = codex_switch_available(account);
		let pending = submitting || request.is_some();

		CodexSwitchControl {
			current,
			pending,
			cancellable,
			enabled: self.accounts.can_switch_codex
				&& !applying
				&& (cancellable || (!current && available)),
			full_opacity: current
				|| pending
				|| (available && (applying || self.accounts.controls_busy())),
			label,
		}
	}
}

impl Drop for Shell {
	fn drop(&mut self) {
		if let Some(cancellation) = &self.account_login_cancellation {
			cancellation.store(true, Ordering::Release);
		}
	}
}

impl Render for Shell {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let startup = component_runtime::shared(cx).startup_setup();

		if let StartupSetup::Install(required) = startup {
			self.navigation.repair_focus(&self.root_focus, window);

			let content = self
				.settings
				.update(cx, |settings, cx| settings.required_components_view(&required, cx));

			return gpui::div()
				.id("decodex-required-setup")
				.debug_selector(|| "decodex-required-setup".into())
				.role(Role::Application)
				.aria_label("Decodex Components")
				.track_focus(&self.root_focus)
				.on_action(cx.listener(Self::focus_next))
				.on_action(cx.listener(Self::focus_previous))
				.font_family(typography::text_family())
				.text_size(typography::text_size(13.))
				.size_full()
				.overflow_y_scroll()
				.bg(ui_theme::window_background())
				.text_color(ui_theme::rgb(WB_TEXT))
				.child(gpui::div().mx_auto().w_full().max_w(gpui::px(680.)).p_8().child(content))
				.into_any_element();
		}

		if self.overlay.is_none() {
			self.navigation.repair_focus(&self.root_focus, window);
		}

		let presentation = connection_presentation(self.connection);
		let root = gpui::div()
			.id("decodex-shell")
			.role(Role::Application)
			.aria_label("Decodex")
			.font_family(typography::text_family())
			.text_size(typography::text_size(13.0))
			.track_focus(&self.root_focus)
			.on_action(cx.listener(Self::focus_next))
			.on_action(cx.listener(Self::focus_previous))
			.size_full()
			.min_w(gpui::px(MAIN_WINDOW_MIN_WIDTH))
			.min_h(gpui::px(MAIN_WINDOW_MIN_HEIGHT))
			.flex()
			.flex_col()
			.bg(ui_theme::window_background())
			.text_color(ui_theme::rgb(WB_TEXT));

		if matches!(startup, StartupSetup::Checking) {
			let content = gpui::div()
				.debug_selector(|| "startup-workspace-loading".into())
				.size_full()
				.bg(ui_theme::rgba(AGENT_SIDEBAR_MATERIAL))
				.flex()
				.items_center()
				.justify_center()
				.child(ui_loading::workspace());

			return root
				.relative()
				.child(ui_layout::panel(content))
				.child(floating_window_controls(self, &presentation, false, window, cx))
				.into_any_element();
		}

		self.capture_overlay_focus(window, cx);

		let root = self.bind_workspace_actions(root, cx);
		#[cfg(all(target_os = "macos", not(test)))]
		let root = root.capture_any_mouse_down(cx.listener(|s, event, _, cx| {
			let conversation_visible = s.selected == Destination::Agent && s.overlay.is_none();

			s.agent.update(cx, |agent, cx| {
				agent.release_native_message_focus(cx);

				if !(conversation_visible && agent.hits_open_conversation_settings(event)) {
					agent.dismiss_native_menu(cx);
				}
			});
		}));

		#[cfg(all(target_os = "macos", not(test)))]
		self.agent.update(cx, |agent, cx| {
			if self.selected != Destination::Agent {
				agent.hide_latest_button(window, cx);
			}

			agent.prepare_native_composer(
				self.selected == Destination::Agent && self.overlay.is_none(),
				self.selected == Destination::Agent && self.overlay.is_some(),
				window,
				cx,
			);
			agent.prepare_native_menu(window, cx);
		});

		let controls = floating_window_controls(self, &presentation, true, window, cx);

		#[cfg(all(target_os = "macos", not(test)))]
		self.prepare_native_status(window, cx);

		let status = self.render_status_center(&presentation, cx);
		let content =
			destination_content(self, presentation, self.refresh_focus.clone(), window, cx);
		let content = match self.selected {
			Destination::Settings | Destination::Accounts | Destination::Health => content,
			_ => ui_motion::arrival(format!("{:?}", self.selected), content).into_any_element(),
		};
		let overlay = self.render_overlay(window, cx);

		root.relative()
			.child(ui_layout::panel(content))
			.child(controls)
			.child(gpui::deferred(status).priority(3))
			.children(overlay.map(|overlay| gpui::deferred(overlay).priority(7)))
			.into_any_element()
		// Keep global notifications above deferred composer menus throughout dismissal.
	}
}
pub(crate) struct StopLifecycleOnDrop(pub(crate) LifecycleCancellation);
impl Drop for StopLifecycleOnDrop {
	fn drop(&mut self) {
		self.0.cancel();
	}
}

pub(crate) struct LifecycleOwner {
	cancellation: StopLifecycleOnDrop,
	task: Option<Task<()>>,
	running: bool,
	_subscriptions: Vec<Subscription>,
}
impl LifecycleOwner {
	fn new<R>(
		cancellation: StopLifecycleOnDrop,
		mut views: UnboundedReceiver<ConnectionView>,
		background: Task<R>,
		shell: WeakEntity<Shell>,
		cx: &mut Context<Self>,
	) -> Self
	where
		R: 'static,
	{
		publish_views(&shell, None, &mut views, cx);

		let task = cx.spawn(async move |owner, cx| {
			let Ok(mut visible) =
				shell.update(cx, |shell, _| shell.controller_poll_visible.subscribe())
			else {
				return;
			};
			let mut background = pin::pin!(background);

			poll_controllers(&shell, cx);

			let mut tick =
				cx.background_executor().timer(controller_poll_interval(*visible.borrow()));

			loop {
				tokio::select! {
					_ = &mut background => {
						cx.update(|cx| publish_views(&shell, None, &mut views, cx));

						poll_controllers(&shell, cx);

						let _ = owner.update(cx, |owner, _| owner.running = false);

						return;
					}
					Some(view) = views.recv() => {
						cx.update(|cx| publish_views(&shell, Some(view), &mut views, cx));
					}
					changed = visible.changed() => {
						if changed.is_err() {
							return;
						}

						let visible = *visible.borrow_and_update();

						if visible {
							poll_controllers(&shell, cx);
						}

						tick = cx.background_executor().timer(controller_poll_interval(visible));
					}
					_ = &mut tick => {
						poll_controllers(&shell, cx);

						tick = cx.background_executor().timer(controller_poll_interval(*visible.borrow()));
					}
				}
			}
		});

		Self {
			cancellation,
			task: Some(task),
			running: true,
			_subscriptions: vec![cx.on_app_quit(|owner, _| owner.shutdown())],
		}
	}

	fn shutdown(&mut self) -> Pin<Box<dyn Future<Output = ()> + 'static>> {
		self.running = false;

		self.cancellation.0.cancel();

		let task = self.task.take();

		Box::pin(async move {
			if let Some(task) = task {
				task.await;
			}
		})
	}

	#[cfg(test)]
	pub(crate) fn is_running(&self) -> bool {
		self.running
	}
}
#[derive(Clone, Debug, Eq, PartialEq)]
struct PendingComposerSubmission {
	content: String,
	result_generation: u64,
	conversation_id: EntityId,
	turn_id: Option<EntityId>,
	accepted: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct ConnectionPresentation {
	label: &'static str,
	detail: SharedString,
	color: u32,
}

struct LifecycleOwnerGlobal {
	_owner: Entity<LifecycleOwner>,
}
impl Global for LifecycleOwnerGlobal {}

#[derive(Clone, Copy)]
struct HealthPresentation {
	label: &'static str,
	detail: &'static str,
	tone: Tone,
}

#[derive(Clone)]
struct AccountDrag {
	id: EntityId,
	revision: Option<EntityRevision>,
	label: SharedString,
}
impl Render for AccountDrag {
	fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
		gpui::div()
			.px_3()
			.py_2()
			.rounded(gpui::px(8.))
			.bg(ui_theme::rgb(0x29292d))
			.text_color(ui_theme::rgb(WB_TEXT))
			.text_size(typography::text_size(12.))
			.child(self.label.clone())
	}
}

#[derive(Clone)]
struct AccountRowPresentation {
	feedback: Option<Feedback>,
	controls_busy: bool,
	email: Option<String>,
	plan: Option<WireText>,
	quotas: [(&'static str, AccountQuotaWindowDto); 2],
	reset_fill: Option<ResetFill>,
	index: usize,
	expanded: bool,
	routing_revision: Option<EntityRevision>,
	codex_switch: CodexSwitchControl,
	can_manage: bool,
	show_reorder_handle: bool,
	login_available: bool,
	logout_pending: bool,
}

#[derive(Clone, Copy)]
struct CodexSwitchControl {
	current: bool,
	pending: bool,
	cancellable: bool,
	enabled: bool,
	full_opacity: bool,
	label: &'static str,
}
impl CodexSwitchControl {
	fn highlight(self, accent: Rgba) -> Option<Rgba> {
		if self.current {
			Some(accent.opacity(0.12))
		} else if self.pending {
			Some(accent.opacity(0.06))
		} else {
			None
		}
	}
}

/// Stable shell destinations. Each live destination remains issue-owned.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Destination {
	Agent,
	Advisor,
	Projects,
	Conversations,
	Runs,
	Automations,
	Accounts,
	Health,
	Settings,
}
impl Destination {
	pub(crate) const ALL: [Self; 9] = [
		Self::Agent,
		Self::Advisor,
		Self::Projects,
		Self::Conversations,
		Self::Runs,
		Self::Automations,
		Self::Accounts,
		Self::Health,
		Self::Settings,
	];

	fn is_settings(self) -> bool {
		matches!(self, Self::Settings | Self::Accounts | Self::Health)
	}

	pub(crate) const fn label(self) -> &'static str {
		match self {
			Self::Agent => "Main",
			Self::Advisor => "Advisor",
			Self::Projects => "Projects",
			Self::Conversations => "History",
			Self::Runs => "Runs",
			Self::Automations => "Automations",
			Self::Accounts => "Accounts",
			Self::Health => "Diagnostics",
			Self::Settings => "Settings",
		}
	}

	const fn description(self) -> &'static str {
		match self {
			Self::Agent => "Open conversation",
			Self::Advisor => "Review guidance and bounded decisions.",
			Self::Projects => "Repositories and product context.",
			Self::Conversations => "Choose a conversation and send a message.",
			Self::Runs => "Run activity and records.",
			Self::Automations => "Scheduled and event-driven work.",
			Self::Accounts => "Sign-in, usage and routing.",
			Self::Health => "Connection health and troubleshooting.",
			Self::Settings => "Window and menu bar preferences.",
		}
	}
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum TranscriptRow {
	Prompt {
		turn_id: Option<EntityId>,
		text: String,
		pending: bool,
	},
	Response {
		turn_id: EntityId,
		text: String,
		live: bool,
	},
	Activity {
		history_item_id: EntityId,
		kind: HistoryItemKindDto,
		status: HistoryItemStatusDto,
		text: String,
	},
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum InspectorTab {
	Context,
	Activity,
}

/// Bind the shell's complete keyboard path once at application startup.
pub(crate) fn bind_keys(cx: &mut App) {
	cx.on_action(|_: &OpenGlobalCommands, cx| {
		if !component_runtime::shared(cx).workspace_enabled() {
			return;
		}

		cx.defer(|cx| {
			if let Some(main) = cx.windows().into_iter().find_map(|w| w.downcast::<Shell>()) {
				let _ = main.update(cx, |shell, window, cx| {
					if shell.overlay.is_some() {
						return;
					}

					shell.select_destination(Destination::Agent, cx);
					shell.agent.update(cx, |agent, cx| agent.open_global_commands(window, cx));
					window.activate_window();
				});
			}
		});
	});
	cx.on_action(|_: &ActivateSettings, cx| {
		if !component_runtime::shared(cx).workspace_enabled() {
			return;
		}

		cx.defer(|cx| {
			if let Some(main) = cx.windows().into_iter().find_map(|w| w.downcast::<Shell>()) {
				let _ = main.update(cx, |shell, window, cx| {
					if !shell.settings_open() {
						window.activate_window();
						shell.open_settings(Destination::Settings, cx);
					}
				});
			}
		});
	});
	cx.on_action(|_: &ReloadWorkspace, cx| {
		if !component_runtime::shared(cx).workspace_enabled() {
			return;
		}

		// Global keyboard actions run while the dispatching window is borrowed.
		cx.defer(|cx| {
			for window in cx.windows().into_iter().filter_map(|window| window.downcast::<Shell>()) {
				let _ = window.update(cx, |shell, window, cx| shell.debug_reload(window, cx));
			}
		});
	});

	composer_input::bind_keys(cx);
	AgentSurface::bind_command_keys(cx);
	catalog_browser::bind_keys(cx);
	session_settings::bind_keys(cx);

	cx.bind_keys([
		KeyBinding::new("cmd-shift-r", ReloadWorkspace, None),
		KeyBinding::new("tab", FocusNext, None),
		KeyBinding::new("shift-tab", FocusPrevious, None),
		KeyBinding::new("cmd-2", ActivateAgent, None),
		KeyBinding::new("cmd-1", ActivateAgent, None),
		KeyBinding::new("cmd-3", ActivateHealth, None),
		KeyBinding::new("cmd-,", ActivateSettings, None),
		KeyBinding::new("cmd-e", ToggleSidebar, None),
		KeyBinding::new("ctrl-alt--", ShrinkPanel, None),
		KeyBinding::new("ctrl-alt-=", GrowPanel, None),
		KeyBinding::new("ctrl-alt-0", ResetPanel, None),
		KeyBinding::new("ctrl-alt-shift--", ShrinkPanels, None),
		KeyBinding::new("ctrl-alt-shift-=", GrowPanels, None),
		KeyBinding::new("ctrl-alt-shift-0", ResetPanels, None),
		// macOS normalizes shifted punctuation and consumes the Shift modifier.
		KeyBinding::new("ctrl-alt-+", GrowPanels, None),
		KeyBinding::new("ctrl-alt-_", ShrinkPanels, None),
		KeyBinding::new("ctrl-alt-)", ResetPanels, None),
		KeyBinding::new("cmd-b", ToggleInspector, None),
		KeyBinding::new("cmd-j", ToggleGraph, None),
		KeyBinding::new("shift-escape", ToggleContentFullscreen, None),
		KeyBinding::new("cmd-[", NavigateBack, None),
		KeyBinding::new("alt-cmd-s", OpenSideChat, None),
		KeyBinding::new("escape", InterruptReply, None),
		KeyBinding::new("tab", AcceptSuggestion, Some("PromptSuggestion > ComposerInput")),
		KeyBinding::new("enter", NextMatch, Some("ConversationFind > ComposerInput")),
		KeyBinding::new("shift-enter", PreviousMatch, Some("ConversationFind > ComposerInput")),
		KeyBinding::new("escape", CloseFind, Some("ConversationFind")),
		KeyBinding::new("alt-up", MoveAccountUp, Some("AccountOrder")),
		KeyBinding::new("alt-down", MoveAccountDown, Some("AccountOrder")),
		KeyBinding::new("cmd-f", FindConversation, None),
		KeyBinding::new("cmd-k", OpenGlobalCommands, None),
		KeyBinding::new("cmd-]", NavigateForward, None),
		KeyBinding::new("enter", ActivateDestination, Some("Destination")),
		KeyBinding::new("space", ActivateDestination, Some("Destination")),
		KeyBinding::new("enter", RefreshHealth, Some("HealthRefresh")),
		KeyBinding::new("space", RefreshHealth, Some("HealthRefresh")),
		KeyBinding::new("up", SelectPreviousConversation, Some("Conversations")),
		KeyBinding::new("down", SelectNextConversation, Some("Conversations")),
		KeyBinding::new("enter", ActivateConversationRow, Some("ConversationRow")),
		KeyBinding::new("space", ActivateConversationRow, Some("ConversationRow")),
	]);
}

/// Start service I/O independently of AppKit window construction. State changes queue
/// until the shell has bound the same controllers and installed its quit observer.
pub(crate) fn start_lifecycle(
	mut lifecycle: ClientLifecycle,
	account_login: Arc<AccountLoginController>,
	executor: BackgroundExecutor,
	profile: ClientProfile,
) -> impl FnOnce(Entity<Shell>, &mut App) + Send + 'static {
	let cancellation = StopLifecycleOnDrop(lifecycle.cancellation());
	let startup_snapshot =
		StartupSnapshot::prepare(&mut lifecycle, profile.clone(), executor.clone());
	let mut views = lifecycle.observe_views();
	let accounts = lifecycle.accounts();
	let account_profile = lifecycle.account_profile();
	let desktop_settings = lifecycle.desktop_settings();
	let health_query = lifecycle.health_query();
	let conversations = lifecycle.conversations();
	let history_pager = lifecycle.history_pager();
	let background = executor.spawn(async move {
		let runtime = Builder::new_current_thread()
			.enable_all()
			.build()
			.expect("build the bounded client runtime");

		runtime.block_on(lifecycle.run())
	});

	move |shell, cx| {
		shell.update(cx, |shell, cx| {
			frame_trace::startup_milestone("controllers-attaching");

			shell.bind_agent_profile(Some(profile), cx);

			shell.account_login = Some(account_login);

			shell.bind_accounts(accounts, cx);
			shell.bind_account_profile(account_profile, cx);
			shell.bind_desktop_settings(desktop_settings, cx);
			shell.bind_health_query(health_query, cx);
			shell.bind_conversations(conversations, history_pager, cx);

			shell.agent.update(cx, |surface, _| surface.startup_snapshot = Some(startup_snapshot));
		});

		let shell = shell.downgrade();

		publish_views(&shell, None, &mut views, cx);

		// A cold service can connect during GPUI's first draw. Drain those updates
		// as soon as that window update finishes, before AppKit resumes its run loop.
		cx.defer(move |cx| {
			retain_lifecycle_task(shell, cancellation, views, background, cx);
		});
	}
}

pub(crate) fn retain_lifecycle_task<R>(
	shell: WeakEntity<Shell>,
	cancellation: StopLifecycleOnDrop,
	views: UnboundedReceiver<ConnectionView>,
	background: Task<R>,
	cx: &mut App,
) -> Entity<LifecycleOwner>
where
	R: 'static,
{
	debug_assert!(
		!cx.has_global::<LifecycleOwnerGlobal>(),
		"the application retains exactly one lifecycle owner"
	);

	let owner = cx.new(|cx| LifecycleOwner::new(cancellation, views, background, shell, cx));

	cx.set_global(LifecycleOwnerGlobal { _owner: owner.clone() });

	owner
}

#[cfg(any(target_os = "macos", test))]
fn dispatch_shell_action(window: &mut Window, action: &dyn gpui::Action, cx: &mut App) {
	if let Some(shell) = window.root::<Shell>().flatten() {
		// Child windows can leave the parent's previously focused node detached.
		let focus = shell.read(cx).root_focus.clone();

		focus.dispatch_action(action, window, cx);
	}
}

#[cfg(any(target_os = "macos", test))]
fn forward_shell_action(parent: AnyWindowHandle, action: &dyn gpui::Action, cx: &mut App) {
	let action = action.boxed_clone();

	cx.defer(move |cx| {
		let _ = parent.update(cx, |_, window, cx| {
			dispatch_shell_action(window, action.as_ref(), cx);
		});
	});

	cx.stop_propagation();
}

fn controller_poll_interval(visible: bool) -> Duration {
	if visible { LIFECYCLE_POLL } else { HIDDEN_LIFECYCLE_POLL }
}

fn pending_submission_clear_decision(
	pending: &PendingComposerSubmission,
	result_generation: u64,
	accepted: bool,
	current_content: &str,
) -> Option<bool> {
	(result_generation > pending.result_generation)
		.then_some(accepted && current_content == pending.content)
}

fn pending_submission_is_persisted(
	pending: &PendingComposerSubmission,
	history: Option<&HistorySnapshot>,
) -> bool {
	let Some(history) = history
		.filter(|history| history.conversation_id.as_ref() == Some(&pending.conversation_id))
	else {
		return false;
	};
	let Some(page) = history.visible.as_ref() else {
		return false;
	};

	page.items.iter().any(|item| {
		item.turn_role == HistoryTurnRole::User
			&& item.kind == HistoryItemKindDto::Message
			&& pending.turn_id.as_ref().map_or_else(
				|| item.payload.inline_text().is_some_and(|text| text.as_str() == pending.content),
				|turn_id| &item.turn_id == turn_id,
			)
	})
}

fn deferred_provider_refresh_ready(
	pending_conversation_id: Option<&EntityId>,
	selected_conversation_id: Option<&EntityId>,
	history: Option<&HistorySnapshot>,
) -> bool {
	let (Some(pending), Some(selected), Some(history)) =
		(pending_conversation_id, selected_conversation_id, history)
	else {
		return false;
	};

	pending == selected
		&& history.conversation_id.as_ref() == Some(selected)
		&& history.visible.is_some()
		&& history.visible_source == Some(HistoryPageSource::FreshServer)
}

fn history_item_text(item: &HistoryItemDto) -> String {
	match &item.payload {
		HistoryPayloadDto::Inline { text } => text.as_str().to_owned(),
		HistoryPayloadDto::Blob(reference) => format!(
			"Stored content: {} bytes; SHA-256 {}...",
			reference.byte_length.get(),
			&reference.sha256.as_str()[..12],
		),
	}
}

fn append_response_row(rows: &mut Vec<TranscriptRow>, turn_id: &EntityId, text: &str, live: bool) {
	if let Some(TranscriptRow::Response {
		turn_id: existing_turn,
		text: existing,
		live: existing_live,
	}) = rows.last_mut()
		&& existing_turn == turn_id
	{
		existing.push_str(text);

		*existing_live |= live;

		return;
	}

	rows.push(TranscriptRow::Response { turn_id: turn_id.clone(), text: text.to_owned(), live });
}

fn conversation_transcript_rows(
	snapshot: &ConversationsSnapshot,
	history: Option<&HistorySnapshot>,
	pending: Option<&PendingComposerSubmission>,
) -> Vec<TranscriptRow> {
	let selected = snapshot.selected.as_ref();
	let visible_history = history.filter(|history| history.conversation_id.as_ref() == selected);
	let persisted_inline_ids = visible_history
		.and_then(|history| history.visible.as_ref())
		.into_iter()
		.flat_map(|page| page.items.iter())
		.filter(|item| item.payload.inline_text().is_some())
		.map(|item| item.history_item_id.clone())
		.collect::<Vec<_>>();
	let mut rows = Vec::new();

	for item in visible_history
		.and_then(|history| history.visible.as_ref())
		.into_iter()
		.flat_map(|page| page.items.iter())
	{
		let text = history_item_text(item);

		match (item.turn_role, item.kind) {
			(HistoryTurnRole::User, HistoryItemKindDto::Message) => {
				rows.push(TranscriptRow::Prompt {
					turn_id: Some(item.turn_id.clone()),
					text,
					pending: false,
				});
			},
			(HistoryTurnRole::Assistant, HistoryItemKindDto::Message) => {
				append_response_row(&mut rows, &item.turn_id, &text, false);
			},
			_ => rows.push(TranscriptRow::Activity {
				history_item_id: item.history_item_id.clone(),
				kind: item.kind,
				status: item.status,
				text,
			}),
		}
	}

	let active_conversation = selected.or_else(|| pending.map(|pending| &pending.conversation_id));

	if let Some(pending) = pending
		&& active_conversation == Some(&pending.conversation_id)
		&& !pending_submission_is_persisted(pending, visible_history)
	{
		rows.push(TranscriptRow::Prompt {
			turn_id: pending.turn_id.clone(),
			text: pending.content.clone(),
			pending: true,
		});
	}

	for delta in snapshot.live_deltas.iter().filter(|delta| {
		active_conversation == Some(&delta.conversation_id)
			&& !persisted_inline_ids.iter().any(|persisted| persisted == &delta.history_item_id)
	}) {
		append_response_row(&mut rows, &delta.turn_id, delta.text.as_str(), true);
	}

	rows
}

fn conversation_recovery_presentation(task: Option<&ConversationSummary>) -> (bool, &'static str) {
	let recovery_action = task.and_then(|task| task.recovery_action);
	let outcome_unknown = task.is_some_and(|task| task.state == ConversationState::OutcomeUnknown);
	let executable = outcome_unknown
		|| recovery_action.is_some_and(|action| {
			matches!(
				action,
				ConversationRecoveryAction::ResumeRouting
					| ConversationRecoveryAction::CreateRoutingSuccessor
					| ConversationRecoveryAction::ResumeEstablishment
					| ConversationRecoveryAction::StartNewConversation
			)
		});
	let label = if outcome_unknown {
		"Retry sync"
	} else if recovery_action == Some(ConversationRecoveryAction::StartNewConversation) {
		"Start new"
	} else {
		"Recover"
	};

	(executable, label)
}

fn connection_presentation(view: ConnectionView) -> ConnectionPresentation {
	match view {
		ConnectionView::PreparingComponents { failed } => ConnectionPresentation {
			label: if failed { "Codex setup failed" } else { "Preparing Codex" },
			detail: if failed {
				"Open Settings > Components to review the installation."
			} else {
				"Installing the required runtime."
			}
			.into(),
			color: if failed { crate::ui_theme::ERROR } else { INFO },
		},
		ConnectionView::Connecting { .. } => ConnectionPresentation {
			label: "Connecting",
			detail: "Starting Decodex.".into(),
			color: INFO,
		},
		ConnectionView::Online { .. } => ConnectionPresentation {
			label: "Online",
			detail: "Connected.".into(),
			color: ui_theme::SUCCESS,
		},
		ConnectionView::OfflineRetrying { .. } => ConnectionPresentation {
			label: "Reconnecting",
			detail: "Work may still be running.".into(),
			color: ui_theme::WARNING,
		},
		ConnectionView::Incompatible(_) => ConnectionPresentation {
			label: "Cannot connect",
			detail: "Open Diagnostics to check setup and compatibility.".into(),
			color: crate::ui_theme::ERROR,
		},
		ConnectionView::Quarantined { .. } => ConnectionPresentation {
			label: "Connection blocked",
			detail: "Open Diagnostics to review the connection.".into(),
			color: ui_theme::ERROR,
		},
		ConnectionView::ShuttingDown => ConnectionPresentation {
			label: "Shutting down",
			detail: "Closing the session…".into(),
			color: ui_theme::TEXT_MUTED,
		},
		ConnectionView::Stopped => ConnectionPresentation {
			label: "Disconnected",
			detail: "Restart Decodex to reconnect.".into(),
			color: ui_theme::TEXT_MUTED,
		},
	}
}

const fn startup_failure(failure: ClientFailure) -> &'static str {
	match failure {
		ClientFailure::ConfigurationMissing => "Client configuration is missing",
		ClientFailure::ConfigurationMalformed => "Client configuration is malformed",
		ClientFailure::ConfigurationVersion => "Client configuration version is unsupported",
		ClientFailure::ProfileMissing => "Selected server profile is missing",
		ClientFailure::UnsafeHostPath => "Client configuration path is unsafe",
		ClientFailure::ServerIdentityUnavailable => "Stable server identity is unavailable",
		ClientFailure::RemoteMutationUnsupported =>
			"Reset-card operations require a local pinned profile",
		ClientFailure::LocalTransportDisabled => "Local daemon transport is disabled",
		ClientFailure::RemoteTransportDisabled => "Remote daemon transport is disabled",
		ClientFailure::LocalTransportUnsupported => "Local daemon transport is unsupported",
		ClientFailure::UnsafeLocalEndpoint => "Local daemon endpoint is unsafe",
		ClientFailure::LocalPeerIdentityUnavailable => "Local daemon identity is unavailable",
		ClientFailure::LocalPeerUidMismatch => "Local daemon peer UID does not match",
		ClientFailure::ProtocolDisconnected | ClientFailure::ProtocolTimeout => "Restart Decodex.",
		ClientFailure::ServiceVersionMismatch =>
			"The app and service use different protocol versions.",
		ClientFailure::ServerIdentityMismatch => "Stable server identity does not match",
		ClientFailure::ProtocolMalformed => "Daemon response is malformed",
		ClientFailure::ProtocolViolation => "Daemon protocol ordering was refused",
		ClientFailure::ProtocolBackpressure => "Daemon message allowance was exhausted",
		ClientFailure::ApplicationAcceptanceUnknown => "Application command acceptance is unknown",
	}
}

const fn input_error_label(error: ConversationInputError) -> &'static str {
	match error {
		ConversationInputError::Offline => "Conversations are offline.",
		ConversationInputError::Busy => "Wait for the current command result.",
		ConversationInputError::InvalidMessage => "Message exceeds the supported limit.",
		ConversationInputError::NoSelection => "Select a conversation first.",
		ConversationInputError::NotReady => "Wait for this conversation to reconnect.",
		ConversationInputError::NotInterruptible => "The selected turn is not running.",
		ConversationInputError::IdentityUnavailable => "A command identity could not be created.",
		ConversationInputError::WorkingDirectoryUnavailable => "Working directory unavailable.",
	}
}

fn connection_requires_recovery(previous: ConnectionView, next: ConnectionView) -> bool {
	match (previous, next) {
		(
			ConnectionView::Online { generation: before, .. },
			ConnectionView::Online { generation: after, .. },
		) => before != after,
		(ConnectionView::Online { .. }, _) => true,
		(
			_,
			ConnectionView::Incompatible(_)
			| ConnectionView::Quarantined { .. }
			| ConnectionView::ShuttingDown
			| ConnectionView::Stopped,
		) => previous != next,
		_ => false,
	}
}

#[test]
fn online_cursor_progress_does_not_invalidate_the_conversation() {
	let online =
		|generation, cursor| ConnectionView::Online { generation, applied: Some(Cursor(cursor)) };

	assert!(!connection_requires_recovery(online(1, 10), online(1, 11)));
	assert!(connection_requires_recovery(online(1, 10), online(2, 11)));
	assert!(connection_requires_recovery(online(1, 10), ConnectionView::Stopped));
}

#[test]
fn connection_progress_is_not_a_disconnect_and_terminal_startup_failures_are_actionable() {
	let connecting = ConnectionView::Connecting { attempt: 1 };
	let retrying =
		ConnectionView::OfflineRetrying { next_attempt: 2, delay: Duration::from_millis(100) };
	let retry = ConnectionView::Connecting { attempt: 2 };
	let online = ConnectionView::Online { generation: 1, applied: None };

	for (before, after) in [(connecting, retrying), (retrying, retry), (retry, online)] {
		assert!(!connection_requires_recovery(before, after));
	}

	assert!(connection_requires_recovery(online, retrying));

	for terminal in [
		ConnectionView::Stopped,
		ConnectionView::Incompatible(CompatibilityReason::InvalidEndpoint),
		ConnectionView::Quarantined {
			reason: QuarantineReason::StableServerIdentity,
			recovery: QuarantineRecovery::OperatorRequired,
		},
	] {
		assert!(connection_requires_recovery(connecting, terminal));
		assert!(!connection_requires_recovery(terminal, terminal));
	}
}

fn publish_views(
	shell: &WeakEntity<Shell>,
	first: Option<ConnectionView>,
	views: &mut UnboundedReceiver<ConnectionView>,
	cx: &mut App,
) {
	let batch = first.into_iter().chain(iter::from_fn(|| views.try_recv().ok()));
	let _ = shell.update(cx, |shell, cx| shell.apply_connection_views(batch, cx));
}

fn poll_controllers(shell: &WeakEntity<Shell>, cx: &mut AsyncApp) {
	let _ = shell.update(cx, |shell, cx| {
		shell.poll_account_login(cx);
		shell.poll_reset_cards(cx);
		shell.settings.update(cx, |settings, cx| settings.poll_components(cx));

		let accounts = shell.accounts_controller.snapshot();

		if let Some(selected) = &shell.account_profile.selected {
			if let Some(account) = accounts.accounts.iter().find(|a| &a.account_id == selected) {
				shell
					.account_profile_controller
					.select_at_revision(account.account_id.clone(), account.account_revision);
			} else {
				shell.account_profile_controller.close();
			}
		}

		let account_profile = shell.account_profile_controller.snapshot();
		let desktop_settings = shell.desktop_settings.snapshot();
		let auto_recap = shell.settings.read(cx).automatic_recaps_enabled()
			&& shell.selected == Destination::Agent
			&& matches!(shell.connection, ConnectionView::Online { .. });

		shell.agent.update(cx, |s, cx| s.poll_automatic_recap(auto_recap, cx));

		let health = shell.health_query.snapshot();

		if shell.selected == Destination::Conversations
			&& shell.pending_submission.is_none()
			&& shell.last_provider_sync.is_none_or(|last| last.elapsed() >= Duration::from_secs(60))
			&& shell.conversations.refresh_all().is_ok()
		{
			shell.last_provider_sync = Some(std::time::Instant::now());
		}

		let quick = shell.conversations.snapshot();
		let history = shell.history_pager.as_ref().map(HistoryPager::snapshot);

		if accounts != shell.accounts {
			shell.accounts = accounts;

			cx.notify();
		}

		if let Some((id, _, _)) = &shell.pending_account_logout
			&& !shell.accounts.accounts.iter().any(|account| shell.account_logout_armed(account))
		{
			if shell.account_status_target.as_ref() == Some(id) {
				shell.account_status = None;
			}

			shell.pending_account_logout = None;

			cx.notify();
		}

		if account_profile != shell.account_profile {
			if account_profile.load != AccountProfileLoadState::Loading {
				shell.record_account_activity(account_profile.clone());
			}

			shell.account_profile = account_profile;

			cx.notify();
		}

		shell.poll_menu_accounts(cx);
		shell.refresh_expanded_activity(shell.settings.read(cx).prepares_menu_bar_accounts());

		if desktop_settings != shell.desktop_settings_snapshot {
			shell.desktop_settings_snapshot = desktop_settings;

			shell.settings.update(cx, SettingsSurface::synchronize);
			cx.notify();
		}
		if health != shell.health {
			shell.health = health;

			cx.notify();
		}
		if quick != shell.quick || history != shell.history {
			shell.synchronize_conversations(cx);
			shell.reconcile_pending_submission(cx);
			cx.notify();
		}
	});
}

fn compact_identity(value: &str) -> String {
	let prefix = value.chars().take(8).collect::<String>();

	if value.chars().count() > 8 { format!("{prefix}…") } else { prefix }
}

fn adjacent_conversation_index(current: Option<usize>, len: usize, delta: isize) -> Option<usize> {
	let last = len.checked_sub(1)?;

	Some(current.unwrap_or(0).saturating_add_signed(delta).min(last))
}

fn floating_window_controls(
	shell: &Shell,
	presentation: &ConnectionPresentation,
	workspace_ready: bool,
	window: &Window,
	cx: &mut Context<Shell>,
) -> AnyElement {
	shell.titlebar.begin_frame();

	let top = window_chrome::controls_top(window);

	gpui::div()
		.when(workspace_ready, |header| {
			let performance = shell.performance.clone();

			header.on_children_prepainted(move |bounds, window, cx| {
				if let [leading, trailing, ..] = bounds.as_slice() {
					let center = f32::from(window.viewport_size().width) / 2.;
					let half = (center - f32::from(leading.right()) - 12.)
						.min(f32::from(trailing.left()) - center - 12.)
						.max(0.);

					performance.update(cx, |island, cx| island.set_available_width(half * 2., cx));
				}
			})
		})
		.id("floating-window-controls")
		.debug_selector(|| "window-drag-region".into())
		.occlude()
		.role(Role::Navigation)
		.aria_label("Window controls")
		.absolute()
		.top_0()
		.left_0()
		.right_0()
		.h(gpui::px(WINDOW_CONTROLS_CLEARANCE))
		.px(gpui::px(CONTROL_MARGIN))
		.pt(gpui::px(top))
		.flex()
		.items_start()
		.justify_between()
		.window_control_area(WindowControlArea::Drag)
		.when(!cfg!(target_os = "macos"), |header| {
			header.on_mouse_down(MouseButton::Left, |_, window, cx| {
				window.start_window_move();
				cx.stop_propagation();
			})
		})
		.child(
			ui_theme::titlebar_group()
				.debug_selector(|| "leading-titlebar-controls".into())
				.gap(gpui::px(ACTION_GROUP_GAP))
				// Extend the backing around the fixed AppKit controls without moving either set of
				// buttons.
				.ml(gpui::px(-CONTROL_INSET))
				.pl(gpui::px(NATIVE_WINDOW_CONTROLS_RESERVE + CONTROL_INSET))
				.when(workspace_ready, |leading| {
					leading.child(agent_panel_control(shell, 0, window, cx)).child(
						ui_theme::inline_action_group()
							.child(shell.navigation_control(false, cx))
							.child(shell.navigation_control(true, cx)),
					)
				}),
		)
		.when(workspace_ready, |header| {
			header.child(topbar_controls(shell, presentation, window, cx)).child(
				gpui::div()
					.absolute()
					.top(gpui::px(top))
					.left_0()
					.right_0()
					.flex()
					.justify_center()
					.child(shell.performance.clone()),
			)
		})
		.child(shell.titlebar.sync())
		.into_any_element()
}

fn topbar_controls(
	shell: &Shell,
	presentation: &ConnectionPresentation,
	window: &Window,
	cx: &mut Context<Shell>,
) -> AnyElement {
	let left_sidebar_visible = shell.left_sidebar_visible;
	let inspector_visible = shell.inspector_visible;
	let settings_index = Destination::ALL
		.iter()
		.position(|destination| *destination == Destination::Settings)
		.expect("Settings destination");

	ui_theme::titlebar_group()
		.debug_selector(|| "trailing-titlebar-controls".into())
		.text_size(typography::text_size(11.0))
		.when(shell.selected == Destination::Agent, |controls| {
			// Keep global controls in place while their data is loading.
			controls
				.child(agent_panel_control(shell, 1, window, cx))
				.child(agent_panel_control(shell, 2, window, cx))
		})
		.when(shell.selected == Destination::Conversations, |controls| {
			controls.child(topbar_sessions_toggle(shell, left_sidebar_visible, cx))
		})
		.when(shell.selected == Destination::Conversations, |controls| {
			controls.child(topbar_inspector_toggle(shell, inspector_visible, cx))
		})
		.when(
			matches!(shell.selected, Destination::Agent | Destination::Conversations),
			|controls| {
				controls.child(
					gpui::div()
						.debug_selector(|| "titlebar-control-divider".into())
						.w(gpui::px(1.))
						.h(gpui::px(CHROME_CONTROL_SIZE / 2.))
						.flex_none()
						.bg(ui_theme::rgb(WB_TEXT).opacity(0.16)),
				)
			},
		)
		.child(shell.render_status_toggle(presentation, cx))
		.child(
			ui_theme::titlebar_button()
				.id("open-settings")
				.debug_selector(|| "open-settings".into())
				.role(Role::Button)
				.aria_label("Open settings")
				.hover_hint("Settings (Command-,)")
				.key_context("Destination")
				.track_focus(&shell.destination_focus[settings_index])
				.on_action(cx.listener(Shell::focus_next))
				.on_action(cx.listener(Shell::focus_previous))
				.on_action(cx.listener(Shell::activate_destination))
				.border_1()
				.border_color(ui_theme::rgba(0x00000000))
				.bg(
					if matches!(
						shell.selected,
						Destination::Settings | Destination::Accounts | Destination::Health
					) {
						ui_theme::rgba(0xffffff0a)
					} else {
						ui_theme::rgba(0x00000000)
					},
				)
				.text_color(
					if matches!(
						shell.selected,
						Destination::Settings | Destination::Accounts | Destination::Health
					) {
						ui_theme::rgb(WB_TEXT)
					} else {
						ui_theme::rgb(WB_TEXT_MUTED)
					},
				)
				.occlude()
				.cursor_pointer()
				.hover(|element| {
					element
						.bg(ui_theme::rgba(crate::ui_theme::HOVER_FILL))
						.text_color(ui_theme::rgb(WB_TEXT))
				})
				.active(|element| element.bg(ui_theme::rgba(PRESSED_FILL)))
				.focus_visible(|element| element.border_color(ui_theme::rgba(0x8baaf780)))
				.on_mouse_down(MouseButton::Left, |_, window, cx| {
					window.prevent_default();
					cx.stop_propagation();
				})
				.on_click(cx.listener(|shell, _, _, cx| {
					shell.open_settings(Destination::Settings, cx);
				}))
				.relative()
				.child(shell.titlebar.bordered_control(1.))
				.child(workspace_symbols::icon(workspace_symbols::Symbol::Settings))
				.smooth(),
		)
		.into_any_element()
}

fn agent_panel_control(
	shell: &Shell,
	index: usize,
	window: &Window,
	cx: &Context<Shell>,
) -> AnyElement {
	let (active, enabled) = if index == 0 && shell.selected != Destination::Agent {
		(shell.left_sidebar_visible, true)
	} else {
		shell.agent.read(cx).workspace_panels(window)[index]
	};
	let label = match (index, enabled) {
		(0, _) => shortcuts::hint("Toggle sidebar", &ToggleSidebar, cx),
		(1, true) => shortcuts::hint("Toggle Dock", &ToggleGraph, cx),
		(2, _) => shortcuts::hint("Toggle collaboration", &ToggleInspector, cx),
		(1, false) => "Dock unavailable".into(),
		_ => "Panel unavailable".into(),
	};
	let activate = move |s: &mut Shell, window: &mut Window, cx: &mut Context<Shell>| match index {
		0 => s.toggle_sidebar(&ToggleSidebar, window, cx),
		1 => s.agent.update(cx, AgentSurface::toggle_workspace_graph),
		_ => s.toggle_inspector(&ToggleInspector, window, cx),
	};

	ui_theme::titlebar_button()
		.id(("agent-panel-control", index))
		.debug_selector(move || format!("agent-panel-control-{index}"))
		.role(Role::Button)
		.when(enabled, |el| el.tab_index(0))
		.aria_label(label.clone())
		.aria_expanded(active)
		.hover_hint(label)
		.when(active && matches!(index, 0 | 2), |el| el.bg(ui_theme::rgba(0xffffff0c)))
		.when(!enabled, |el| el.opacity(0.35))
		.when(enabled, |el| {
			el.cursor_pointer().hover(|el| el.bg(ui_theme::rgba(ui_theme::HOVER_FILL)))
		})
		.occlude()
		.on_mouse_down(MouseButton::Left, |_, window, cx| {
			window.prevent_default();
			cx.stop_propagation();
		})
		.on_click(cx.listener(move |s, _, window, cx| {
			if enabled {
				activate(s, window, cx);
			}
		}))
		.on_key_down(cx.listener(move |s, event: &KeyDownEvent, window, cx| {
			if enabled
				&& !event.is_held
				&& ["enter", "space"].contains(&event.keystroke.key.as_str())
			{
				activate(s, window, cx);

				cx.stop_propagation();
			}
		}))
		.relative()
		.child(shell.titlebar.control())
		.child(
			gpui::div()
				.flex()
				.opacity(if active { 1. } else { 0.55 })
				.child(AgentSurface::panel_glyph(index)),
		)
		.smooth()
		.enabled(enabled)
		.into_any_element()
}

fn health_presentation(snapshot: &HealthSnapshot) -> HealthPresentation {
	match snapshot.load {
		HealthLoadState::NeverRequested => HealthPresentation {
			label: "No report yet",
			detail: "Run a check to inspect local services.",
			tone: Tone::Neutral,
		},
		HealthLoadState::Loading =>
			HealthPresentation { label: "Running checks…", detail: "", tone: Tone::Info },
		HealthLoadState::Ready => {
			let core_statuses = HEALTH_CORE_COMPONENTS.map(|component| {
				snapshot
					.report
					.as_ref()
					.and_then(|report| report.check(component))
					.map(|check| check.status)
			});

			if core_statuses.iter().all(|status| *status == Some(DoctorStatus::Ready)) {
				if !diagnostics::issues(snapshot).is_empty() {
					return HealthPresentation {
						label: "Some features need attention",
						detail: "Review the issue below.",
						tone: Tone::Warning,
					};
				}

				HealthPresentation {
					label: "Local services are ready",
					detail: "",
					tone: Tone::Success,
				}
			} else if core_statuses.iter().any(|status| {
				matches!(status, Some(DoctorStatus::Unavailable(issue))
					if !matches!(issue, DoctorIssue::NotProbed | DoctorIssue::Disabled))
			}) {
				HealthPresentation {
					label: "A local service needs attention",
					detail: "Review the issue below.",
					tone: Tone::Error,
				}
			} else {
				HealthPresentation {
					label: "Some local checks are incomplete",
					detail: "Check again to update the report.",
					tone: Tone::Warning,
				}
			}
		},
		HealthLoadState::Offline => HealthPresentation {
			label: "Cannot connect to local services",
			detail: "Restart Decodex, then check again.",
			tone: Tone::Warning,
		},
		HealthLoadState::Stale => HealthPresentation {
			label: "Report needs an update",
			detail: "Connection changed. Check again.",
			tone: Tone::Warning,
		},
		HealthLoadState::Refused => HealthPresentation {
			label: "Could not update the report",
			detail: "Check again to retry.",
			tone: Tone::Error,
		},
	}
}

fn component_label(component: DoctorComponent) -> &'static str {
	match component {
		DoctorComponent::Configuration => "Configuration",
		DoctorComponent::ProductStore => "Product store",
		DoctorComponent::Conversation => "Conversation",
		DoctorComponent::Protocol => "Protocol",
		DoctorComponent::ProtocolVersion => "Protocol version",
		DoctorComponent::ServerIdentity => "Server identity",
		DoctorComponent::SharedCodexHome => "Shared Codex home",
		DoctorComponent::AppServerCapability(capability) => match capability {
			AppServerCapability::Initialize => "App-server connection",
			AppServerCapability::AccountRead => "Account status",
			AppServerCapability::ThreadList => "Conversation list",
			AppServerCapability::ThreadRead => "Conversation metadata",
			AppServerCapability::ThreadArchive => "Conversation archiving",
			AppServerCapability::PaginatedHistory => "Saved history pages",
			AppServerCapability::NativeCollaboration => "Multi-agent collaboration",
			AppServerCapability::ThreadSearch => "Conversation search",
		},
		DoctorComponent::BlobIntegrity => "Storage integrity",
		DoctorComponent::CredentialVault => "Credential vault",
		DoctorComponent::PluginReadiness => "Codex plugins",
	}
}

fn component_presentation(status: Option<DoctorStatus>) -> HealthPresentation {
	match status {
		Some(DoctorStatus::Ready) =>
			HealthPresentation { label: "Ready", detail: "", tone: Tone::Success },
		Some(DoctorStatus::Unavailable(DoctorIssue::Disabled))
		| Some(DoctorStatus::Unknown(DoctorIssue::Disabled)) => HealthPresentation {
			label: "Disabled",
			detail: "Optional feature disabled.",
			tone: Tone::Neutral,
		},
		Some(DoctorStatus::Unavailable(DoctorIssue::NotProbed))
		| Some(DoctorStatus::Unknown(DoctorIssue::NotProbed)) => HealthPresentation {
			label: "Not checked",
			detail: "No active check performed.",
			tone: Tone::Neutral,
		},
		Some(DoctorStatus::Unknown(DoctorIssue::Plugin)) => HealthPresentation {
			label: "Not checked",
			detail: "Decodex could not read the Codex plugin list.",
			tone: Tone::Neutral,
		},
		Some(DoctorStatus::Unavailable(issue)) => HealthPresentation {
			label: "Unavailable",
			detail: doctor_issue_detail(issue),
			tone: Tone::Error,
		},
		Some(DoctorStatus::Unknown(issue)) => HealthPresentation {
			label: "Not verified",
			detail: doctor_issue_detail(issue),
			tone: Tone::Warning,
		},
		None => HealthPresentation { label: "No report", detail: "", tone: Tone::Neutral },
	}
}

fn doctor_issue_detail(issue: DoctorIssue) -> &'static str {
	match issue {
		DoctorIssue::Authentication => "Sign-in unconfirmed.",
		DoctorIssue::Plugin => "Codex could not confirm that EGM is enabled.",
		DoctorIssue::ConfigurationMissing => "Configuration missing.",
		DoctorIssue::ConfigurationMalformed => "Invalid configuration.",
		DoctorIssue::ConfigurationVersion => "Configuration version unsupported.",
		DoctorIssue::DatabaseNotConfigured => "Local database not configured.",
		DoctorIssue::DatabaseMalformedConfig => "Invalid database configuration.",
		DoctorIssue::DatabaseUnreachable => "Local database unavailable.",
		DoctorIssue::DatabaseIncompatible => "Local database version incompatible.",
		DoctorIssue::UnsafeDatabaseAuthority => "The database retains unsafe authority.",
		DoctorIssue::ProtocolDisconnected => "Service disconnected.",
		DoctorIssue::ProtocolVersionMismatch => "Protocol versions incompatible.",
		DoctorIssue::ServerIdentityMismatch => "Server identity mismatch.",
		DoctorIssue::ServerIdentityUnavailable => "Server identity unavailable.",
		DoctorIssue::UnsafeHostPath => "Required path failed safety checks.",
		DoctorIssue::Integrity => "Storage integrity unconfirmed.",
		DoctorIssue::Simulation => "The test with temporary data failed.",
		DoctorIssue::NotProbed => "No active check performed.",
		DoctorIssue::Disabled => "Optional feature disabled.",
	}
}

fn refresh_control(
	focus: FocusHandle,
	can_refresh: bool,
	window: &Window,
	cx: &mut Context<Shell>,
) -> AnyElement {
	let button = if can_refresh {
		ui_theme::settings_primary_button("health-refresh", "Run checks")
	} else {
		ui_theme::settings_button_base("health-refresh", "Run checks").opacity(0.5)
	};

	button
		.aria_label("Run diagnostic checks")
		.hover_hint("Run diagnostics")
		.tab_index(if can_refresh { 0 } else { -1 })
		.border_color(if can_refresh && focus.is_focused(window) {
			ui_theme::rgb(WB_BLUE)
		} else {
			ui_theme::rgba(0xffffff16)
		})
		.when(can_refresh, |element| {
			element
				.key_context("HealthRefresh")
				.track_focus(&focus)
				.on_action(cx.listener(Shell::focus_next))
				.on_action(cx.listener(Shell::focus_previous))
				.on_action(cx.listener(Shell::refresh_health))
				.on_click(cx.listener(|shell, _, _, cx| shell.request_health_refresh(cx)))
				.cursor_pointer()
		})
		.smooth()
		.into_any_element()
}

fn destination_header(
	selected: Destination,
	health: &HealthSnapshot,
	refresh_focus: FocusHandle,
	window: &Window,
	cx: &mut Context<Shell>,
) -> AnyElement {
	let title = gpui::div()
		.id("destination-heading")
		.role(Role::Heading)
		.aria_level(1)
		.aria_label(format!("{} workspace", selected.label()))
		.flex()
		.flex_col()
		.gap_1()
		.child(
			gpui::div()
				.text_size(typography::text_size(HEADING_SIZE))
				.font_weight(FontWeight::SEMIBOLD)
				.text_color(ui_theme::rgb(WB_TEXT))
				.child(selected.label()),
		);
	let header = gpui::div()
		.h(gpui::px(64.0))
		.min_h(gpui::px(64.0))
		.px_6()
		.flex()
		.items_center()
		.justify_between()
		.border_b_1()
		.border_color(ui_theme::rgba(0xffffff0d))
		.bg(ui_theme::rgba(0x00000014))
		.child(title);

	if selected == Destination::Health {
		header
			.child(refresh_control(refresh_focus, health.can_refresh, window, cx))
			.into_any_element()
	} else {
		header.into_any_element()
	}
}

fn placeholder_content(selected: Destination) -> AnyElement {
	gpui::div()
		.flex_1()
		.min_h_0()
		.p_7()
		.flex()
		.items_start()
		.justify_center()
		.child(
			gpui::div()
				.w_full()
				.max_w(gpui::px(760.0))
				.p_6()
				.flex()
				.flex_col()
				.gap_3()
				.rounded(gpui::px(14.0))
				.border_1()
				.border_color(ui_theme::rgba(0xffffff10))
				.bg(ui_theme::rgba(SURFACE_RAISED_MATERIAL))
				.child(
					gpui::div()
						.font_family(typography::text_family())
						.text_size(typography::text_size(11.0))
						.text_color(ui_theme::rgb(WB_ACCENT))
						.child("Not available yet"),
				)
				.child(
					gpui::div()
						.text_size(typography::text_size(18.0))
						.font_weight(FontWeight::SEMIBOLD)
						.text_color(ui_theme::rgb(WB_TEXT))
						.child(selected.label()),
				)
				.child(
					gpui::div()
						.text_size(typography::text_size(11.0))
						.line_height(typography::text_size(17.0))
						.text_color(ui_theme::rgb(WB_TEXT_MUTED))
						.child(selected.description()),
				),
		)
		.into_any_element()
}

fn account_pool_rows(shell: &Shell, cx: &mut Context<Shell>) -> Vec<AnyElement> {
	let snapshot = &shell.accounts;

	snapshot
		.accounts
		.iter()
		.enumerate()
		.map(|(index, account)| {
			let account_state = account_feedback::for_account(shell, account);
			let plan = account_activity::current_result(shell, account)
				.and_then(account_activity::plan)
				.cloned();
			let row = account_pool_row(
				account,
				AccountRowPresentation {
					reset_fill: shell.reset_fill_for(account),
					feedback:
						(if shell.account_login_target.as_ref() == Some(&account.account_id) {
							account_login_feedback(shell).filter(|feedback| {
								feedback.tone != Tone::Success || account_state.is_none()
							})
						} else {
							None
						})
						.or_else(|| {
							(shell.account_status_target.as_ref() == Some(&account.account_id))
								.then(|| account_operation_feedback(shell))
								.flatten()
						})
						.or_else(|| deferred_codex_switch_feedback(shell, account))
						.or(account_state),
					email: shell.account_emails.get(account),
					plan,
					quotas: shell.account_quota_windows(account),
					controls_busy: snapshot.controls_busy(),
					index,
					expanded: shell.expanded_accounts.contains(&account.account_id),
					routing_revision: snapshot.routing.as_ref().map(|routing| routing.revision),
					codex_switch: shell.codex_switch_control(account),
					can_manage: snapshot.can_manage && !snapshot.controls_busy(),
					show_reorder_handle: (snapshot.can_manage || snapshot.controls_busy())
						&& snapshot.routing.is_some()
						&& snapshot.accounts.len() > 1,
					login_available: shell.account_login.is_some()
						&& shell.account_login_task.is_none(),
					logout_pending: shell.account_logout_armed(account),
				},
				cx,
			);
			let target = account.account_id.clone();

			ui_theme::settings_panel(row)
				.id(("account-card", index))
				.flex_none()
				.group(SharedString::from(format!("account-card-{index}")))
				.debug_selector(move || format!("account-card-{index}"))
				.w_full()
				.px_0()
				.rounded(gpui::px(12.))
				.overflow_hidden()
				.when(snapshot.can_manage, |row| {
					row.drag_over::<AccountDrag>(|style, _, _, _| {
						style.bg(ColorScheme::current().usage_chart_ink().opacity(0.16))
					})
					.on_drop(cx.listener(
						move |s, drag: &AccountDrag, _, cx| s.drop_account(drag, &target, cx),
					))
				})
				.flex()
				.flex_col()
				.children(
					account_login_replacement(shell, account, cx)
						.map(|prompt| prompt.px_3().pb_2().text_size(typography::text_size(12.))),
				)
				.child(ui_motion::settings_disclosure(
					SharedString::from(format!(
						"account-expansion-{}",
						account.account_id.as_str()
					)),
					shell.expanded_accounts.contains(&account.account_id),
					|| {
						gpui::div()
							.w_full()
							.px(gpui::px(12.))
							.pb(gpui::px(10.))
							.flex()
							.flex_col()
							.gap(gpui::px(8.))
							.children(account_activity::panel(shell, account))
							.children(reset_cards::row(shell, account, cx))
							.into_any_element()
					},
				))
				.into_any_element()
		})
		.collect()
}

fn account_login_replacement(
	shell: &Shell,
	account: &AccountDto,
	cx: &mut Context<Shell>,
) -> Option<Div> {
	let prompt =
		shell.accounts.replacement.as_ref().filter(|prompt| prompt.target == account.account_id)?;
	let target = prompt.target.clone();
	let confirmation = prompt.confirmation.clone();
	let can_replace = shell.accounts.can_switch_codex && codex_switch_available(account);
	let replace =
		account_settings_button("replace-shared-login", "Replace sign-in and switch", can_replace)
			.max_w_full()
			.when(can_replace, |button| {
				button.on_click(cx.listener(move |shell, _, _, cx| {
					shell.switch_codex_account(&target, Some(confirmation.clone()), cx);
				}))
			});
	let cancel = account_settings_button("cancel-shared-login", "Cancel", true).on_click(
		cx.listener(|shell, _, _, cx| {
			shell.accounts_controller.cancel_shared_login_replacement();
			shell.synchronize_accounts();
			cx.notify();
		}),
	);

	Some(
		gpui::div()
			.w_full()
			.min_w_0()
			.flex()
			.flex_col()
			.gap(gpui::px(6.))
			.line_height(typography::text_size(16.))
			.child(format!(
				"Codex is signed in as {} outside Decodex. Replace this local sign-in with {}?",
				prompt.source_label.as_str(),
				account.alias.as_str()
			))
			.child(gpui::div().flex().flex_wrap().gap(gpui::px(6.)).child(replace).child(cancel)),
	)
}

fn account_operation_feedback(shell: &Shell) -> Option<Feedback> {
	if shell.accounts.replacement.is_some() {
		return None;
	}

	if let Some(message) = &shell.account_status {
		return Some(if shell.pending_account_logout.is_some() {
			Feedback::info(message.to_string())
		} else {
			Feedback::error(message.to_string())
		});
	}
	if let Some(rejection) = shell.accounts.rejection {
		return Some(Feedback::error(account_rejection_label(rejection)));
	}

	match shell.accounts.command {
		AccountCommandState::OutcomeUnknown | AccountCommandState::CodexSwitchUnconfirmed =>
			account_command_label(shell.accounts.command).map(Feedback::warning),
		AccountCommandState::Refused =>
			account_command_label(shell.accounts.command).map(Feedback::error),
		_ => None,
	}
}

fn deferred_codex_switch_feedback(shell: &Shell, account: &AccountDto) -> Option<Feedback> {
	if shell.accounts.replacement.as_ref().is_some_and(|prompt| prompt.target == account.account_id)
		|| shell.accounts.pending_codex_switch.is_some()
	{
		return None;
	}

	let DeferredCodexAccountSwitchState::Blocked { reason } =
		shell.accounts.deferred_switch_for(&account.account_id)?
	else {
		return None;
	};

	Some(Feedback::error(match reason {
		AccountCommandRejectionDto::AuthSourceAccountUnknown =>
			"Codex uses a sign-in outside Decodex. Click the switch button to review it.",
		_ => account_rejection_label(*reason),
	}))
}

fn account_list_feedback(snapshot: &AccountsSnapshot) -> Option<Feedback> {
	match snapshot.load {
		AccountsLoadState::Ready => None,
		AccountsLoadState::NeverRequested | AccountsLoadState::Loading =>
			snapshot.accounts.is_empty().then(|| Feedback::info("Loading accounts…")),
		AccountsLoadState::Offline => Some(Feedback::warning("Account service offline.")),
		AccountsLoadState::Stale =>
			Some(Feedback::warning("Account data may be out of date. Reopen Accounts to refresh.")),
		AccountsLoadState::Unavailable =>
			Some(Feedback::warning("Accounts unavailable. Reopen Accounts to retry.")),
		AccountsLoadState::Refused =>
			Some(Feedback::error("Invalid account response. Reopen Accounts to retry.")),
	}
}

fn account_login_feedback(shell: &Shell) -> Option<Feedback> {
	if let Some(message) = &shell.account_login_error {
		return Some(match message.as_ref() {
			"Cancelling sign-in…" => Feedback::info(message.to_string()),
			"Sign-in code copied." | "Sign-in link copied." =>
				Feedback::success(message.to_string()),
			_ => Feedback::error(message.to_string()),
		});
	}

	let status = shell.account_login_status.as_ref()?;
	let message = account_login_status_label(status);

	Some(match status.state {
		AccountLoginState::Failed
			if status.failure == Some(decodex_protocol::AccountLoginFailure::OutcomeUnknown) =>
			Feedback::warning(message),
		AccountLoginState::Failed => Feedback::error(message),
		AccountLoginState::Completed => Feedback::success(message),
		AccountLoginState::Cancelled => Feedback::neutral(message),
		_ => Feedback::info(message),
	})
}

fn accounts_content(shell: &Shell, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
	let snapshot = &shell.accounts;
	let has_accounts = !snapshot.accounts.is_empty();
	let show_management = has_accounts
		&& matches!(snapshot.load, AccountsLoadState::Ready | AccountsLoadState::Loading);
	let operation_feedback = account_operation_feedback(shell)
		.filter(|_| {
			shell.account_status_target.as_ref().is_none_or(|target| {
				!snapshot.accounts.iter().any(|account| &account.account_id == target)
			})
		})
		.and_then(|feedback| ui_feedback::inline_feedback("account-global-warning", "", &feedback));

	gpui::div()
		.flex_1()
		.min_h_0()
		.px(gpui::px(SETTINGS_INSET))
		.pt(gpui::px(SETTINGS_GROUP_GAP))
		.pb(gpui::px(SETTINGS_INSET))
		.flex()
		.justify_center()
		.child(
			ui_theme::settings_sections()
				.max_w(gpui::px(SETTINGS_WIDTH))
				.min_h_0()
				.children(account_list_state(shell, cx))
				.when(show_management, |content| content.child(account_pool_header(shell, cx)))
				.when(!show_management && shell.account_login_task.is_some(), |content| {
					content.child(
						gpui::div().flex().justify_end().child(account_login_controls(shell, cx)),
					)
				})
				.children(operation_feedback)
				.children(account_login_progress(shell))
				.when(has_accounts, |content| {
					let scroll = window
						.use_keyed_state("account-list-scroll", cx, |_, _| ScrollHandle::new())
						.read(cx)
						.clone();

					content.child(
						account_feedback::list("account-list", &scroll)
							.debug_selector(|| "account-list".into())
							.flex_initial()
							.gap(gpui::px(8.))
							.children(account_pool_rows(shell, cx)),
					)
				})
				.when(show_management, |content| {
					content.child(
						ui_theme::settings_panel(
							shell.settings.update(cx, |settings, cx| settings.quota_control(cx)),
						)
						.flex_none(),
					)
				}),
		)
		.into_any_element()
}

fn account_list_state(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
	let has_accounts = !shell.accounts.accounts.is_empty();
	let panel = |row| Some(ui_theme::settings_panel(row).flex_none().into_any_element());
	let (title, detail, tone) = match shell.accounts.load {
		AccountsLoadState::Ready if has_accounts => return None,
		AccountsLoadState::Ready => {
			return panel(
				ui_theme::settings_row()
					.debug_selector(|| "accounts-empty".into())
					.gap_2()
					.child(workspace_symbols::icon_sized(
						workspace_symbols::Symbol::TeamMembers,
						14.,
					))
					.child(ui_theme::settings_label("No accounts added", ""))
					.when(
						shell.account_login.is_some() && shell.account_login_task.is_none(),
						|row| row.child(account_login_controls(shell, cx)),
					),
			);
		},
		AccountsLoadState::NeverRequested | AccountsLoadState::Loading => {
			let title = if has_accounts { "Refreshing accounts…" } else { "Loading accounts…" };

			return panel(
				ui_theme::settings_row()
					.debug_selector(|| "accounts-loading".into())
					.gap_2()
					.child(ui_loading::progress(title))
					.child(ui_theme::settings_label(title, "")),
			);
		},
		AccountsLoadState::Offline => (
			"Account service offline",
			"Decodex could not reach the account service.",
			Tone::Warning,
		),
		AccountsLoadState::Stale => (
			"Account list needs a refresh",
			"Reload accounts to see their current status.",
			Tone::Warning,
		),
		AccountsLoadState::Unavailable => (
			"Accounts unavailable",
			"The account service could not load your accounts.",
			Tone::Warning,
		),
		AccountsLoadState::Refused => (
			"Could not load accounts",
			"The account service returned an invalid response.",
			Tone::Error,
		),
	};
	let offline = shell.accounts.load == AccountsLoadState::Offline;
	let (id, label) = if offline {
		("accounts-open-diagnostics", "Open Diagnostics")
	} else {
		("accounts-retry", "Retry")
	};
	let recover = move |shell: &mut Shell, cx: &mut Context<Shell>| {
		if offline {
			shell.open_settings(Destination::Health, cx);
		} else {
			shell.accounts_controller.refresh();
			shell.synchronize_accounts();
			cx.notify();
		}
	};

	panel(
		ui_theme::settings_row()
			.debug_selector(|| "accounts-unavailable".into())
			.gap_2()
			.child(tone.icon())
			.child(ui_theme::settings_label(title, detail))
			.child(
				account_settings_button(id, label, true)
					.on_click(cx.listener(move |shell, _, _, cx| recover(shell, cx)))
					.on_key_down(cx.listener(move |shell, event: &KeyDownEvent, _, cx| {
						if !event.is_held
							&& ["enter", "space"].contains(&event.keystroke.key.as_str())
						{
							recover(shell, cx);

							cx.stop_propagation();
						}
					})),
			),
	)
}

fn account_login_controls(shell: &Shell, cx: &mut Context<Shell>) -> AnyElement {
	let busy = shell.account_login_task.is_some();
	let can_start = shell.account_login.is_some() && !busy;
	let copy_label =
		if shell.account_login_status.as_ref().is_some_and(|status| status.prompt.is_some()) {
			"Copy code"
		} else {
			"Copy link"
		};
	let mut actions = gpui::div()
		.id("account-login-controls")
		.debug_selector(|| "account-login-controls".into())
		.flex()
		.items_center()
		.gap_2();

	if !busy {
		for (id, label, method) in [
			("account-login-browser", "Add account", AccountLoginMethod::BrowserRedirect),
			("account-login-device", "Device code", AccountLoginMethod::DeviceCode),
		] {
			actions = actions.child(account_settings_button(id, label, can_start).when(
				can_start,
				|button| {
					button.on_click(cx.listener(move |shell, _, _, cx| {
						shell.start_account_enrollment(method, cx);
					}))
				},
			));
		}
	}
	if busy
		&& shell
			.account_login_status
			.as_ref()
			.is_some_and(|status| status.prompt.is_some() || status.authorization_url.is_some())
	{
		actions = actions
			.child(
				account_settings_button("account-login-copy", copy_label, true)
					.on_click(cx.listener(|shell, _, _, cx| shell.copy_account_login_value(cx))),
			)
			.child(
				account_settings_button("account-login-open", "Open sign-in page", true)
					.on_click(cx.listener(|shell, _, _, cx| shell.open_account_login_url(cx))),
			);
	}
	if busy {
		actions = actions.child(
			account_settings_button("account-login-cancel", "Cancel", true)
				.on_click(cx.listener(|shell, _, _, cx| shell.cancel_account_login(cx))),
		);
	}

	actions.into_any_element()
}

fn account_login_progress(shell: &Shell) -> Option<AnyElement> {
	let busy = shell.account_login_task.is_some();
	let prompt = shell
		.account_login_status
		.as_ref()
		.filter(|_| busy)
		.and_then(|status| status.prompt.as_ref())
		.map(|prompt| {
			(prompt.user_code.as_str().to_owned(), prompt.verification_url.as_str().to_owned())
		});
	let status = account_login_feedback(shell).filter(|_| {
		shell.account_login_target.as_ref().is_none_or(|target| {
			!shell.accounts.accounts.iter().any(|account| &account.account_id == target)
		})
	});

	if status.is_none() && prompt.is_none() {
		return None;
	}

	Some(
		gpui::div()
			.flex()
			.flex_col()
			.gap_1()
			.children(status.as_ref().and_then(|feedback| {
				ui_feedback::inline_feedback("account-login-feedback", "", feedback)
			}))
			.when_some(prompt, |details, (code, url)| {
				details.child(account_login_prompt(code, url)).child(
					gpui::div()
						.text_size(typography::text_size(10.5))
						.text_color(ui_theme::rgb(WB_TEXT_MUTED))
						.child("Use this code only for the sign-in you started in Decodex."),
				)
			})
			.into_any_element(),
	)
}

fn account_login_prompt(code: String, url: String) -> AnyElement {
	gpui::div()
		.pt_1()
		.flex()
		.items_center()
		.gap_2()
		.child(
			gpui::div()
				.font_family(typography::code_family())
				.text_size(typography::code_size(13.0))
				.text_color(ui_theme::rgb(WB_TEXT))
				.child(code),
		)
		.child(
			gpui::div()
				.max_w(gpui::px(360.0))
				.overflow_hidden()
				.whitespace_nowrap()
				.text_ellipsis()
				.font_family(typography::text_family())
				.text_size(typography::text_size(11.0))
				.text_color(ui_theme::rgb(WB_TEXT_FAINT))
				.child(url),
		)
		.into_any_element()
}

fn account_settings_button(id: &'static str, label: &'static str, enabled: bool) -> Stateful<Div> {
	let button = ui_theme::settings_button_base(id, label);

	if !enabled {
		return button.cursor_default().opacity(0.55).tab_index(-1);
	}

	let palette = ColorScheme::current();
	let ink = palette.usage_chart_ink();
	let button = button.cursor_pointer().focus_visible(move |style| style.border_color(ink));

	if matches!(id, "account-login-browser" | "replace-shared-login") {
		button
			.bg(ink)
			.border_color(ui_theme::rgba(0))
			.text_color(palette.on_usage_chart_ink())
			.hover(|style| style.opacity(0.9))
			.active(|style| style.opacity(0.8))
	} else {
		button
			.hover(|style| style.bg(ui_theme::rgba(ui_theme::HOVER_FILL)))
			.active(|style| style.bg(ui_theme::rgba(PRESSED_FILL)))
	}
}

fn account_login_status_label(status: &AccountLoginStatus) -> String {
	match status.state {
		AccountLoginState::OpeningBrowser => "Opening browser…".into(),
		AccountLoginState::RequestingCode => "Requesting sign-in code…".into(),
		AccountLoginState::WaitingForBrowser => "Finish sign-in in your browser.".into(),
		AccountLoginState::Installing => "Saving sign-in…".into(),
		AccountLoginState::Completed => "Signed in.".into(),
		AccountLoginState::Failed => status.failure.map_or_else(
			|| "Could not sign in. Try again.".into(),
			|failure| account_login_failure_message(failure).into(),
		),
		AccountLoginState::Cancelled => "Sign-in cancelled.".into(),
	}
}

fn account_login_failure_message(failure: decodex_protocol::AccountLoginFailure) -> &'static str {
	match failure {
		decodex_protocol::AccountLoginFailure::LoginFailed => "Sign-in failed. Try again.",
		decodex_protocol::AccountLoginFailure::DeviceAuthorizationRejected =>
			"Device sign-in rejected. Try another sign-in method.",
		decodex_protocol::AccountLoginFailure::LoginTimedOut
		| decodex_protocol::AccountLoginFailure::SessionNotFound => "Sign-in expired. Try again.",
		decodex_protocol::AccountLoginFailure::AccountMismatch =>
			"Sign-in belongs to a different account. Sign in with the original account.",
		decodex_protocol::AccountLoginFailure::AccountChanged =>
			"Account changed during sign-in. Start sign-in again.",
		decodex_protocol::AccountLoginFailure::RecoveryChanged =>
			"Account recovery changed. Check the account before signing in again.",
		decodex_protocol::AccountLoginFailure::AccountUnavailable =>
			"Account unavailable. Check its status before signing in again.",
		decodex_protocol::AccountLoginFailure::CredentialStoreUnavailable =>
			"Could not access saved sign-ins. Open Diagnostics.",
		decodex_protocol::AccountLoginFailure::ServiceUnavailable =>
			"Sign-in service unavailable. Restart Decodex to reconnect.",
		decodex_protocol::AccountLoginFailure::ProviderAlreadyEnrolled =>
			"Account already added. Choose another account on the sign-in page.",
		decodex_protocol::AccountLoginFailure::OutcomeUnknown =>
			"Sign-in unconfirmed. Check Accounts before retrying.",
		decodex_protocol::AccountLoginFailure::Busy => "Finish or cancel the current sign-in.",
	}
}

fn account_login_start(
	method: AccountLoginMethod,
	existing: Option<(EntityId, EntityRevision, Option<EntityId>)>,
) -> Result<AccountLoginStart, SharedString> {
	let next_entity = || {
		accounts::canonical_uuid_v4()
			.map_err(account_input_error_label)
			.and_then(|value| {
				EntityId::new(value).map_err(|_| "Invalid sign-in session. Try again.")
			})
			.map_err(SharedString::from)
	};
	let session_id = next_entity()?;
	let operation_id = next_entity()?;
	let command_identity = accounts::canonical_uuid_v4()
		.map_err(account_input_error_label)
		.map_err(SharedString::from)?;
	let idempotency_key = IdempotencyKey::new(format!("account-login/{command_identity}"))
		.map_err(|_| SharedString::from("Could not start sign-in. Try again."))?;
	let install_mode =
		if let Some((account_id, expected_revision, recovery_operation_id)) = existing {
			AccountLoginInstallMode::Reauthenticate {
				operation_id,
				account_id,
				expected_revision,
				recovery_operation_id,
				idempotency_key,
			}
		} else {
			AccountLoginInstallMode::Enroll {
				operation_id,
				account_id: next_entity()?,
				enabled: true,
				idempotency_key,
			}
		};
	let start = AccountLoginStart { session_id, method, install_mode };

	start.validate().map_err(|_| SharedString::from("Could not start sign-in. Try again."))?;

	Ok(start)
}

fn account_login_recovery_operation_id(account: &AccountDto) -> Option<EntityId> {
	account.unsettled_operation.as_ref().and_then(|operation| {
		(operation.kind == AccountOperationKindDto::Refresh
			&& operation.phase == AccountOperationPhaseDto::RecoveryRequired
			&& operation.recovery_code.as_ref().is_some_and(|code| {
				matches!(
					code.as_str(),
					"provider_refresh_rejected"
						| "provider_refresh_ambiguous"
						| "provider_refresh_outcome_unknown"
						| "provider_access_rejected_after_refresh"
				)
			}))
		.then(|| operation.operation_id.clone())
	})
}

fn account_needs_login(account: &AccountDto) -> bool {
	account.observed_state == AccountObservedStateDto::AuthFailed
		|| account.lifecycle_readiness == AccountLifecycleReadinessDto::CredentialAbsent
		|| account.lifecycle_readiness == AccountLifecycleReadinessDto::Tombstoned
		|| account_login_recovery_operation_id(account).is_some()
}

fn account_readiness_status(account: &AccountDto) -> &'static str {
	match account
		.unsettled_operation
		.as_ref()
		.and_then(|operation| operation.recovery_code.as_ref())
		.map(WireText::as_str)
	{
		Some("provider_refresh_rejected") => "Refresh rejected. Sign in again",
		Some("provider_refresh_ambiguous" | "provider_refresh_outcome_unknown") =>
			"Refresh unconfirmed. Sign in again",
		Some("provider_access_rejected_after_refresh") => "Sign in again",
		_ => account_readiness_label(account.lifecycle_readiness),
	}
}

fn account_pool_row(
	account: &AccountDto,
	presentation: AccountRowPresentation,
	cx: &mut Context<Shell>,
) -> AnyElement {
	let AccountRowPresentation { index, .. } = presentation;
	let summary = account_pool_summary(account, presentation.clone(), cx);
	let activity_id = account.account_id.clone();

	gpui::div()
		.id(("account-row", index))
		.w_full()
		.px(gpui::px(12.0))
		.py(gpui::px(6.0))
		.flex()
		.flex_col()
		.gap(gpui::px(6.0))
		.relative()
		.cursor_pointer()
		.on_click(cx.listener(move |shell, _, _, cx| {
			shell.toggle_account_activity(activity_id.clone(), cx);
		}))
		.child(summary)
		.children(presentation.feedback.as_ref().and_then(|feedback| {
			let selector = if account_needs_login(account) {
				"account-login-warning"
			} else {
				"account-warning"
			};

			ui_feedback::inline_feedback(
				format!("account-feedback-{}", account.account_id.as_str()),
				"",
				feedback,
			)
			.map(|row| row.debug_selector(move || format!("{selector}-{index}")))
		}))
		.into_any_element()
}

fn account_pool_summary(
	account: &AccountDto,
	presentation: AccountRowPresentation,
	cx: &mut Context<Shell>,
) -> AnyElement {
	let index = presentation.index;
	let enabled = account.enabled;
	let needs_login = account_needs_login(account);
	let quota_windows = presentation
		.quotas
		.into_iter()
		.filter(|(_, quota)| quota.result != AccountQuotaStateDto::NotApplicable)
		.map(|(label, quota)| quota_meter::meter(label, quota, presentation.reset_fill.clone()))
		.collect::<Vec<_>>();
	let credits =
		quota_meter::credit_summary(account.credits.as_ref(), ui_theme::rgb(ui_theme::TEXT_MUTED));
	let show_usage = !needs_login && (!quota_windows.is_empty() || credits.is_some());
	let header = gpui::div()
		.id(("account-summary", index))
		.min_h(gpui::px(28.))
		.flex()
		.min_w_0()
		.items_center()
		.gap_2()
		.child(account_row_identity(account, &presentation, cx))
		.when(presentation.show_reorder_handle, |row| {
			row.child(account_reorder_handle(account, &presentation, cx))
		})
		.child(
			ui_theme::inline_action_group()
				.when(
					!needs_login
						|| presentation.codex_switch.current
						|| presentation.codex_switch.pending,
					|row| row.child(account_codex_switch_control(account, &presentation, cx)),
				)
				.when(!needs_login, |row| {
					row.child(account_power_control(
						account,
						index,
						presentation.can_manage,
						presentation.controls_busy,
						cx,
					))
				})
				.child(account_management_actions(account, &presentation, cx)),
		);

	gpui::div()
		.w_full()
		.flex()
		.flex_col()
		.gap_1()
		.child(header)
		.when(show_usage, |row| {
			row.child(
				gpui::div()
					.debug_selector(move || format!("account-quota-{index}"))
					.w_full()
					.min_w_0()
					.flex()
					.flex_col()
					.gap(gpui::px(2.))
					.opacity(if enabled { 1. } else { 0.45 })
					.children(quota_windows)
					.children(credits),
			)
		})
		.into_any_element()
}

fn codex_switch_available(account: &AccountDto) -> bool {
	!account_needs_login(account)
		&& account.unsettled_operation.is_none()
		&& matches!(
			account.lifecycle_readiness,
			AccountLifecycleReadinessDto::Ready
				| AccountLifecycleReadinessDto::CallbackCapabilityUnready
		)
}

fn account_codex_switch_control(
	account: &AccountDto,
	presentation: &AccountRowPresentation,
	cx: &mut Context<Shell>,
) -> AnyElement {
	let control = presentation.codex_switch;
	let id = account.account_id.clone();
	let key_id = id.clone();
	let accent = ColorScheme::current().usage_chart_ink();

	account_icon_action(
		"account-codex-switch",
		presentation.index,
		control.label,
		workspace_symbols::Symbol::AccountSwitch,
		control.enabled,
		Tone::Neutral,
	)
	.when(control.full_opacity, |button| button.opacity(1.))
	.when_some(control.highlight(accent), |button, fill| button.bg(fill))
	.when(control.current, |button| button.text_color(accent))
	.on_click(cx.listener(move |shell, _, _, cx| {
		cx.stop_propagation();

		if control.enabled {
			shell.toggle_deferred_codex_account_switch(&id, cx);
		}
	}))
	.on_key_down(cx.listener(move |shell, event: &KeyDownEvent, _, cx| {
		if control.enabled
			&& !event.is_held
			&& ["enter", "space"].contains(&event.keystroke.key.as_str())
		{
			cx.stop_propagation();
			shell.toggle_deferred_codex_account_switch(&key_id, cx);
		}
	}))
	.smooth()
	.into_any_element()
}

// A separate handle keeps disclosure, actions, and card-strip scrolling independent.
fn account_reorder_handle(
	account: &AccountDto,
	presentation: &AccountRowPresentation,
	cx: &mut Context<Shell>,
) -> AnyElement {
	let keyboard = account.account_id.clone();
	let keyboard_down = keyboard.clone();
	let enabled = presentation.can_manage;

	account_icon_action(
		"account-reorder",
		presentation.index,
		"Drag to reorder accounts",
		workspace_symbols::Symbol::AccountReorder,
		enabled,
		Tone::Neutral,
	)
	.opacity(0.)
	.group_hover(SharedString::from(format!("account-card-{}", presentation.index)), |style| {
		style.opacity(1.)
	})
	.focus(|style| style.opacity(1.))
	.on_click(|_, _, cx| cx.stop_propagation())
	.when(enabled, |button| {
		button
			.cursor(CursorStyle::OpenHand)
			.on_drag(
				AccountDrag {
					id: account.account_id.clone(),
					revision: presentation.routing_revision,
					label: account.alias.as_str().into(),
				},
				|drag, _, _, cx| cx.new(|_| drag.clone()),
			)
			.key_context("AccountOrder")
			.on_action(
				cx.listener(move |s, _: &MoveAccountUp, _, cx| s.move_account(&keyboard, -1, cx)),
			)
			.on_action(cx.listener(move |s, _: &MoveAccountDown, _, cx| {
				s.move_account(&keyboard_down, 1, cx)
			}))
	})
	.into_any_element()
}

fn account_power_control(
	account: &AccountDto,
	index: usize,
	interactive: bool,
	busy: bool,
	cx: &mut Context<Shell>,
) -> AnyElement {
	let id = account.account_id.clone();
	let enabled = account.enabled;
	let key_id = id.clone();

	account_icon_action(
		"account-enabled",
		index,
		if enabled { "Disable for Decodex" } else { "Enable for Decodex" },
		if enabled {
			workspace_symbols::Symbol::PowerOn
		} else {
			workspace_symbols::Symbol::PowerOff
		},
		interactive,
		Tone::Neutral,
	)
	.when(busy, |button| button.opacity(1.0))
	.when(enabled, |button| button.text_color(ColorScheme::current().usage_chart_ink()))
	.role(Role::Switch)
	.aria_label(format!("Account {} enabled for Decodex", account.alias.as_str()))
	.aria_toggled(if enabled { Toggled::True } else { Toggled::False })
	.flex_none()
	.on_click(cx.listener(move |s, _, _, cx| {
		cx.stop_propagation();

		if interactive {
			s.set_account_enabled(&id, !enabled, cx);
		}
	}))
	.on_key_down(cx.listener(move |s, event: &KeyDownEvent, _, cx| {
		if interactive
			&& !event.is_held
			&& ["enter", "space"].contains(&event.keystroke.key.as_str())
		{
			cx.stop_propagation();
			s.set_account_enabled(&key_id, !enabled, cx);
		}
	}))
	.smooth()
	.into_any_element()
}

fn account_management_actions(
	account: &AccountDto,
	presentation: &AccountRowPresentation,
	cx: &mut Context<Shell>,
) -> AnyElement {
	let index = presentation.index;
	let needs_login = account_needs_login(account);
	let login_account_id = account.account_id.clone();
	let logout_account_id = account.account_id.clone();
	let login_account_revision = account.account_revision;
	let login_recovery_operation_id = account_login_recovery_operation_id(account);
	let keyboard_login_id = login_account_id.clone();
	let keyboard_logout_id = logout_account_id.clone();
	let keyboard_recovery_operation_id = login_recovery_operation_id.clone();

	ui_theme::spaced_actions()
		.when(needs_login, |row| {
			row.child(
				account_icon_action(
					"account-login",
					index,
					"Sign in again",
					workspace_symbols::Symbol::AccountSignIn,
					presentation.login_available,
					Tone::Neutral,
				)
				.when(!presentation.login_available, |button| {
					button.on_click(|_, _, cx| cx.stop_propagation())
				})
				.when(presentation.login_available, |button| {
					button
						.on_click(cx.listener(move |shell, _, _, cx| {
							cx.stop_propagation();
							shell.start_account_reauthentication(
								login_account_id.clone(),
								login_account_revision,
								login_recovery_operation_id.clone(),
								cx,
							);
						}))
						.on_key_down(cx.listener(move |shell, event: &KeyDownEvent, _, cx| {
							if !event.is_held
								&& ["enter", "space"].contains(&event.keystroke.key.as_str())
							{
								cx.stop_propagation();
								shell.start_account_reauthentication(
									keyboard_login_id.clone(),
									login_account_revision,
									keyboard_recovery_operation_id.clone(),
									cx,
								);
							}
						}))
				}),
			)
		})
		.child(
			account_icon_action(
				"account-logout",
				index,
				if presentation.logout_pending {
					"Confirm account removal"
				} else {
					"Remove account from Decodex"
				},
				if presentation.logout_pending {
					workspace_symbols::Symbol::Confirm
				} else {
					workspace_symbols::Symbol::AccountLogout
				},
				presentation.can_manage,
				if presentation.logout_pending { Tone::Error } else { Tone::Neutral },
			)
			.when(presentation.controls_busy, |button| button.opacity(1.0))
			.when(!presentation.can_manage, |button| {
				button.on_click(|_, _, cx| cx.stop_propagation())
			})
			.when(presentation.can_manage, |button| {
				button
					.on_click(cx.listener(move |shell, _, _, cx| {
						cx.stop_propagation();
						shell.logout_account(&logout_account_id, cx);
					}))
					.on_key_down(cx.listener(move |shell, event: &KeyDownEvent, _, cx| {
						if !event.is_held
							&& ["enter", "space"].contains(&event.keystroke.key.as_str())
						{
							cx.stop_propagation();
							shell.logout_account(&keyboard_logout_id, cx);
						}
					}))
			}),
		)
		.into_any_element()
}

fn account_icon_action(
	id: &'static str,
	index: usize,
	label: &'static str,
	symbol: workspace_symbols::Symbol,
	enabled: bool,
	tone: Tone,
) -> Stateful<Div> {
	ui_theme::inline_action_size(account_row_action(id, index, label, "", enabled, tone))
		.debug_selector(move || format!("{id}-{index}"))
		.px_0()
		.tab_index(if enabled { 0 } else { -1 })
		.hover_hint(label)
		.child(workspace_symbols::icon(symbol))
}

fn account_row_action(
	id: &'static str,
	index: usize,
	aria_label: &'static str,
	label: &'static str,
	enabled: bool,
	tone: Tone,
) -> Stateful<Div> {
	let emphasized = matches!(tone, Tone::Error | Tone::Warning);
	let ink = if emphasized { tone.color() } else { WB_TEXT_MUTED };
	let hover_ink = if emphasized { tone.color() } else { WB_TEXT };
	let hover_fill = if emphasized {
		ui_theme::rgb(ink).opacity(0.12)
	} else {
		ui_theme::rgba(crate::ui_theme::HOVER_FILL)
	};
	let focus_fill =
		if emphasized { ui_theme::rgb(ink) } else { ColorScheme::current().usage_chart_ink() }
			.opacity(0.15);

	gpui::div()
		.id((id, index))
		.role(Role::Button)
		.aria_label(aria_label)
		.h(gpui::px(23.0))
		.px_2()
		.flex()
		.items_center()
		.justify_center()
		.rounded(gpui::px(6.0))
		.font_family(typography::text_family())
		.text_size(typography::text_size(11.0))
		.text_color(ui_theme::rgb(ink))
		.opacity(if enabled { 1.0 } else { 0.5 })
		.when(enabled, |button| {
			button
				.cursor_pointer()
				.hover(move |element| element.bg(hover_fill).text_color(ui_theme::rgb(hover_ink)))
				.active(|element| element.opacity(0.9))
				.focus_visible(move |element| {
					element.bg(focus_fill).text_color(ui_theme::rgb(hover_ink))
				})
		})
		.child(label)
}

fn account_readiness_label(readiness: AccountLifecycleReadinessDto) -> &'static str {
	match readiness {
		AccountLifecycleReadinessDto::Ready => "Ready",
		AccountLifecycleReadinessDto::CredentialAbsent => "Sign-in required",
		AccountLifecycleReadinessDto::StoreUnavailable => "Sign-in unavailable",
		AccountLifecycleReadinessDto::StoreMismatch => "Saved account mismatch",
		AccountLifecycleReadinessDto::ProviderMismatch => "Provider mismatch",
		AccountLifecycleReadinessDto::OperationUnsettled => "Update in progress",
		AccountLifecycleReadinessDto::CallbackCapabilityUnready =>
			"Conversation routing unavailable",
		AccountLifecycleReadinessDto::Tombstoned => "Removed from Decodex",
	}
}

fn account_command_label(command: AccountCommandState) -> Option<&'static str> {
	match command {
		AccountCommandState::Idle => None,
		AccountCommandState::Sending | AccountCommandState::AwaitingResult =>
			Some("Updating account…"),
		AccountCommandState::Accepted => Some("Ready"),
		AccountCommandState::OutcomeUnknown => Some("Account change unconfirmed. Restart Decodex."),
		AccountCommandState::CodexSwitchUnconfirmed =>
			Some("Could not confirm the Codex switch. Try again."),
		AccountCommandState::Refused =>
			Some("Account change rejected. Reopen Accounts before retrying."),
	}
}

fn account_rejection_label(rejection: AccountCommandRejectionDto) -> &'static str {
	match rejection {
		AccountCommandRejectionDto::UnsupportedPlan =>
			"The previous account change was declined. Try again.",
		AccountCommandRejectionDto::CodexIsRunning => "Quit ChatGPT or Codex, then switch again.",
		AccountCommandRejectionDto::OperationUnsettled =>
			"An account change is in progress. Try again shortly.",
		AccountCommandRejectionDto::AccountDisabled => "Enable this account first.",
		AccountCommandRejectionDto::CredentialMissing => "No saved sign-in. Sign in again.",
		AccountCommandRejectionDto::CredentialNeedsLogin => "Sign in again.",
		AccountCommandRejectionDto::CredentialRefreshRejected =>
			"Sign-in refresh rejected. Sign in again.",
		AccountCommandRejectionDto::CredentialRefreshUnavailable =>
			"Sign-in refresh unavailable. Try later.",
		AccountCommandRejectionDto::AuthSourceAccountUnknown =>
			"Import the current Codex sign-in before switching accounts.",
		AccountCommandRejectionDto::AuthCredentialConflict =>
			"The current Codex sign-in differs from the saved one. Reconnect the current account before switching.",
		AccountCommandRejectionDto::AuthFileUnreadable => "Could not read Codex sign-in.",
		AccountCommandRejectionDto::AuthFileChanged => "Codex sign-in changed. Switch again.",
		AccountCommandRejectionDto::AuthWriteFailed => "Could not save the Codex sign-in.",
		AccountCommandRejectionDto::AuthReadbackMismatch =>
			"Codex sign-in mismatch after switching.",
		_ => "Account change rejected. Reopen Accounts before retrying.",
	}
}

fn account_input_error_label(error: AccountInputError) -> &'static str {
	match error {
		AccountInputError::Offline => "Account service offline.",
		AccountInputError::Busy => "Account change in progress.",
		AccountInputError::AccountMissing => "Account no longer available.",
		AccountInputError::RoutingUnavailable =>
			"Account order unavailable. Reopen Accounts to retry.",
		AccountInputError::IdentityUnavailable =>
			"Could not prepare the account request. Try again.",
	}
}

fn conversation_state_label(state: ConversationState) -> &'static str {
	match state {
		ConversationState::RoutingPending => "Routing pending",
		ConversationState::EstablishmentPending => "Connection pending",
		ConversationState::QuotaExhausted => "Quota exhausted",
		ConversationState::NoRoute => "No route",
		ConversationState::Establishing => "Connecting",
		ConversationState::ModelSettingsReviewRequired => "Review model settings",
		ConversationState::Ready => "Ready",
		ConversationState::Running => "Running",
		ConversationState::ManualRecovery => "Action required",
		ConversationState::OutcomeUnknown => "Recovering",
	}
}

fn conversation_state_color(state: ConversationState) -> u32 {
	match state {
		ConversationState::Ready => crate::ui_theme::SUCCESS,
		ConversationState::Running | ConversationState::Establishing => INFO,
		ConversationState::ModelSettingsReviewRequired
		| ConversationState::RoutingPending
		| ConversationState::EstablishmentPending
		| ConversationState::QuotaExhausted
		| ConversationState::NoRoute
		| ConversationState::OutcomeUnknown => crate::ui_theme::WARNING,
		ConversationState::ManualRecovery => crate::ui_theme::ERROR,
	}
}

fn command_status(command: ConversationCommandState) -> Option<&'static str> {
	match command {
		ConversationCommandState::Idle => None,
		ConversationCommandState::Sending => Some("Sending command"),
		ConversationCommandState::AwaitingResult => Some("Waiting for confirmation…"),
		ConversationCommandState::Accepted => Some("Command accepted"),
		ConversationCommandState::ManualRecovery(action) => Some(recovery_action_label(action)),
		ConversationCommandState::OutcomeUnknown =>
			Some("Delivery unconfirmed. Check saved status before resending."),
		ConversationCommandState::Refused => Some("The command was refused."),
	}
}

fn recovery_action_label(action: ConversationRecoveryAction) -> &'static str {
	match action {
		ConversationRecoveryAction::ReviewModelSettings =>
			"Model account changed. Refresh model settings before starting.",
		ConversationRecoveryAction::ResumeRouting => "Resume the pending account route.",
		ConversationRecoveryAction::CreateRoutingSuccessor =>
			"Start a new conversation and select its account.",
		ConversationRecoveryAction::ResumeEstablishment => "Resume connecting this account.",
		ConversationRecoveryAction::ConfigureAccount => "Select an account to continue.",
		ConversationRecoveryAction::EnableAccount => "Enable the selected account.",
		ConversationRecoveryAction::EnrollCredentials => "Sign in to this account.",
		ConversationRecoveryAction::ResolveAccountOperation =>
			"Check the pending account operation in Accounts.",
		ConversationRecoveryAction::RepairCredentialStore =>
			"Credential store unavailable. Open Diagnostics.",
		ConversationRecoveryAction::RestoreProviderAgreement =>
			"Resolve the provider account mismatch.",
		ConversationRecoveryAction::RefreshQuota => "Refresh account quota.",
		ConversationRecoveryAction::UpgradeCodex => "Update Codex to use this feature.",
		ConversationRecoveryAction::SelectWorkingDirectory =>
			"Select an available local working directory.",
		ConversationRecoveryAction::StartNewConversation =>
			"Cannot resume. Start a new conversation.",
		ConversationRecoveryAction::ResolvePriorActiveTurn =>
			"Check the previous active turn before continuing.",
		ConversationRecoveryAction::ResolvePriorAttempt => "Check the previous model request.",
		ConversationRecoveryAction::RestoreArchivedThread => "Unarchive in Codex, then refresh.",
		ConversationRecoveryAction::WaitForThreadClose =>
			"Codex is closing this conversation. Wait, then refresh.",
		ConversationRecoveryAction::ReviewSandboxConfiguration =>
			"Check Codex sandbox access, then refresh.",
		ConversationRecoveryAction::ReviewCodexConfiguration =>
			"Codex could not resume. Check model, provider and project settings.",
		ConversationRecoveryAction::RestoreProcessReadiness =>
			"Check Codex startup in Diagnostics.",
		ConversationRecoveryAction::WaitForCurrentCommand =>
			"Wait for the current operation to finish.",
		ConversationRecoveryAction::RefreshConversation => "Refresh this conversation.",
	}
}

fn conversation_load_status(load: ConversationsLoadState) -> &'static str {
	match load {
		ConversationsLoadState::NeverRequested => "Conversations have not loaded.",
		ConversationsLoadState::Loading => "Loading conversations…",
		ConversationsLoadState::Ready =>
			"Local conversations loaded. Open one for current Codex status.",
		ConversationsLoadState::Offline => "Offline. Showing saved conversations.",
		ConversationsLoadState::Unavailable => "Conversation status unavailable.",
		ConversationsLoadState::Refused => "Conversation readback was refused.",
	}
}

fn conversation_refresh_status(refresh: ConversationRefreshState) -> Option<String> {
	match refresh {
		ConversationRefreshState::Idle => None,
		ConversationRefreshState::Refreshing { completed, total, archived, failed } =>
			Some(format!("Syncing {completed}/{total}: {archived} archived, {failed} skipped")),
		ConversationRefreshState::Complete { checked, archived, failed } =>
			Some(format!("{checked} checked: {archived} archived, {failed} skipped")),
		ConversationRefreshState::Stopped { checked, total, archived, failed } =>
			Some(format!("Stopped at {checked}/{total}: {archived} archived, {failed} skipped")),
	}
}

fn conversation_session_sidebar(shell: &Shell, cx: &mut Context<Shell>) -> AnyElement {
	let rows = conversation_session_rows(shell, cx);

	gpui::div()
		.id("conversation-session-sidebar")
		.role(Role::TabList)
		.aria_label("Conversations")
		.w(gpui::px(WORKBENCH_SESSION_SIDEBAR_WIDTH))
		.min_w(gpui::px(WORKBENCH_SESSION_SIDEBAR_WIDTH))
		.h_full()
		.flex()
		.flex_col()
		.border_r_1()
		.border_color(ui_theme::rgba(0xffffff0d))
		.bg(ui_theme::rgba(SIDEBAR_MATERIAL))
		.child(conversation_sessions_header(shell, cx))
		.child(
			gpui::div()
				.id("conversation-list")
				.flex_1()
				.min_h_0()
				.p_2()
				.flex()
				.flex_col()
				.gap_2()
				.overflow_y_scroll()
				.children(rows),
		)
		.into_any_element()
}

fn animated_horizontal_panel_slot(
	id: &'static str,
	visible: bool,
	generation: u64,
	full_width: f32,
	panel: AnyElement,
) -> AnyElement {
	if ui_motion::reduced() {
		let width = gpui::px(if visible { full_width } else { 0. });

		return gpui::div()
			.h_full()
			.flex_none()
			.overflow_hidden()
			.w(width)
			.min_w(width)
			.max_w(width)
			.child(panel)
			.into_any_element();
	}

	let animation_id = format!("{id}-{generation}-{}", if visible { "open" } else { "close" });

	gpui::div()
		.h_full()
		.flex_none()
		.overflow_hidden()
		.child(panel)
		.with_animation(
			animation_id,
			Animation::new(MOTION_PANEL).with_easing(ease_in_out),
			move |slot, delta| {
				let progress = if visible { delta } else { 1.0 - delta };
				let width = gpui::px(full_width * progress);

				slot.w(width).min_w(width).max_w(width).opacity(0.3 + progress * 0.7)
			},
		)
		.into_any_element()
}

fn history_role_label(role: HistoryTurnRole) -> &'static str {
	match role {
		HistoryTurnRole::User => "You",
		HistoryTurnRole::Assistant => "Codex",
		HistoryTurnRole::System => "System",
		HistoryTurnRole::Tool => "Tool",
	}
}

fn history_kind_label(kind: HistoryItemKindDto, status: HistoryItemStatusDto) -> &'static str {
	match (kind, status) {
		(HistoryItemKindDto::ToolCall, HistoryItemStatusDto::Completed) => "Ran command",
		(HistoryItemKindDto::ToolCall, HistoryItemStatusDto::Streaming) => "Running command",
		(HistoryItemKindDto::ToolCall, HistoryItemStatusDto::Failed) => "Command failed",
		(HistoryItemKindDto::ToolResult, HistoryItemStatusDto::Completed) => "Command result",
		(HistoryItemKindDto::ToolResult, HistoryItemStatusDto::Streaming) => "Receiving result",
		(HistoryItemKindDto::ToolResult, HistoryItemStatusDto::Failed) => "Result failed",
		(HistoryItemKindDto::Reasoning, _) => "Reasoning",
		(HistoryItemKindDto::Artifact, _) => "Artifact",
		(HistoryItemKindDto::Status, _) => "Activity",
		(HistoryItemKindDto::Message, _) => "Message",
	}
}

fn inspector_tab(
	id: &'static str,
	label: &'static str,
	tab: InspectorTab,
	selected: InspectorTab,
	cx: &mut Context<Shell>,
) -> AnyElement {
	let is_selected = tab == selected;

	gpui::div()
		.id(id)
		.role(Role::Tab)
		.aria_label(label)
		.aria_selected(is_selected)
		.h(gpui::px(27.0))
		.px_3()
		.flex()
		.items_center()
		.justify_center()
		.rounded(gpui::px(6.0))
		.bg(if is_selected { ui_theme::rgba(0xffffff0e) } else { ui_theme::rgba(0x00000000) })
		.text_size(typography::text_size(11.0))
		.font_weight(if is_selected { FontWeight::MEDIUM } else { FontWeight::NORMAL })
		.text_color(if is_selected { ui_theme::rgb(WB_TEXT) } else { ui_theme::rgb(WB_TEXT_FAINT) })
		.cursor_pointer()
		.hover(|element| {
			element.bg(ui_theme::rgba(ui_theme::HOVER_FILL)).text_color(ui_theme::rgb(WB_TEXT))
		})
		.active(|element| element.bg(ui_theme::rgba(PRESSED_FILL)))
		.focus_visible(|element| element.border_color(ui_theme::rgb(WB_BLUE)))
		.on_click(cx.listener(move |shell, _, _, cx| {
			shell.inspector_tab = tab;

			cx.notify();
		}))
		.child(label)
		.into_any_element()
}

fn inspector_metadata_row(label: &'static str, value: String) -> AnyElement {
	gpui::div()
		.w_full()
		.min_h(gpui::px(26.0))
		.flex()
		.items_start()
		.justify_between()
		.gap_3()
		.text_size(typography::text_size(11.0))
		.child(
			gpui::div()
				.w(gpui::px(78.0))
				.min_w(gpui::px(78.0))
				.text_color(ui_theme::rgb(WB_TEXT_FAINT))
				.child(label),
		)
		.child(
			gpui::div()
				.min_w_0()
				.flex_1()
				.font_family(typography::text_family())
				.text_color(ui_theme::rgb(WB_TEXT_MUTED))
				.text_right()
				.overflow_hidden()
				.whitespace_nowrap()
				.text_ellipsis()
				.child(value),
		)
		.into_any_element()
}

fn conversation_native_settings_inspector(
	settings: Option<&ConversationNativeSettings>,
) -> AnyElement {
	let Some(settings) = settings else {
		return gpui::div()
			.id("conversation-native-settings-unavailable")
			.debug_selector(|| "conversation-native-settings-unavailable".into())
			.role(Role::Status)
			.text_size(typography::text_size(11.0))
			.text_color(ui_theme::rgb(WB_TEXT_FAINT))
			.child("Conversation settings unavailable.")
			.into_any_element();
	};

	gpui::div()
		.id("conversation-native-settings")
		.debug_selector(|| "conversation-native-settings".into())
		.role(Role::Group)
		.aria_label("Conversation settings")
		.flex()
		.flex_col()
		.gap_2()
		.child(
			gpui::div()
				.text_size(typography::text_size(11.0))
				.text_color(ui_theme::rgb(WB_TEXT_FAINT))
				.child("Last known settings"),
		)
		.child(inspector_metadata_row("Model", settings.model.as_str().to_owned()))
		.child(inspector_metadata_row("Provider", settings.model_provider.clone()))
		.child(inspector_metadata_row("Directory", settings.cwd.clone()))
		.child(inspector_metadata_row(
			"Reasoning",
			settings.reasoning_effort.as_ref().map_or("Not reported", |e| e.as_str()).to_owned(),
		))
		.into_any_element()
}

fn conversation_context_inspector(shell: &Shell, cx: &mut Context<Shell>) -> AnyElement {
	let Some(task) = shell.quick.selected_task() else {
		return gpui::div()
			.py_8()
			.text_center()
			.text_size(typography::text_size(11.0))
			.text_color(ui_theme::rgb(WB_TEXT_FAINT))
			.child("Select a conversation to see its context.")
			.into_any_element();
	};
	let runtime = task
		.runtime_session_id
		.as_ref()
		.map(|identity| compact_identity(identity.as_str()))
		.unwrap_or_else(|| "not established".to_owned());
	let mut content = gpui::div()
		.flex()
		.flex_col()
		.gap_4()
		.child(
			gpui::div()
				.id("inspector-conversation-heading")
				.role(Role::Heading)
				.aria_level(2)
				.text_size(typography::text_size(14.0))
				.font_weight(FontWeight::SEMIBOLD)
				.text_color(ui_theme::rgb(WB_TEXT))
				.child(task.title.as_str().to_owned()),
		)
		.child(inspector_metadata_row(
			"Conversation",
			compact_identity(task.conversation_id.as_str()),
		))
		.child(inspector_metadata_row("Runtime", runtime))
		.child(inspector_metadata_row("Revision", format!("r{}", task.conversation_revision.0)));

	content =
		content.child(conversation_native_settings_inspector(task.native_settings.as_deref()));

	if let Some(url) =
		task.codex_thread_id.as_ref().and_then(|thread_id| thread_id.codex_url().ok())
	{
		let url = url.to_string();

		content = content.child(
			gpui::div()
				.id("open-provider-thread")
				.role(Role::Button)
				.aria_label("Open exact Codex provider thread")
				.h(gpui::px(30.0))
				.px_3()
				.flex()
				.items_center()
				.justify_center()
				.rounded(gpui::px(7.0))
				.border_1()
				.border_color(ui_theme::rgba(0xffffff16))
				.text_size(typography::text_size(11.0))
				.text_color(ui_theme::rgb(WB_BLUE))
				.cursor_pointer()
				.on_click(cx.listener(move |_, _, _, cx| cx.open_url(&url)))
				.child("Open in Codex")
				.smooth(),
		);
	} else {
		content = content.child(
			gpui::div()
				.text_size(typography::text_size(11.0))
				.text_color(ui_theme::rgb(WB_TEXT_FAINT))
				.child("Conversation link unavailable."),
		);
	}

	content.into_any_element()
}

fn activity_inspector_row(
	index: usize,
	kind: String,
	role: String,
	summary: String,
	status: HistoryItemStatusDto,
) -> impl IntoElement {
	let color = match status {
		HistoryItemStatusDto::Streaming => INFO,
		HistoryItemStatusDto::Completed => TEXT_FAINT,
		HistoryItemStatusDto::Failed => ui_theme::ERROR,
	};

	gpui::div()
		.id(("inspector-activity", index))
		.w_full()
		.min_h(gpui::px(54.0))
		.flex()
		.gap_3()
		.child(
			gpui::div()
				.w(gpui::px(9.0))
				.min_w(gpui::px(9.0))
				.flex()
				.flex_col()
				.items_center()
				.child(
					gpui::div()
						.mt(gpui::px(5.0))
						.size(gpui::px(5.0))
						.rounded_full()
						.bg(ui_theme::rgb(color)),
				)
				.when(index + 1 < 8, |element| {
					element.child(
						gpui::div().mt_1().w(gpui::px(1.0)).flex_1().bg(ui_theme::rgba(0xffffff0c)),
					)
				}),
		)
		.child(
			gpui::div()
				.min_w_0()
				.flex_1()
				.pb_3()
				.flex()
				.flex_col()
				.gap_1()
				.child(
					gpui::div()
						.flex()
						.items_center()
						.justify_between()
						.gap_2()
						.text_size(typography::text_size(11.0))
						.child(gpui::div().text_color(ui_theme::rgb(WB_TEXT_MUTED)).child(kind))
						.child(gpui::div().text_color(ui_theme::rgb(WB_TEXT_FAINT)).child(role)),
				)
				.child(
					gpui::div()
						.max_h(gpui::px(30.0))
						.overflow_hidden()
						.text_size(typography::text_size(11.0))
						.line_height(typography::text_size(14.0))
						.text_color(ui_theme::rgb(WB_TEXT_FAINT))
						.whitespace_normal()
						.child(summary),
				),
		)
}

fn activity_inspector_content(shell: &Shell) -> AnyElement {
	let task = shell.quick.selected_task();
	let task_state =
		task.map_or("No active conversation", |task| conversation_state_label(task.state));
	let task_color = task.map_or(TEXT_FAINT, |task| conversation_state_color(task.state));
	let mut items = shell
		.history
		.as_ref()
		.and_then(|history| history.visible.as_ref())
		.into_iter()
		.flat_map(|page| page.items.iter())
		.rev()
		.take(8)
		.map(|item| {
			let summary = match &item.payload {
				HistoryPayloadDto::Inline { text } => text.as_str().to_owned(),
				HistoryPayloadDto::Blob(reference) => {
					format!("Stored content ({} bytes)", reference.byte_length.get())
				},
			};

			(
				history_kind_label(item.kind, item.status).to_owned(),
				history_role_label(item.turn_role).to_owned(),
				summary,
				item.status,
			)
		})
		.collect::<Vec<_>>();

	items.reverse();

	let rows = items.into_iter().enumerate().map(|(index, (kind, role, summary, status))| {
		activity_inspector_row(index, kind, role, summary, status)
	});

	gpui::div()
		.flex()
		.flex_col()
		.gap_4()
		.child(
			gpui::div()
				.h(gpui::px(34.0))
				.px_3()
				.flex()
				.items_center()
				.gap_2()
				.rounded(gpui::px(8.0))
				.bg(ui_theme::rgba(0xffffff07))
				.text_size(typography::text_size(11.0))
				.text_color(ui_theme::rgb(WB_TEXT_MUTED))
				.child(gpui::div().size(gpui::px(5.0)).rounded_full().bg(ui_theme::rgb(task_color)))
				.child(task_state),
		)
		.when(
			shell.history.as_ref().and_then(|history| history.visible.as_ref()).is_none(),
			|element| {
				element.child(
					gpui::div()
						.py_6()
						.text_center()
						.text_size(typography::text_size(11.0))
						.text_color(ui_theme::rgb(WB_TEXT_FAINT))
						.child("Activity not loaded."),
				)
			},
		)
		.children(rows)
		.into_any_element()
}

fn workbench_inspector(shell: &Shell, cx: &mut Context<Shell>) -> AnyElement {
	let content = match shell.inspector_tab {
		InspectorTab::Context => conversation_context_inspector(shell, cx),
		InspectorTab::Activity => activity_inspector_content(shell),
	};

	gpui::div()
		.id("workbench-inspector")
		.role(Role::Complementary)
		.aria_label("Conversation context")
		.w(gpui::px(WORKBENCH_INSPECTOR_WIDTH))
		.min_w(gpui::px(WORKBENCH_INSPECTOR_WIDTH))
		.h_full()
		.flex()
		.flex_col()
		.border_l_1()
		.border_color(ui_theme::rgba(0xffffff0f))
		.bg(ui_theme::rgba(SIDEBAR_MATERIAL))
		.child(
			gpui::div()
				.h(gpui::px(44.0))
				.min_h(gpui::px(44.0))
				.px_3()
				.flex()
				.items_center()
				.justify_between()
				.border_b_1()
				.border_color(ui_theme::rgba(0xffffff0d))
				.child(
					gpui::div()
						.id("inspector-tabs")
						.role(Role::TabList)
						.aria_label("Inspector views")
						.p_1()
						.flex()
						.gap_1()
						.rounded(gpui::px(8.0))
						.bg(ui_theme::rgba(0x00000024))
						.child(inspector_tab(
							"inspector-context",
							"Context",
							InspectorTab::Context,
							shell.inspector_tab,
							cx,
						))
						.child(inspector_tab(
							"inspector-activity-tab",
							"Activity",
							InspectorTab::Activity,
							shell.inspector_tab,
							cx,
						)),
				)
				.child(
					gpui::div()
						.id("open-agent")
						.role(Role::Button)
						.aria_label("Open conversation")
						.h(gpui::px(26.0))
						.px_2()
						.flex()
						.items_center()
						.rounded(gpui::px(6.0))
						.border_1()
						.border_color(ui_theme::rgba(0xffffff10))
						.text_size(typography::text_size(11.0))
						.text_color(ui_theme::rgb(WB_TEXT_MUTED))
						.cursor_pointer()
						.hover(|element| {
							element
								.bg(ui_theme::rgba(crate::ui_theme::HOVER_FILL))
								.text_color(ui_theme::rgb(WB_TEXT))
						})
						.active(|element| element.bg(ui_theme::rgba(PRESSED_FILL)))
						.focus_visible(|element| element.border_color(ui_theme::rgb(WB_BLUE)))
						.on_click(cx.listener(|shell, _, _, cx| {
							shell.select_destination(Destination::Agent, cx);
						}))
						.child("Open conversation")
						.smooth(),
				),
		)
		.child(
			gpui::div()
				.id("workbench-inspector-scroll")
				.flex_1()
				.min_h_0()
				.overflow_y_scroll()
				.p_4()
				.child(content),
		)
		.into_any_element()
}

fn conversation_transcript(
	snapshot: &ConversationsSnapshot,
	history: Option<&HistorySnapshot>,
	pending: Option<&PendingComposerSubmission>,
) -> AnyElement {
	let rows = conversation_transcript_rows(snapshot, history, pending);
	let has_rows = !rows.is_empty();
	let rendered_rows = rows.into_iter().map(|row| {
		let content = match row {
			TranscriptRow::Prompt { text, pending, .. } => gpui::div()
				.w_full()
				.flex()
				.justify_end()
				.child(
					gpui::div()
						.max_w(gpui::px(620.0))
						.px_3()
						.py_2()
						.rounded(gpui::px(8.0))
						.bg(ui_theme::rgba(0xffffff0a))
						.border_1()
						.border_color(ui_theme::rgba(if pending { 0x7aa2ff32 } else { 0xffffff0b }))
						.text_size(typography::text_size(11.0))
						.text_color(ui_theme::rgb(WB_TEXT))
						.whitespace_normal()
						.child(text),
				)
				.into_any_element(),
			TranscriptRow::Response { text, live, .. } => gpui::div()
				.w_full()
				.flex()
				.gap_3()
				.when(live, |element| {
					element.child(
						gpui::div()
							.mt(gpui::px(5.0))
							.size(gpui::px(5.0))
							.rounded_full()
							.bg(ui_theme::rgb(WB_ACCENT)),
					)
				})
				.child(
					gpui::div()
						.flex_1()
						.min_w_0()
						.text_size(typography::text_size(11.0))
						.text_color(ui_theme::rgb(WB_TEXT))
						.whitespace_normal()
						.child(text),
				)
				.into_any_element(),
			TranscriptRow::Activity { kind, status, text, .. } => gpui::div()
				.w_full()
				.h(gpui::px(26.0))
				.px_2()
				.flex()
				.items_center()
				.gap_2()
				.rounded(gpui::px(6.0))
				.text_size(typography::text_size(11.0))
				.text_color(ui_theme::rgb(WB_TEXT_FAINT))
				.child(
					gpui::div()
						.font_family(typography::text_family())
						.text_size(typography::text_size(11.0))
						.text_color(ui_theme::rgb(if status == HistoryItemStatusDto::Failed {
							ui_theme::ERROR
						} else {
							WB_TEXT_FAINT
						}))
						.child(history_kind_label(kind, status)),
				)
				.child(
					gpui::div()
						.min_w_0()
						.overflow_hidden()
						.whitespace_nowrap()
						.text_ellipsis()
						.child(text),
				)
				.into_any_element(),
		};

		gpui::div()
			.w_full()
			.py_2()
			.flex()
			.justify_center()
			.child(gpui::div().w_full().max_w(gpui::px(760.0)).child(content))
	});
	let history_status = transcript_history_status(history, has_rows);

	gpui::div()
		.id("conversation-transcript")
		.role(Role::Log)
		.aria_label("Conversation")
		.flex_1()
		.min_h_0()
		.overflow_y_scroll()
		.px_5()
		.py_5()
		.when_some(history_status, |element, history_status| {
			element.child(
				gpui::div().w_full().flex().justify_center().child(
					gpui::div()
						.w_full()
						.max_w(gpui::px(760.0))
						.py_3()
						.text_size(typography::text_size(11.0))
						.text_color(ui_theme::rgb(WB_TEXT_FAINT))
						.child(history_status),
				),
			)
		})
		.children(rendered_rows)
		.into_any_element()
}

fn history_page_controls(shell: &Shell, cx: &mut Context<Shell>) -> AnyElement {
	let can_previous = shell.history.as_ref().is_some_and(|history| history.can_show_previous);
	let can_next = shell.history.as_ref().is_some_and(|history| history.can_show_next);
	let can_retry = shell.history.as_ref().is_some_and(|history| history.can_retry);

	if !can_previous && !can_next && !can_retry {
		return gpui::div().w(gpui::px(0.0)).into_any_element();
	}

	let previous = gpui::div()
		.id("conversation-history-previous")
		.role(Role::Button)
		.aria_label("Show less conversation history")
		.h(gpui::px(24.0))
		.px_2()
		.flex()
		.items_center()
		.justify_center()
		.rounded_sm()
		.text_size(typography::text_size(11.0))
		.text_color(if can_previous {
			ui_theme::rgb(WB_TEXT_MUTED)
		} else {
			ui_theme::rgb(WB_TEXT_FAINT)
		})
		.when(can_previous, |element| {
			element
				.cursor_pointer()
				.hover(|element| element.bg(ui_theme::rgba(ui_theme::HOVER_FILL)))
				.on_click(cx.listener(|shell, _, window, cx| {
					shell.show_previous_history(window, cx);
				}))
		})
		.child("Earlier");
	let retry = gpui::div()
		.id("conversation-history-retry")
		.role(Role::Button)
		.aria_label("Retry conversation history")
		.h(gpui::px(24.0))
		.px_2()
		.flex()
		.items_center()
		.justify_center()
		.rounded_sm()
		.text_size(typography::text_size(11.0))
		.text_color(if can_retry {
			ui_theme::rgb(WB_TEXT_MUTED)
		} else {
			ui_theme::rgb(WB_TEXT_FAINT)
		})
		.when(can_retry, |element| {
			element
				.cursor_pointer()
				.hover(|element| element.bg(ui_theme::rgba(ui_theme::HOVER_FILL)))
				.on_click(cx.listener(|shell, _, window, cx| {
					shell.retry_history(window, cx);
				}))
		})
		.child("Retry");
	let next = gpui::div()
		.id("conversation-history-next")
		.role(Role::Button)
		.aria_label("Load more conversation history")
		.h(gpui::px(24.0))
		.px_2()
		.flex()
		.items_center()
		.justify_center()
		.rounded_sm()
		.text_size(typography::text_size(11.0))
		.text_color(if can_next {
			ui_theme::rgb(WB_TEXT_MUTED)
		} else {
			ui_theme::rgb(WB_TEXT_FAINT)
		})
		.when(can_next, |element| {
			element
				.cursor_pointer()
				.hover(|element| element.bg(ui_theme::rgba(ui_theme::HOVER_FILL)))
				.on_click(cx.listener(|shell, _, window, cx| {
					shell.show_next_history(window, cx);
				}))
		})
		.child("Later");

	gpui::div()
		.min_w(gpui::px(126.0))
		.flex()
		.items_center()
		.justify_between()
		.child(previous)
		.child(retry)
		.child(next)
		.into_any_element()
}

fn composer_recovery_presentation(
	shell: &Shell,
	task: Option<&ConversationSummary>,
) -> (bool, &'static str) {
	if task.is_some_and(|task| {
		task.recovery_action == Some(ConversationRecoveryAction::ReviewModelSettings)
	}) {
		(
			true,
			if shell.quick.model_review_message.is_some() {
				"Confirm and start"
			} else {
				"Review settings"
			},
		)
	} else {
		conversation_recovery_presentation(task)
	}
}

fn original_model_review_request(message: String) -> impl IntoElement {
	gpui::div()
		.id("model-review-original-input")
		.debug_selector(|| "model-review-original-input".into())
		.max_h(gpui::px(120.0))
		.overflow_y_scroll()
		.p_2()
		.text_size(typography::text_size(12.0))
		.child(format!("Confirm and start will send the saved request:\n{message}"))
}

fn conversation_composer(shell: &Shell, cx: &mut Context<Shell>) -> AnyElement {
	let task = shell.quick.selected_task();
	let (has_executable_recovery, recovery_label) = composer_recovery_presentation(shell, task);
	let can_continue = shell.creating_new
		|| task.is_none()
		|| task.is_some_and(|task| task.state == ConversationState::Ready);
	let composer = shell.composer.read(cx);
	let composer_len = composer.len();
	let has_message = !composer.content().trim().is_empty();
	let can_send = shell.quick.can_submit && can_continue && has_message;
	let can_recover = shell.quick.can_submit && has_executable_recovery;
	let can_interrupt =
		shell.quick.can_submit && task.is_some_and(|task| task.state == ConversationState::Running);
	let model_label = shell.quick.execution.model.as_str().to_owned();
	let effort_label = shell
		.quick
		.execution
		.reasoning_effort
		.as_ref()
		.map(|effort| effort.as_str())
		.or_else(|| {
			shell
				.quick
				.catalog
				.as_ref()?
				.iter()
				.find(|model| model.model == shell.quick.execution.model)?
				.default_effort
				.as_ref()
				.map(|effort| effort.as_str())
		})
		.unwrap_or("Not reported")
		.to_uppercase();
	let fast_enabled = shell.quick.execution.service_tier.as_str() == "priority";
	let send = composer_send(can_send, cx);
	let interrupt = composer_interrupt(can_interrupt, cx);
	let recover = composer_recover(can_recover, recovery_label, cx);
	let model_control = composer_model_control(model_label, cx);
	let fast_control = composer_fast_control(fast_enabled, cx);
	let effort_control = composer_effort_control(effort_label, cx);

	gpui::div()
		.min_h(gpui::px(88.0))
		.px_5()
		.pt_1()
		.pb_3()
		.flex()
		.justify_center()
		.child(
			gpui::div()
				.w_full()
				.max_w(gpui::px(780.0))
				.p_1()
				.flex()
				.flex_col()
				.rounded(gpui::px(11.0))
				.border_1()
				.border_color(ui_theme::rgba(0xffffff16))
				.bg(ui_theme::rgba(COMPOSER_MATERIAL))
				.shadow(vec![
					BoxShadow::new(
						gpui::px(0.0),
						gpui::px(10.0),
						Hsla { h: 0.0, s: 0.0, l: 0.0, a: 0.22 },
					)
					.blur_radius(gpui::px(28.0))
					.spread_radius(gpui::px(-10.0)),
				])
				.when_some(shell.quick.model_review_message.clone(), |element, message| {
					element.child(original_model_review_request(message))
				})
				.child(
					gpui::div()
						.h(gpui::px(35.0))
						.min_h(gpui::px(35.0))
						.child(shell.composer.clone()),
				)
				.child(conversation_service_tiers(shell, cx))
				.child(ordinary_drafts::creation_receipt_controls(shell, cx))
				.child(
					gpui::div()
						.h(gpui::px(27.0))
						.px_1()
						.flex()
						.items_center()
						.justify_between()
						.child(
							gpui::div()
								.min_w_0()
								.flex()
								.items_center()
								.gap_1()
								.child(model_control)
								.when(shell.quick.catalog.is_none(), |row| row.child(fast_control))
								.child(effort_control),
						)
						.child(
							gpui::div()
								.flex()
								.items_center()
								.gap_2()
								.when(composer_len > 0, |element| {
									element.child(
										gpui::div()
											.font_family(typography::text_family())
											.text_size(typography::text_size(11.0))
											.text_color(ui_theme::rgb(WB_TEXT_FAINT))
											.child(format!("{composer_len}/{MAX_COMPOSER_BYTES}")),
									)
								})
								.child(interrupt)
								.when(has_executable_recovery, |element| element.child(recover))
								.child(send),
						),
				),
		)
		.into_any_element()
}

fn ordinary_draft_recovery_notice(
	mut row: Stateful<Div>,
	shell: &Shell,
	cx: &mut Context<Shell>,
) -> Stateful<Div> {
	if let Some(notice) = shell.agent.read(cx).ordinary_draft_notice() {
		row = row.child(gpui::div().id("ordinary-draft-storage-notice").child(notice.to_owned()));
	}

	row
}

fn conversation_service_tiers(shell: &Shell, cx: &mut Context<Shell>) -> AnyElement {
	let mut row = gpui::div()
		.id("conversation-service-tiers")
		.flex()
		.flex_wrap()
		.gap_2()
		.text_size(typography::text_size(11.));

	row = ordinary_draft_recovery_notice(row, shell, cx);

	if shell.conversations.can_cancel_unsent_ordinary() {
		row = row.child(
			gpui::div()
				.id("ordinary-cancel-unsent")
				.debug_selector(|| "ordinary-cancel-unsent".into())
				.cursor_pointer()
				.child("Cancel pending send")
				.on_click(cx.listener(|shell, _, _, cx| {
					shell.conversations.cancel_unsent_ordinary();
					shell.synchronize_conversations(cx);
					cx.notify();
				})),
		);
	}
	if shell.quick.selected.is_none() && !shell.quick.initial_defaults_ready {
		row = row.child(
			gpui::div()
				.id("conversation-defaults-pending")
				.debug_selector(|| "conversation-defaults-pending".into())
				.child("Refresh models to load account defaults."),
		);
	}
	if shell.quick.selected.is_some() && !shell.quick.model_settings_ready {
		row = row.child(gpui::div().id("conversation-settings-pending").child(
			"Load conversation settings or select a model, reasoning level and service tier before sending.",
		));
	}
	if shell.conversations.service_tier_unknown() {
		row = row.child("Service tier follows conversation settings");
	}
	if !shell.conversations.service_tier_unknown()
		&& shell.quick.execution.effective_service_tier().as_str() == "flex"
	{
		row = row.child("Flex");
	}

	row = row.child(
		gpui::div()
			.id("conversation-refresh-models")
			.cursor_pointer()
			.child("Refresh model options")
			.on_click(cx.listener(|shell, _, _, cx| {
				shell.conversations.refresh_catalog();
				shell.synchronize_conversations(cx);
				cx.notify();
			})),
	);
	{
		let models = shell.quick.catalog.as_deref().unwrap_or(&[]);
		let mut choices = vec![decodex_protocol::AgentServiceTierDto {
			id: decodex_protocol::ServiceTier::standard(),
			name: "Standard".into(),
			description: String::new(),
		}];

		if let Some(model) = models.iter().find(|model| model.model == shell.quick.execution.model)
		{
			choices.extend(
				model.service_tiers.iter().filter(|tier| tier.id.as_str() != "default").cloned(),
			);
		}

		let current = shell.quick.execution.effective_service_tier();

		for choice in choices {
			let id = choice.id.clone();

			row = row.child(
				gpui::div()
					.id(SharedString::from(format!("conversation-tier-{}", id.as_str())))
					.debug_selector({
						let label = format!("conversation-tier-{}", id.as_str());

						move || label.clone()
					})
					.cursor_pointer()
					.px_2()
					.py_1()
					.rounded_md()
					.text_color(if current == id && !shell.conversations.service_tier_unknown() {
						ui_theme::rgb(ACCENT)
					} else {
						ui_theme::rgb(WB_TEXT_MUTED)
					})
					.child(if choice.description.is_empty() {
						choice.name
					} else {
						format!("{}: {}", choice.name, choice.description)
					})
					.on_click(cx.listener(move |shell, _, _, cx| {
						shell.conversations.select_service_tier(id.clone());
						shell.synchronize_conversations(cx);
						cx.notify();
					})),
			);
		}
	}

	row.into_any_element()
}

fn conversation_header_state(shell: &Shell) -> (&'static str, u32, String) {
	let selected_task = shell.quick.selected_task();
	let feedback_conversation = shell
		.quick
		.selected
		.as_ref()
		.or_else(|| shell.pending_submission.as_ref().map(|pending| &pending.conversation_id));
	let state_label = if shell.creating_new {
		"New conversation"
	} else {
		selected_task
			.map_or("No conversation selected", |task| conversation_state_label(task.state))
	};
	let state_color = selected_task.map_or(BLUE, |task| conversation_state_color(task.state));
	let detail = shell
		.input_status
		.as_ref()
		.map(SharedString::to_string)
		.or_else(|| conversation_refresh_status(shell.quick.refresh))
		.or_else(|| {
			(shell.quick.command_conversation_id.as_ref() == feedback_conversation)
				.then(|| command_status(shell.quick.command))
				.flatten()
				.map(str::to_owned)
		})
		.or_else(|| {
			selected_task
				.is_some_and(|task| task.state == ConversationState::OutcomeUnknown)
				.then(|| "Checking the interrupted turn…".to_owned())
		})
		.or_else(|| {
			selected_task
				.and_then(|task| task.recovery_action)
				.map(recovery_action_label)
				.map(str::to_owned)
		})
		.unwrap_or_else(|| conversation_load_status(shell.quick.load).to_owned());

	(state_label, state_color, detail)
}

fn conversations_content(shell: &Shell, cx: &mut Context<Shell>) -> AnyElement {
	let (state_label, state_color, detail) = conversation_header_state(shell);

	gpui::div()
		.flex_1()
		.min_w_0()
		.min_h_0()
		.flex()
		.when(shell.left_sidebar_mounted, |content| {
			content.child(animated_horizontal_panel_slot(
				"conversation-sidebar-motion",
				shell.left_sidebar_visible,
				shell.left_sidebar_motion_generation,
				WORKBENCH_SESSION_SIDEBAR_WIDTH,
				conversation_session_sidebar(shell, cx),
			))
		})
		.child(
			gpui::div()
				.flex_1()
				.min_w_0()
				.min_h_0()
				.flex()
				.child(
					gpui::div()
						.flex_1()
						.min_w_0()
						.min_h_0()
						.flex()
						.flex_col()
						.bg(ui_theme::rgba(CONTENT_MATERIAL))
						.child(
							gpui::div()
								.h(gpui::px(44.0))
								.min_h(gpui::px(44.0))
								.px_5()
								.flex()
								.items_center()
								.gap_3()
								.border_b_1()
								.border_color(ui_theme::rgba(0xffffff0d))
								.child(
									gpui::div()
										.size(gpui::px(6.0))
										.rounded_full()
										.bg(ui_theme::rgb(state_color)),
								)
								.child(
									gpui::div()
										.text_size(typography::text_size(11.0))
										.font_weight(FontWeight::MEDIUM)
										.text_color(ui_theme::rgb(WB_TEXT))
										.child(state_label),
								)
								.child(
									gpui::div()
										.flex_1()
										.min_w_0()
										.overflow_hidden()
										.whitespace_nowrap()
										.text_ellipsis()
										.text_size(typography::text_size(11.0))
										.text_color(ui_theme::rgb(WB_TEXT_FAINT))
										.child(detail),
								)
								.child(history_page_controls(shell, cx)),
						)
						.child(conversation_transcript(
							&shell.quick,
							shell.history.as_ref(),
							shell.pending_submission.as_ref(),
						))
						.child(conversation_composer(shell, cx)),
				)
				.when(shell.inspector_mounted, |content| {
					content.child(animated_horizontal_panel_slot(
						"workbench-inspector-motion",
						shell.inspector_visible,
						shell.inspector_motion_generation,
						WORKBENCH_INSPECTOR_WIDTH,
						workbench_inspector(shell, cx),
					))
				}),
		)
		.into_any_element()
}

fn native_process_summary(value: Option<&NativeProcessDiagnostics>) -> String {
	match value {
		None => "No process measurements yet.".into(),
		Some(NativeProcessDiagnostics::Inactive) => "No agent running.".into(),
		Some(NativeProcessDiagnostics::Unsupported) =>
			"Process diagnostics unsupported by this Codex version.".into(),
		Some(NativeProcessDiagnostics::Unavailable) =>
			"Process details unavailable. Refresh to retry.".into(),
		Some(NativeProcessDiagnostics::Available {
			process_id,
			resident_memory_bytes,
			physical_footprint_bytes,
		}) => format!(
			"PID: {process_id}\nResident: {}\nPhysical footprint: {}",
			native_memory_summary(*resident_memory_bytes),
			native_memory_summary(*physical_footprint_bytes)
		),
	}
}

fn native_memory_summary(value: Option<u64>) -> String {
	value.map_or_else(
		|| "Not reported".into(),
		|bytes| format!("{:.1} MiB", bytes as f64 / 1_048_576.),
	)
}

fn connection_status(presentation: ConnectionPresentation) -> AnyElement {
	gpui::div()
		.id("connection-status")
		.role(Role::Status)
		.aria_label(format!("Connection: {}", presentation.label))
		.h(gpui::px(42.0))
		.min_h(gpui::px(42.0))
		.px_6()
		.flex()
		.items_center()
		.gap_3()
		.border_t_1()
		.border_color(ui_theme::rgba(0xffffff0d))
		.bg(ui_theme::rgba(0x00000016))
		.font_family(typography::text_family())
		.text_size(typography::text_size(11.0))
		.text_color(ui_theme::rgb(WB_TEXT_FAINT))
		.child(gpui::div().size(gpui::px(6.0)).rounded_full().bg(ui_theme::rgb(presentation.color)))
		.child(gpui::div().w(gpui::px(110.0)).min_w(gpui::px(110.0)).child(presentation.label))
		.child(
			gpui::div()
				.min_w_0()
				.overflow_hidden()
				.whitespace_nowrap()
				.text_ellipsis()
				.child(presentation.detail),
		)
		.into_any_element()
}

fn destination_content(
	shell: &Shell,
	presentation: ConnectionPresentation,
	refresh_focus: FocusHandle,
	window: &mut Window,
	cx: &mut Context<Shell>,
) -> AnyElement {
	let selected = shell.selected;

	match selected {
		Destination::Agent => {
			return gpui::div()
				.id("destination-content")
				.flex_1()
				.min_w_0()
				.min_h_0()
				.flex()
				.child(shell.agent.clone())
				.into_any_element();
		},
		Destination::Conversations => {
			return gpui::div()
				.id("destination-content")
				.role(Role::Main)
				.aria_label("Codex Workbench")
				.flex_1()
				.min_w_0()
				.min_h_0()
				.flex()
				.flex_col()
				.child(conversations_content(shell, cx))
				.into_any_element();
		},
		_ => {},
	}

	let content = placeholder_content(selected);

	gpui::div()
		.id("destination-content")
		.role(Role::Main)
		.aria_label(format!("{} destination", selected.label()))
		.flex_1()
		.min_w_0()
		.h_full()
		.flex()
		.flex_col()
		.bg(ui_theme::rgba(CONTENT_MATERIAL))
		.child(destination_header(selected, &shell.health, refresh_focus, window, cx))
		.child(content)
		.child(connection_status(presentation))
		.into_any_element()
}

fn settings_navigation(
	shell: &Shell,
	selected_index: usize,
	window: &mut Window,
	cx: &mut Context<Shell>,
) -> AnyElement {
	let mut rows = Vec::with_capacity(SETTINGS_SECTIONS.len());
	let position =
		ui_motion::value("settings-selection-position", selected_index as f32, window, cx);
	let selection = if shell.settings_selected == Destination::Accounts {
		ColorScheme::current().usage_chart_ink().opacity(0.15)
	} else {
		ui_theme::rgba(SELECTED_FILL)
	};

	for (section_index, (destination, category, label)) in SETTINGS_SECTIONS.into_iter().enumerate()
	{
		let symbol = match category {
			Some(SettingsCategory::General) => workspace_symbols::Symbol::Settings,
			Some(SettingsCategory::Agents) => workspace_symbols::Symbol::Agents,
			Some(SettingsCategory::Appearance) => workspace_symbols::Symbol::Eye,
			Some(SettingsCategory::Shortcuts) => workspace_symbols::Symbol::Keyboard,
			Some(SettingsCategory::Components) => workspace_symbols::Symbol::Graph,
			None if destination == Destination::Accounts => workspace_symbols::Symbol::TeamMembers,
			None => workspace_symbols::Symbol::Waveform,
		};

		rows.push(
			gpui::div()
				.id(SharedString::from(format!("settings-section-{label}")))
				.debug_selector(move || format!("settings-section-{label}"))
				.role(Role::Tab)
				.aria_label(label)
				.aria_selected(section_index == selected_index)
				.track_focus(&shell.settings_focus[section_index])
				.key_context("Destination")
				.on_action(cx.listener(move |s, _: &ActivateDestination, _, cx| {
					if let Some(category) = category {
						s.settings.update(cx, |settings, cx| {
							settings.category = category;

							cx.notify();
						});
					}

					s.select_settings_section(destination, cx);
				}))
				.on_action(cx.listener(Shell::focus_next))
				.on_action(cx.listener(Shell::focus_previous))
				.h(gpui::px(SETTINGS_NAV_ROW_HEIGHT))
				.flex_none()
				.px_2()
				.rounded(gpui::px(6.0))
				.flex()
				.items_center()
				.cursor_pointer()
				.hover(|row| row.bg(ui_theme::rgba(ui_theme::HOVER_FILL)))
				.active(|row| row.bg(ui_theme::rgba(PRESSED_FILL)))
				.on_click(cx.listener(move |s, _, _, cx| {
					if let Some(category) = category {
						s.settings.update(cx, |settings, cx| {
							settings.category = category;

							cx.notify();
						});
					}

					s.select_settings_section(destination, cx);
				}))
				.gap(gpui::px(8.0))
				.child(workspace_symbols::icon_sized(symbol, 13.))
				.child(label)
				.smooth()
				.into_any_element(),
		);
	}

	settings_navigation_surface()
		.child(
			gpui::div()
				.relative()
				.flex_none()
				.flex()
				.flex_col()
				.gap(gpui::px(SETTINGS_NAV_ROW_GAP))
				.child(
					gpui::div()
						.debug_selector(|| "settings-navigation-selection".into())
						.absolute()
						.left_0()
						.top(gpui::px(position * (SETTINGS_NAV_ROW_HEIGHT + SETTINGS_NAV_ROW_GAP)))
						.w_full()
						.h(gpui::px(SETTINGS_NAV_ROW_HEIGHT))
						.rounded(gpui::px(6.))
						.bg(selection),
				)
				.children(rows),
		)
		.into_any_element()
}

fn settings_navigation_surface() -> Div {
	gpui::div()
		.tab_group()
		.debug_selector(|| "settings-navigation-pane".into())
		.overflow_hidden()
		.w(gpui::px(176.0))
		.min_w(gpui::px(176.0))
		.h_full()
		.p_4()
		.flex()
		.flex_col()
		.gap(gpui::px(3.0))
		.text_size(typography::text_size(SETTINGS_LABEL_SIZE))
		.line_height(typography::text_size(18.0))
		.border_r(gpui::px(1.))
		.border_color(ui_theme::rgba(PANEL_DIVIDER))
}

fn settings_workspace_content(
	shell: &Shell,
	refresh_focus: FocusHandle,
	window: &mut Window,
	cx: &mut Context<Shell>,
) -> AnyElement {
	let selected = shell.settings_selected;
	let tab = shell.settings_tab_index(cx);
	let navigation = settings_navigation(shell, tab, window, cx);
	let panel = gpui::div()
		.debug_selector(|| "settings-content-pane".into())
		.flex_1()
		.min_w_0()
		.min_h_0()
		.h_full()
		.overflow_hidden()
		.flex()
		.flex_col();
	let content = if selected == Destination::Settings {
		panel
			.child(gpui::div().flex_1().min_h_0().overflow_hidden().child(shell.settings.clone()))
			.into_any_element()
	} else {
		panel
			.child(
				ui_theme::settings_header_inset().child(
					gpui::div()
						.w_full()
						.max_w(gpui::px(SETTINGS_WIDTH))
						.flex()
						.items_center()
						.justify_between()
						.child(if selected == Destination::Accounts {
							ui_theme::settings_title("Accounts").into_any_element()
						} else {
							diagnostics::title().into_any_element()
						})
						.when(selected == Destination::Health, |d| {
							d.child(diagnostics::controls(shell, refresh_focus, window, cx))
						}),
				),
			)
			.child(if selected == Destination::Accounts {
				accounts_content(shell, window, cx)
			} else {
				diagnostics::content(shell)
			})
			.into_any_element()
	};

	gpui::div()
		.id("settings-workspace")
		.role(Role::Main)
		.aria_label("Settings")
		.overflow_hidden()
		.flex_1()
		.min_w_0()
		.min_h_0()
		.flex()
		.child(navigation)
		.child(
			gpui::div().tab_group().tab_index(1).flex_1().min_w_0().min_h_0().flex().child(
				ui_motion::arrival(SETTINGS_SECTIONS[tab].2, content).starting_opacity(0.40),
			),
		)
		.into_any_element()
}

fn composer_send(can_send: bool, cx: &mut Context<Shell>) -> AnyElement {
	gpui::div()
		.id("conversation-send")
		.debug_selector(|| "conversation-send".into())
		.role(Role::Button)
		.aria_label("Send message")
		.when(!can_send, |element| {
			element.aria_label("Send unavailable. Check conversation status")
		})
		.h(gpui::px(23.0))
		.min_h(gpui::px(23.0))
		.px_3()
		.flex()
		.items_center()
		.justify_center()
		.rounded(gpui::px(7.0))
		.bg(if can_send { ui_theme::rgb(WB_TEXT) } else { ui_theme::rgba(0xffffff08) })
		.text_size(typography::text_size(11.0))
		.font_weight(FontWeight::SEMIBOLD)
		.text_color(if can_send { ui_theme::rgb(WB_CANVAS) } else { ui_theme::rgb(WB_TEXT_FAINT) })
		.when(can_send, |element| {
			element
				.cursor_pointer()
				.hover(|element| element.opacity(0.9))
				.active(|element| element.opacity(0.72))
				.focus_visible(|element| element.border_1().border_color(ui_theme::rgb(WB_BLUE)))
				.on_click(cx.listener(|shell, _, window, cx| {
					shell.submit_conversation(window, cx);
				}))
		})
		.child("Send")
		.into_any_element()
}

fn composer_interrupt(can_interrupt: bool, cx: &mut Context<Shell>) -> AnyElement {
	gpui::div()
		.id("conversation-interrupt")
		.role(Role::Button)
		.aria_label("Interrupt active turn")
		.h(gpui::px(23.0))
		.min_h(gpui::px(23.0))
		.px_3()
		.flex()
		.items_center()
		.justify_center()
		.rounded(gpui::px(7.0))
		.border_1()
		.border_color(ui_theme::rgba(0xffffff12))
		.text_size(typography::text_size(11.0))
		.text_color(if can_interrupt {
			ui_theme::rgb(WB_TEXT_MUTED)
		} else {
			ui_theme::rgb(WB_TEXT_FAINT)
		})
		.when(can_interrupt, |element| {
			element
				.cursor_pointer()
				.hover(|element| element.bg(ui_theme::rgba(crate::ui_theme::HOVER_FILL)))
				.active(|element| element.bg(ui_theme::rgba(PRESSED_FILL)))
				.focus_visible(|element| element.border_color(ui_theme::rgb(WB_BLUE)))
				.on_click(cx.listener(|shell, _, window, cx| {
					shell.interrupt_conversation(window, cx);
				}))
		})
		.child("Stop")
		.into_any_element()
}

fn composer_recover(
	can_recover: bool,
	recovery_label: &'static str,
	cx: &mut Context<Shell>,
) -> AnyElement {
	gpui::div()
		.id("conversation-recover")
		.debug_selector(|| "conversation-recover".into())
		.role(Role::Button)
		.aria_label(recovery_label)
		.h(gpui::px(23.0))
		.min_h(gpui::px(23.0))
		.px_3()
		.flex()
		.items_center()
		.justify_center()
		.rounded(gpui::px(7.0))
		.border_1()
		.border_color(if can_recover {
			ui_theme::rgb(crate::ui_theme::WARNING).opacity(0.33)
		} else {
			ui_theme::rgba(0xffffff10)
		})
		.text_size(typography::text_size(11.0))
		.text_color(if can_recover {
			ui_theme::rgb(WB_WARNING)
		} else {
			ui_theme::rgb(WB_TEXT_FAINT)
		})
		.when(can_recover, |element| {
			element
				.cursor_pointer()
				.hover(|element| element.bg(ui_theme::rgb(crate::ui_theme::WARNING).opacity(0.07)))
				.active(|element| element.opacity(0.72))
				.on_click(cx.listener(|shell, _, window, cx| {
					shell.recover_conversation(window, cx);
				}))
		})
		.child(recovery_label)
		.into_any_element()
}

fn composer_model_control(model_label: String, cx: &mut Context<Shell>) -> AnyElement {
	gpui::div()
		.id("conversation-model")
		.role(Role::Button)
		.aria_label(format!("Model {model_label}; select next model"))
		.h(gpui::px(23.0))
		.px_2()
		.flex()
		.items_center()
		.rounded(gpui::px(6.0))
		.border_1()
		.border_color(ui_theme::rgba(0xffffff10))
		.bg(ui_theme::rgba(0x00000018))
		.font_family(typography::text_family())
		.text_size(typography::text_size(11.0))
		.text_color(ui_theme::rgb(WB_TEXT_MUTED))
		.cursor_pointer()
		.hover(|element| {
			element.bg(ui_theme::rgba(ui_theme::HOVER_FILL)).text_color(ui_theme::rgb(WB_TEXT))
		})
		.active(|element| element.opacity(0.72))
		.on_click(cx.listener(|shell, _, _, cx| shell.cycle_conversation_model(cx)))
		.child(model_label)
		.into_any_element()
}

fn composer_fast_control(fast_enabled: bool, cx: &mut Context<Shell>) -> AnyElement {
	gpui::div()
		.id("conversation-fast")
		.role(Role::Button)
		.aria_label(if fast_enabled { "Fast mode on" } else { "Fast mode off" })
		.hover_hint("Priority processing can cost more than Standard.")
		.h(gpui::px(23.0))
		.px_2()
		.flex()
		.items_center()
		.gap_1()
		.rounded(gpui::px(6.0))
		.border_1()
		.border_color(if fast_enabled {
			ui_theme::rgba(SELECTED_BORDER)
		} else {
			ui_theme::rgba(0xffffff10)
		})
		.bg(if fast_enabled {
			ui_theme::rgba(CONTROL_SELECTED_FILL)
		} else {
			ui_theme::rgba(0x00000018)
		})
		.font_family(typography::text_family())
		.text_size(typography::text_size(11.0))
		.text_color(if fast_enabled {
			ui_theme::rgb(WB_TEXT)
		} else {
			ui_theme::rgb(WB_TEXT_MUTED)
		})
		.cursor_pointer()
		.hover(move |element| {
			element
				.bg(ui_theme::rgba(if fast_enabled {
					CONTROL_SELECTED_HOVER
				} else {
					ui_theme::HOVER_FILL
				}))
				.text_color(ui_theme::rgb(WB_TEXT))
		})
		.active(|element| element.opacity(0.72))
		.on_click(cx.listener(|shell, _, _, cx| shell.toggle_conversation_fast(cx)))
		.child(gpui::div().size(gpui::px(4.0)).rounded_full().bg(if fast_enabled {
			ui_theme::rgb(WB_TEXT)
		} else {
			ui_theme::rgb(WB_TEXT_FAINT)
		}))
		.child("Fast")
		.into_any_element()
}

fn composer_effort_control(effort_label: String, cx: &mut Context<Shell>) -> AnyElement {
	gpui::div()
		.id("conversation-effort")
		.role(Role::Button)
		.aria_label(format!("Reasoning effort {effort_label}; select next effort"))
		.h(gpui::px(23.0))
		.px_2()
		.flex()
		.items_center()
		.rounded(gpui::px(6.0))
		.border_1()
		.border_color(ui_theme::rgba(0xffffff10))
		.bg(ui_theme::rgba(0x00000018))
		.font_family(typography::text_family())
		.text_size(typography::text_size(11.0))
		.text_color(ui_theme::rgb(WB_TEXT_MUTED))
		.cursor_pointer()
		.hover(|element| {
			element.bg(ui_theme::rgba(ui_theme::HOVER_FILL)).text_color(ui_theme::rgb(WB_TEXT))
		})
		.active(|element| element.opacity(0.72))
		.on_click(cx.listener(|shell, _, _, cx| shell.cycle_conversation_effort(cx)))
		.child(effort_label)
		.into_any_element()
}

fn topbar_sessions_toggle(
	shell: &Shell,
	left_sidebar_visible: bool,
	cx: &mut Context<Shell>,
) -> AnyElement {
	ui_theme::titlebar_button()
		.id("toggle-left-sidebar")
		.role(Role::Button)
		.aria_label("Toggle conversation sidebar")
		.aria_expanded(left_sidebar_visible)
		.hover_hint(shortcuts::hint("Toggle sessions", &ToggleSidebar, cx))
		.w_auto()
		.px_3()
		.border_1()
		.border_color(if left_sidebar_visible {
			ui_theme::rgba(0xffffff20)
		} else {
			ui_theme::rgba(0xffffff10)
		})
		.bg(if left_sidebar_visible {
			ui_theme::rgba(0xffffff10)
		} else {
			ui_theme::rgba(0x00000000)
		})
		.text_color(if left_sidebar_visible {
			ui_theme::rgb(WB_TEXT)
		} else {
			ui_theme::rgb(WB_TEXT_MUTED)
		})
		.cursor_pointer()
		.occlude()
		.on_mouse_down(MouseButton::Left, |_, window, cx| {
			window.prevent_default();
			cx.stop_propagation();
		})
		.hover(|element| {
			element.bg(ui_theme::rgba(ui_theme::HOVER_FILL)).text_color(ui_theme::rgb(WB_TEXT))
		})
		.active(|element| element.bg(ui_theme::rgba(PRESSED_FILL)))
		.focus_visible(|element| element.border_color(ui_theme::rgb(WB_BLUE)))
		.on_click(cx.listener(|shell, _, _, cx| {
			shell.set_left_sidebar_visible(!shell.left_sidebar_visible, cx);
		}))
		.relative()
		.child(shell.titlebar.bordered_control(1.))
		.child("Sessions")
		.into_any_element()
}

fn topbar_inspector_toggle(
	shell: &Shell,
	inspector_visible: bool,
	cx: &mut Context<Shell>,
) -> AnyElement {
	ui_theme::titlebar_button()
		.id("toggle-inspector")
		.role(Role::Button)
		.aria_label("Toggle conversation context")
		.aria_expanded(inspector_visible)
		.hover_hint(shortcuts::hint("Toggle context", &ToggleInspector, cx))
		.w_auto()
		.px_3()
		.border_1()
		.border_color(if inspector_visible {
			ui_theme::rgba(0xffffff20)
		} else {
			ui_theme::rgba(0xffffff10)
		})
		.bg(if inspector_visible { ui_theme::rgba(0xffffff10) } else { ui_theme::rgba(0x00000000) })
		.text_color(if inspector_visible {
			ui_theme::rgb(WB_TEXT)
		} else {
			ui_theme::rgb(WB_TEXT_MUTED)
		})
		.cursor_pointer()
		.occlude()
		.on_mouse_down(MouseButton::Left, |_, window, cx| {
			window.prevent_default();
			cx.stop_propagation();
		})
		.hover(|element| {
			element.bg(ui_theme::rgba(ui_theme::HOVER_FILL)).text_color(ui_theme::rgb(WB_TEXT))
		})
		.active(|element| element.bg(ui_theme::rgba(PRESSED_FILL)))
		.focus_visible(|element| element.border_color(ui_theme::rgb(WB_BLUE)))
		.on_click(cx.listener(|shell, _, _, cx| {
			shell.set_inspector_visible(!shell.inspector_visible, cx);
		}))
		.relative()
		.child(shell.titlebar.bordered_control(1.))
		.child("Context")
		.into_any_element()
}

fn account_pool_header(shell: &Shell, cx: &mut Context<Shell>) -> AnyElement {
	let emails_visible = shell.account_emails.visible;

	gpui::div()
		.id("account-toolbar")
		.debug_selector(|| "account-toolbar".into())
		.flex_none()
		.flex()
		.flex_col()
		.gap(gpui::px(16.))
		.child(ui_theme::settings_panel(ui_theme::settings_row().child(ui_theme::settings_label(
			"Codex sign-in",
			"Use the arrows beside an account to switch Codex. Decodex chooses an enabled account automatically.",
		))))
		.child(
			gpui::div()
				.flex()
				.items_center()
				.justify_between()
				.gap_3()
				.child(
					ui_theme::settings_button_base(
						"account-email-visibility",
						if emails_visible { "Hide emails" } else { "Show emails" },
					)
					.debug_selector(|| "account-email-visibility".into())
					.aria_label(if emails_visible {
						"Hide email addresses"
					} else {
						"Show email addresses"
					})
					.on_click(cx.listener(|shell, _, _, cx| shell.toggle_account_emails(cx))),
				)
				.when(
					shell.account_login_task.is_some()
						|| (shell.accounts.load == AccountsLoadState::Ready
							&& shell.account_login.is_some()),
					|row| row.child(account_login_controls(shell, cx)),
				),
		)
		.into_any_element()
}

fn account_row_identity(
	account: &AccountDto,
	presentation: &AccountRowPresentation,
	cx: &mut Context<Shell>,
) -> AnyElement {
	let enabled = account.enabled;
	let email = presentation.email.as_deref();
	let click = account.account_id.clone();
	let key = click.clone();
	let index = presentation.index;

	gpui::div()
		.id(SharedString::from(format!("account-identity-{}", account.account_id.as_str())))
		.debug_selector(move || format!("account-identity-{index}"))
		.role(Role::Button)
		.aria_label(format!("Activity and reset cards for {}", account.alias.as_str()))
		.aria_expanded(presentation.expanded)
		.tab_stop(true)
		.when_some(email.map(str::to_owned), |row, email| row.hover_hint(email.clone()))
		.flex_1()
		.min_w_0()
		.flex()
		.items_center()
		.gap_2()
		.on_click(cx.listener(move |s, _, _, cx| {
			s.toggle_account_activity(click.clone(), cx);
			cx.stop_propagation();
		}))
		.on_key_down(cx.listener(move |s, event: &KeyDownEvent, _, cx| {
			if !event.is_held && ["enter", "space"].contains(&event.keystroke.key.as_str()) {
				s.toggle_account_activity(key.clone(), cx);
				cx.stop_propagation();
			}
		}))
		.child(
			gpui::div()
				.min_w_0()
				.flex()
				.flex_col()
				.gap(gpui::px(2.))
				.child(
					gpui::div()
						.overflow_hidden()
						.whitespace_nowrap()
						.text_ellipsis()
						.text_size(typography::text_size(SETTINGS_LABEL_SIZE))
						.font_weight(FontWeight::MEDIUM)
						.text_color(if enabled {
							ui_theme::rgb(WB_TEXT)
						} else {
							ui_theme::rgb(WB_TEXT_FAINT)
						})
						.child(email.unwrap_or(account.alias.as_str()).to_owned()),
				)
				.when(
					!account_needs_login(account)
						&& account.lifecycle_readiness != AccountLifecycleReadinessDto::Ready,
					|row| {
						row.child(
							gpui::div()
								.flex()
								.items_center()
								.gap_2()
								.font_family(typography::text_family())
								.text_size(typography::text_size(SETTINGS_HELP_SIZE))
								.text_color(ui_theme::rgb(WB_TEXT_FAINT))
								.child(account_readiness_status(account)),
						)
					},
				),
		)
		.children(presentation.plan.as_ref().map(|plan| {
			gpui::div()
				.flex_none()
				.max_w(gpui::relative(0.4))
				.truncate()
				.text_size(typography::text_size(SETTINGS_HELP_SIZE))
				.text_color(ui_theme::rgb(WB_TEXT_MUTED))
				.child(plan.as_str().to_owned())
		}))
		.child(workspace_symbols::process_chevron(
			SharedString::from(format!("account-details-chevron-{index}")),
			presentation.expanded,
		))
		.into_any_element()
}

fn conversation_session_rows(shell: &Shell, cx: &mut Context<Shell>) -> Vec<AnyElement> {
	let selected = shell.quick.selected.clone();

	shell
		.quick
		.tasks
		.iter()
		.enumerate()
		.map(|(index, task)| {
			let conversation_id = task.conversation_id.clone();
			let short_id = task.conversation_id.as_str().chars().take(8).collect::<String>();
			let is_selected = selected.as_ref() == Some(&task.conversation_id);
			let state = task.state;
			let label = task.title.as_str().to_owned();

			gpui::div()
				.id(("conversation-row", index))
				.role(Role::Tab)
				.tab_index(index as isize)
				.key_context("ConversationRow")
				.aria_label(format!("{}, {}", label, conversation_state_label(state)))
				.aria_selected(is_selected)
				.w_full()
				.min_h(gpui::px(52.0))
				.px_3()
				.py_2()
				.flex()
				.flex_col()
				.justify_center()
				.gap_1()
				.rounded(gpui::px(9.0))
				.border_1()
				.border_color(if is_selected {
					ui_theme::rgba(0xffffff18)
				} else {
					ui_theme::rgba(0x00000000)
				})
				.bg(if is_selected {
					ui_theme::rgba(0xffffff0f)
				} else {
					ui_theme::rgba(0x00000000)
				})
				.text_size(typography::text_size(11.0))
				.text_color(if is_selected {
					ui_theme::rgb(WB_TEXT)
				} else {
					ui_theme::rgb(WB_TEXT_MUTED)
				})
				.hover(|element| {
					element
						.bg(ui_theme::rgba(crate::ui_theme::HOVER_FILL))
						.text_color(ui_theme::rgb(WB_TEXT))
				})
				.active(|element| element.bg(ui_theme::rgba(PRESSED_FILL)))
				.focus_visible(|element| element.border_color(ui_theme::rgb(WB_BLUE)))
				.cursor_pointer()
				.on_click(cx.listener(move |shell, _, window, cx| {
					shell.choose_conversation(conversation_id.clone(), window, cx);
				}))
				.on_action(cx.listener({
					let conversation_id = task.conversation_id.clone();

					move |shell, _: &ActivateConversationRow, window, cx| {
						shell.choose_conversation(conversation_id.clone(), window, cx);
					}
				}))
				.child(
					gpui::div()
						.w_full()
						.min_w_0()
						.flex()
						.items_center()
						.gap_2()
						.child(
							gpui::div()
								.size(gpui::px(5.0))
								.min_w(gpui::px(5.0))
								.rounded_full()
								.bg(ui_theme::rgb(conversation_state_color(state))),
						)
						.child(
							gpui::div()
								.flex_1()
								.min_w_0()
								.overflow_hidden()
								.whitespace_nowrap()
								.text_ellipsis()
								.child(label),
						),
				)
				.child(
					gpui::div()
						.pl(gpui::px(13.0))
						.font_family(typography::text_family())
						.text_size(typography::text_size(11.0))
						.text_color(ui_theme::rgb(WB_TEXT_FAINT))
						.child(format!("{} ({short_id})", conversation_state_label(state))),
				)
		})
		.map(IntoElement::into_any_element)
		.collect()
}

fn conversation_sessions_header(shell: &Shell, cx: &mut Context<Shell>) -> AnyElement {
	let can_control = shell.quick.can_submit
		&& shell.quick.selected_task().is_some_and(|task| task.state == ConversationState::Ready);
	let can_refresh_all =
		shell.quick.can_submit && shell.quick.load == ConversationsLoadState::Ready;
	let refresh_status = conversation_refresh_status(shell.quick.refresh);
	let refresh_label = match shell.quick.refresh {
		ConversationRefreshState::Refreshing { completed, total, .. } => {
			format!("{completed}/{total}")
		},
		_ => "↻".to_owned(),
	};
	let refresh_text_size =
		if matches!(shell.quick.refresh, ConversationRefreshState::Refreshing { .. }) {
			8.0
		} else {
			12.0
		};

	gpui::div()
		.h(gpui::px(48.0))
		.min_h(gpui::px(48.0))
		.px_3()
		.flex()
		.items_center()
		.justify_between()
		.border_b_1()
		.border_color(ui_theme::rgba(0xffffff0d))
		.child(
			gpui::div()
				.min_w_0()
				.flex()
				.flex_col()
				.gap_1()
				.font_weight(FontWeight::SEMIBOLD)
				.text_size(typography::text_size(11.0))
				.text_color(ui_theme::rgb(WB_TEXT))
				.relative()
				.child(shell.titlebar.control())
				.child("Sessions")
				.when_some(refresh_status, |element, status| {
					element.child(
						gpui::div()
							.max_w(gpui::px(156.0))
							.overflow_hidden()
							.whitespace_nowrap()
							.text_ellipsis()
							.font_weight(FontWeight::NORMAL)
							.text_size(typography::text_size(11.0))
							.text_color(ui_theme::rgb(WB_TEXT_FAINT))
							.child(status),
					)
				}),
		)
		.child(
			gpui::div()
				.flex()
				.items_center()
				.gap_1()
				.child(conversation_refresh_button(
					can_refresh_all,
					refresh_text_size,
					refresh_label,
					cx,
				))
				.child(conversation_archive_button(can_control, cx))
				.child(
					gpui::div()
						.id("new-conversation")
						.role(Role::Button)
						.aria_label("New conversation")
						.h(gpui::px(27.0))
						.px_2()
						.flex()
						.items_center()
						.rounded(gpui::px(7.0))
						.border_1()
						.border_color(ui_theme::rgba(0xffffff14))
						.text_size(typography::text_size(11.0))
						.text_color(ui_theme::rgb(WB_TEXT_MUTED))
						.hover(|element| {
							element
								.bg(ui_theme::rgba(crate::ui_theme::HOVER_FILL))
								.text_color(ui_theme::rgb(WB_TEXT))
						})
						.active(|element| element.bg(ui_theme::rgba(PRESSED_FILL)))
						.focus_visible(|element| element.border_color(ui_theme::rgb(WB_BLUE)))
						.cursor_pointer()
						.on_click(cx.listener(|shell, _, window, cx| {
							shell.start_new_conversation(window, cx);
						}))
						.child("+ New")
						.smooth(),
				),
		)
		.into_any_element()
}

fn conversation_refresh_button(
	can_refresh_all: bool,
	refresh_text_size: f32,
	refresh_label: String,
	cx: &mut Context<Shell>,
) -> AnyElement {
	gpui::div()
		.id("refresh-conversation")
		.role(Role::Button)
		.aria_label("Sync Codex-backed conversations")
		.h(gpui::px(27.0))
		.min_w(gpui::px(27.0))
		.px_2()
		.flex()
		.items_center()
		.justify_center()
		.rounded(gpui::px(7.0))
		.text_size(typography::text_size(refresh_text_size))
		.text_color(if can_refresh_all {
			ui_theme::rgb(WB_TEXT_MUTED)
		} else {
			ui_theme::rgb(WB_TEXT_FAINT)
		})
		.when(can_refresh_all, |element| {
			element
				.cursor_pointer()
				.hover(|element| {
					element
						.bg(ui_theme::rgba(crate::ui_theme::HOVER_FILL))
						.text_color(ui_theme::rgb(WB_TEXT))
				})
				.active(|element| element.bg(ui_theme::rgba(PRESSED_FILL)))
				.on_click(cx.listener(|shell, _, window, cx| {
					shell.refresh_conversation(window, cx);
				}))
		})
		.child(refresh_label)
		.into_any_element()
}

fn conversation_archive_button(can_control: bool, cx: &mut Context<Shell>) -> AnyElement {
	gpui::div()
		.id("archive-conversation")
		.role(Role::Button)
		.aria_label("Archive selected Codex conversation")
		.h(gpui::px(27.0))
		.px_2()
		.flex()
		.items_center()
		.rounded(gpui::px(7.0))
		.text_size(typography::text_size(11.0))
		.text_color(if can_control {
			ui_theme::rgb(WB_TEXT_MUTED)
		} else {
			ui_theme::rgb(WB_TEXT_FAINT)
		})
		.when(can_control, |element| {
			element
				.cursor_pointer()
				.hover(|element| {
					element
						.bg(ui_theme::rgba(crate::ui_theme::HOVER_FILL))
						.text_color(ui_theme::rgb(WB_TEXT))
				})
				.active(|element| element.bg(ui_theme::rgba(PRESSED_FILL)))
				.on_click(cx.listener(|shell, _, window, cx| {
					shell.archive_conversation(window, cx);
				}))
		})
		.child("Archive")
		.into_any_element()
}

fn transcript_history_status(
	history: Option<&HistorySnapshot>,
	has_rows: bool,
) -> Option<&'static str> {
	history.map_or_else(
		|| (!has_rows).then_some("Conversation history disconnected."),
		|history| match history.load {
			HistoryLoadState::Inactive => (!has_rows).then_some("Select or start a conversation."),
			HistoryLoadState::InitialLoading | HistoryLoadState::RefreshingVisible =>
				Some(if has_rows {
					"Syncing earlier context"
				} else {
					"Loading conversation history"
				}),
			HistoryLoadState::PrefetchingAdjacent | HistoryLoadState::Visible => None,
			HistoryLoadState::RetryableUnavailable(_) =>
				Some("History unavailable. Reconnect or retry."),
			HistoryLoadState::ClosedUnavailable(_) => Some("History request rejected."),
		},
	)
}

#[cfg(test)]
mod tests {
	use std::{future, thread};

	#[cfg(test)] use gpui::Styled as _;
	use gpui::{self, AppContext as _, TestAppContext, VisualTestContext};
	use ui_theme::appearance;
	#[cfg(test)] use ui_theme::{ColorScheme, appearance::Theme};

	use crate::{
		client_lifecycle::{CompatibilityReason, QuarantineReason, QuarantineRecovery},
		component_runtime::{self, RequiredComponents, RuntimePreparation},
		conversations::{creation_defaults_tests, tests},
		shell::{
			self, AccountCommandRejectionDto, AccountDto, AccountLifecycleReadinessDto,
			AccountLoginInstallMode, AccountLoginMethod, AccountObservedStateDto,
			AccountQuotaStateDto, AccountQuotaWindowDto, AccountsLoadState, ClientFailure,
			ConnectionView, Context, ConversationCommandState, ConversationRecoveryAction,
			ConversationRefreshState, ConversationState, ConversationSummary,
			ConversationsLoadState, ConversationsSnapshot, Destination, DoctorComponent,
			DoctorIssue, DoctorStatus, Duration, Entity, EntityId, HealthLoadState, HealthSnapshot,
			HistoryItemDto, HistoryItemKindDto, HistoryItemStatusDto, HistoryLoadState,
			HistoryPageSource, HistorySnapshot, InspectorTab, IntoElement,
			PendingComposerSubmission, Render, Shell, TranscriptRow, Window, diagnostics, ui_theme,
		},
		ui_performance,
	};
	use decodex_protocol::Cursor;

	struct PanelControlView(Entity<Shell>);
	impl Render for PanelControlView {
		fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
			self.0.update(cx, |shell, cx| shell::agent_panel_control(shell, 0, window, cx))
		}
	}

	struct AccountPowerView(Entity<Shell>, AccountDto);
	impl Render for AccountPowerView {
		fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
			self.0.update(cx, |_, cx| shell::account_power_control(&self.1, 0, true, false, cx))
		}
	}

	pub(super) fn open_shell(
		cx: &mut TestAppContext,
	) -> (gpui::Entity<Shell>, &mut VisualTestContext) {
		cx.update(shell::bind_keys);

		cx.add_window_view(|window, cx| Shell::new(window, cx, ConnectionView::Stopped))
	}

	#[test]
	fn account_settings_primary_action_uses_the_usage_chart_palette() {
		for appearance in [Theme::Light, Theme::Dark] {
			appearance::with_theme(appearance, || {
				let palette = ColorScheme::current();
				let mut button =
					shell::account_settings_button("account-login-browser", "Add account", true);
				let style = button.style();

				assert_eq!(style.background, Some(palette.usage_chart_ink().into()));
				assert_eq!(style.text.color, Some(palette.on_usage_chart_ink().into()));
			});
		}
	}

	#[gpui::test]
	fn required_setup_gates_workspace_until_all_three_components_are_ready(
		cx: &mut TestAppContext,
	) {
		let required = RequiredComponents {
			codex: Some("runtime".into()),
			egm: Some("0.2.0".into()),
			..Default::default()
		};
		let preparation = RuntimePreparation::fixture_checking_required();

		cx.update(|cx| component_runtime::initialize(cx, preparation.clone()));

		let (shell, visual) = open_shell(cx);

		visual.update(crate::ui_frame::draw_frame);

		assert!(visual.debug_bounds("window-drag-region").is_some());
		assert!(visual.debug_bounds("startup-workspace-loading").is_some());
		assert!(visual.debug_bounds("loading-feedback-Opening workspace").is_some());
		assert!(visual.debug_bounds("decodex-required-setup").is_none());
		assert!(visual.debug_bounds("open-settings").is_none());

		visual.simulate_keystrokes("cmd-,");

		assert!(shell.read_with(visual, |shell, _| shell.overlay.is_none()));

		preparation.finish_required_fixture(required.clone());
		visual.update(crate::ui_frame::draw_frame);

		assert!(visual.debug_bounds("decodex-required-setup").is_some());
		assert!(visual.debug_bounds("required-components-install").is_some());
		assert!(visual.debug_bounds("startup-workspace-loading").is_none());

		visual.simulate_keystrokes("cmd-,");
		visual.update(crate::ui_frame::draw_frame);

		assert!(visual.debug_bounds("decodex-required-setup").is_some());

		preparation.finish_required_fixture(RequiredComponents {
			error: Some("Could not check Archify".into()),
			..required.clone()
		});
		visual.update(crate::ui_frame::draw_frame);

		assert!(visual.debug_bounds("required-components-error").is_some());
		assert!(visual.debug_bounds("open-settings").is_none());

		preparation.finish_required_fixture(RequiredComponents {
			archify: Some("3.3.5".into()),
			..required
		});
		visual.update(crate::ui_frame::draw_frame);

		assert!(visual.debug_bounds("decodex-required-setup").is_none());
		assert!(visual.debug_bounds("open-settings").is_some());
	}

	#[gpui::test]
	fn required_setup_opens_workspace_directly_when_all_components_are_installed(
		cx: &mut TestAppContext,
	) {
		let preparation = RuntimePreparation::fixture_checking_required();

		cx.update(|cx| component_runtime::initialize(cx, preparation.clone()));

		let (_, visual) = open_shell(cx);

		visual.update(crate::ui_frame::draw_frame);

		assert!(visual.debug_bounds("startup-workspace-loading").is_some());
		assert!(visual.debug_bounds("required-components-install").is_none());

		preparation.finish_required_fixture(RequiredComponents {
			codex: Some("runtime".into()),
			egm: Some("0.2.0".into()),
			archify: Some("3.3.5".into()),
			..Default::default()
		});
		visual.update(crate::ui_frame::draw_frame);

		assert!(visual.debug_bounds("startup-workspace-loading").is_none());
		assert!(visual.debug_bounds("decodex-required-setup").is_none());
		assert!(visual.debug_bounds("open-settings").is_some());
	}

	#[test]
	fn destinations_have_exact_labels_and_live_classification() {
		assert_eq!(
			Destination::ALL.map(|destination| (
				destination.label(),
				matches!(
					destination,
					Destination::Agent
						| Destination::Conversations
						| Destination::Accounts
						| Destination::Health
						| Destination::Settings
				),
			)),
			[
				("Main", true),
				("Advisor", false),
				("Projects", false),
				("History", true),
				("Runs", false),
				("Automations", false),
				("Accounts", true),
				("Diagnostics", true),
				("Settings", true),
			]
		);
	}

	#[test]
	fn conversation_arrow_selection_is_bounded_and_stable() {
		assert_eq!(shell::adjacent_conversation_index(None, 0, 1), None);
		assert_eq!(shell::adjacent_conversation_index(None, 3, 1), Some(1));
		assert_eq!(shell::adjacent_conversation_index(Some(0), 3, -1), Some(0));
		assert_eq!(shell::adjacent_conversation_index(Some(1), 3, 1), Some(2));
		assert_eq!(shell::adjacent_conversation_index(Some(2), 3, 1), Some(2));
	}

	#[gpui::test]
	fn menu_bar_account_removal_confirmation_expires_and_tracks_the_account_revision(
		cx: &mut TestAppContext,
	) {
		let (shell, visual) =
			cx.add_window_view(|window, cx| Shell::new(window, cx, ConnectionView::Stopped));

		shell.update(visual, |shell, cx| {
			shell.visual_accounts_and_health();

			let id = shell.accounts.accounts[0].account_id.clone();

			shell.logout_account(&id, cx);

			assert!(shell.account_logout_armed(&shell.accounts.accounts[0]));
			assert!(!shell.account_logout_armed(&shell.accounts.accounts[1]));

			shell.accounts.accounts[0].account_revision.0 += 1;

			assert!(!shell.account_logout_armed(&shell.accounts.accounts[0]));

			shell.logout_account(&id, cx);

			assert!(shell.account_logout_armed(&shell.accounts.accounts[0]));

			shell.pending_account_logout.as_mut().unwrap().2 = std::time::Instant::now();

			assert!(!shell.account_logout_armed(&shell.accounts.accounts[0]));

			shell.logout_account(&id, cx);

			assert!(shell.account_logout_armed(&shell.accounts.accounts[0]));
		});
	}

	#[gpui::test]
	fn accounts_distinguish_loading_empty_and_unavailable(cx: &mut TestAppContext) {
		let (shell, visual) = open_shell(cx);

		for (load, state, recovery) in [
			(AccountsLoadState::NeverRequested, "accounts-loading", None),
			(AccountsLoadState::Loading, "accounts-loading", None),
			(AccountsLoadState::Ready, "accounts-empty", None),
			(AccountsLoadState::Stale, "accounts-unavailable", Some("accounts-retry")),
			(AccountsLoadState::Unavailable, "accounts-unavailable", Some("accounts-retry")),
			(AccountsLoadState::Refused, "accounts-unavailable", Some("accounts-retry")),
			(AccountsLoadState::Offline, "accounts-unavailable", Some("accounts-open-diagnostics")),
		] {
			shell.update(visual, |s, cx| {
				s.visual_accounts_and_health();
				s.accounts.accounts.clear();

				s.accounts.load = load;
				s.settings_selected = Destination::Accounts;

				s.show_overlay(crate::shell::WorkspaceOverlay::Settings, cx);
				cx.notify();
			});

			visual.update(crate::ui_frame::draw_current_frame);

			for selector in ["accounts-loading", "accounts-empty", "accounts-unavailable"] {
				assert_eq!(visual.debug_bounds(selector).is_some(), selector == state, "{load:?}");
			}
			for selector in ["accounts-retry", "accounts-open-diagnostics"] {
				assert_eq!(
					visual.debug_bounds(selector).is_some(),
					recovery == Some(selector),
					"{load:?}"
				);
			}

			assert!(visual.debug_bounds("account-toolbar").is_none());
			assert!(visual.debug_bounds("account-email-visibility").is_none());
		}

		let diagnostics = visual.debug_bounds("accounts-open-diagnostics").unwrap();

		visual.simulate_click(diagnostics.center(), Default::default());

		assert_eq!(shell.read_with(visual, |s, _| s.settings_selected), Destination::Health);
	}

	#[gpui::test]
	fn account_recovery_controls_replace_usage_and_keep_logout(cx: &mut TestAppContext) {
		let (shell, visual) = open_shell(cx);

		for observed in [AccountObservedStateDto::Available, AccountObservedStateDto::AuthFailed] {
			shell.update(visual, |s, cx| {
				s.visual_accounts_and_health();

				s.accounts.accounts[0].observed_state = observed;
				s.settings_selected = Destination::Accounts;

				s.show_overlay(crate::shell::WorkspaceOverlay::Settings, cx);
			});

			visual.update(|window, cx| {
				window.resize(gpui::size(gpui::px(1_440.), gpui::px(1_000.)));
				window.draw(cx).clear(cx);
			});

			let needs_login = observed == AccountObservedStateDto::AuthFailed;

			for id in ["account-login-0", "account-login-warning-0"] {
				assert_eq!(visual.debug_bounds(id).is_some(), needs_login, "{id}");
			}
			for id in ["account-quota-0", "account-codex-switch-0", "account-enabled-0"] {
				assert_eq!(visual.debug_bounds(id).is_some(), !needs_login, "{id}");
			}

			assert!(visual.debug_bounds("account-logout-0").is_some());
		}
	}

	#[gpui::test]
	fn account_settings_show_positive_credit_and_usd_on_one_line(cx: &mut TestAppContext) {
		let (shell, visual) = open_shell(cx);

		shell.update(visual, |s, cx| {
			s.visual_accounts_and_health();
			s.accounts.accounts.truncate(1);

			let account = &mut s.accounts.accounts[0];

			account.five_hour_quota.result = AccountQuotaStateDto::NotApplicable;
			account.seven_day_quota.result = AccountQuotaStateDto::NotApplicable;
			s.settings_selected = Destination::Accounts;

			s.show_overlay(crate::shell::WorkspaceOverlay::Settings, cx);
		});

		visual.update(|window, _| window.resize(gpui::size(gpui::px(1_440.), gpui::px(1_000.))));

		for (balance_micros, balance_decimal, show_credits) in [
			(Some(0), None, false),
			(Some(12_500_000), None, true),
			(Some(0), Some("0.00000001"), true),
			(Some(0), Some("-0.00000001"), false),
			(None, None, false),
		] {
			shell.update(visual, |s, cx| {
				s.accounts.accounts[0].credits = Some(decodex_protocol::AccountCreditsDto {
					has_credits: true,
					unlimited: false,
					balance_micros,
					balance_decimal: balance_decimal.map(str::to_owned),
				});

				cx.notify();
			});

			visual.update(crate::ui_frame::draw_current_frame);

			let row = visual.debug_bounds("account-credit-balance");
			let amount = visual.debug_bounds("account-credit-amount");

			assert_eq!(visual.debug_bounds("account-quota-0").is_some(), show_credits);
			assert_eq!(row.is_some(), show_credits);
			assert_eq!(amount.is_some(), show_credits);

			if let (Some(row), Some(amount)) = (row, amount) {
				assert_eq!(amount.center().y, row.center().y);
				assert!(row.size.height < gpui::px(24.));
			}
		}
	}

	#[gpui::test]
	fn account_login_copy_uses_browser_link_or_device_code(cx: &mut TestAppContext) {
		let (shell, visual) = open_shell(cx);

		for (prompt, authorization_url, expected, notice) in [
			(
				serde_json::Value::Null,
				serde_json::json!("https://auth.openai.com/authorize?state=fixture"),
				"https://auth.openai.com/authorize?state=fixture",
				"Sign-in link copied.",
			),
			(
				serde_json::json!({"verification_url":"https://auth.openai.com/codex/device","user_code":"ABCD-EFGH"}),
				serde_json::Value::Null,
				"ABCD-EFGH",
				"Sign-in code copied.",
			),
		] {
			shell.update(visual, |s, cx| {
				s.visual_accounts_and_health();

				s.settings_selected = Destination::Accounts;

				s.show_overlay(crate::shell::WorkspaceOverlay::Settings, cx);

				s.account_login_task = Some(cx.background_executor().spawn(future::pending()));
				s.account_login_status = Some(
					serde_json::from_value(serde_json::json!({
						"session_id":"10000000-0000-4000-8000-000000000001",
						"state":"waiting_for_browser","prompt":prompt,"authorization_url":authorization_url
					}))
					.unwrap(),
				);

				cx.write_to_clipboard(gpui::ClipboardItem::new_string("unchanged".into()));
				cx.notify();
			});

			visual.update(|window, cx| {
				window.resize(gpui::size(gpui::px(920.), gpui::px(620.)));
				window.draw(cx).clear(cx);
			});

			let toolbar = visual.debug_bounds("account-toolbar").unwrap();
			let actions = visual.debug_bounds("account-login-controls").unwrap();
			let feedback = visual.debug_bounds("account-login-feedback").unwrap();

			assert!(visual.debug_bounds("account-login-browser").is_none());
			assert!(visual.debug_bounds("account-login-device").is_none());
			assert!(
				actions.right() <= toolbar.right(),
				"all login actions must fit the minimum window"
			);
			assert!(feedback.top() - toolbar.bottom() >= gpui::px(ui_theme::SETTINGS_GROUP_GAP));

			let bounds = visual.debug_bounds("account-login-copy").expect("sign-in copy button");

			visual.simulate_click(bounds.center(), gpui::Modifiers::default());
			visual.update(|_, cx| {
				assert_eq!(
					cx.read_from_clipboard().and_then(|item| item.text()),
					Some(expected.into())
				);
			});

			assert_eq!(
				shell.read_with(visual, |s, _| s.account_login_error.clone()),
				Some(notice.into())
			);

			shell.update(visual, |s, cx| {
				s.account_login_task = None;
				s.account_login_error = None;
				s.account_login_status.as_mut().unwrap().state =
					decodex_protocol::AccountLoginState::Completed;

				cx.notify();
			});

			visual.update(crate::ui_frame::draw_current_frame);

			assert!(visual.debug_bounds("account-login-copy").is_none());
			assert!(visual.debug_bounds("account-login-feedback").is_some());
		}
	}

	#[test]
	fn account_login_presentations_create_only_daemon_install_requests() {
		let enrollment = shell::account_login_start(AccountLoginMethod::BrowserRedirect, None)
			.expect("browser enrollment request");

		assert!(enrollment.validate().is_ok());
		assert!(matches!(
			enrollment.install_mode,
			AccountLoginInstallMode::Enroll { enabled: true, .. }
		));

		let account_id =
			EntityId::new("10000000-0000-4000-8000-000000000001").expect("account identity");
		let recovery_operation_id =
			EntityId::new("10000000-0000-4000-8000-000000000002").expect("recovery identity");
		let reauthentication = shell::account_login_start(
			AccountLoginMethod::DeviceCode,
			Some((
				account_id.clone(),
				decodex_protocol::EntityRevision(4),
				Some(recovery_operation_id.clone()),
			)),
		)
		.expect("device reauthentication request");

		assert!(matches!(
			reauthentication.install_mode,
			AccountLoginInstallMode::Reauthenticate {
				account_id: selected,
				expected_revision: decodex_protocol::EntityRevision(4),
				recovery_operation_id: Some(actual_recovery),
				..
			} if selected == account_id && actual_recovery == recovery_operation_id
		));
	}

	#[test]
	fn rejected_refresh_exposes_only_its_exact_relogin_takeover() {
		let quota = |duration_minutes| AccountQuotaWindowDto {
			duration_minutes,
			observed_at_unix_micros: None,
			result: AccountQuotaStateDto::Unknown,
		};
		let recovery_operation_id =
			EntityId::new("10000000-0000-4000-8000-000000000002").expect("recovery identity");
		let mut rejected = AccountDto {
			account_id: EntityId::new("10000000-0000-4000-8000-000000000001")
				.expect("account identity"),
			alias: decodex_protocol::WireText::new("Morgan").expect("account alias"),
			enabled: true,
			account_revision: decodex_protocol::EntityRevision(4),
			observed_state: AccountObservedStateDto::AuthFailed,
			lifecycle_readiness: AccountLifecycleReadinessDto::OperationUnsettled,
			credential_binding: None,
			unsettled_operation: None,
			credits: None,
			five_hour_quota: quota(300),
			seven_day_quota: quota(10_080),
		};

		rejected.unsettled_operation = Some(decodex_protocol::AccountUnsettledOperationDto {
			operation_id: recovery_operation_id.clone(),
			kind: decodex_protocol::AccountOperationKindDto::Refresh,
			phase: decodex_protocol::AccountOperationPhaseDto::RecoveryRequired,
			recovery_code: Some(
				decodex_protocol::WireText::new("provider_refresh_rejected")
					.expect("recovery code"),
			),
		});

		assert_eq!(
			shell::account_login_recovery_operation_id(&rejected),
			Some(recovery_operation_id)
		);
		assert_eq!(shell::account_readiness_status(&rejected), "Refresh rejected. Sign in again");

		rejected.unsettled_operation.as_mut().expect("recovery operation").recovery_code = Some(
			decodex_protocol::WireText::new("provider_access_rejected_after_refresh")
				.expect("access rejection code"),
		);

		assert!(shell::account_login_recovery_operation_id(&rejected).is_some());
		assert_eq!(shell::account_readiness_status(&rejected), "Sign in again");

		rejected.unsettled_operation.as_mut().expect("recovery operation").recovery_code = Some(
			decodex_protocol::WireText::new("credential_rotate_failed")
				.expect("other recovery code"),
		);

		assert_eq!(shell::account_login_recovery_operation_id(&rejected), None);
	}

	#[test]
	fn composer_clears_only_after_exact_submission_acceptance() {
		let conversation_id = EntityId::new("10000000-0000-4000-8000-000000000080")
			.expect("test conversation identity is canonical");
		let pending = PendingComposerSubmission {
			content: "Keep this draft until accepted.".to_owned(),
			result_generation: 7,
			conversation_id,
			turn_id: Some(
				EntityId::new("20000000-0000-4000-8000-000000000080")
					.expect("test turn identity is canonical"),
			),
			accepted: false,
		};

		assert_eq!(
			shell::pending_submission_clear_decision(&pending, 7, false, &pending.content),
			None,
			"queueing or waiting for a result must retain the composer"
		);
		assert_eq!(
			shell::pending_submission_clear_decision(&pending, 8, false, &pending.content),
			Some(false),
			"an archived-thread rejection must retain the composer"
		);
		assert_eq!(
			shell::pending_submission_clear_decision(&pending, 8, true, "A newer user edit"),
			Some(false),
			"a later accepted result must not erase newer typing"
		);
		assert_eq!(
			shell::pending_submission_clear_decision(&pending, 8, true, &pending.content),
			Some(true),
			"only exact accepted content is safe to clear"
		);
	}

	fn transcript_snapshot(
		conversation_id: &EntityId,
		live_deltas: Vec<crate::conversations::ConversationLiveDelta>,
	) -> ConversationsSnapshot {
		ConversationsSnapshot {
			model_review_message: None,
			catalog: None,
			load: ConversationsLoadState::Ready,
			command: ConversationCommandState::AwaitingResult,
			command_conversation_id: Some(conversation_id.clone()),
			submission_result_generation: 0,
			last_submission_accepted: false,
			refresh: ConversationRefreshState::Idle,
			tasks: Vec::new(),
			selected: Some(conversation_id.clone()),
			live_deltas,
			can_submit: false,
			initial_defaults_ready: false,
			model_settings_ready: false,
			execution: decodex_protocol::ConversationExecutionSettings::new(
				decodex_protocol::ConversationModel::new("gpt-5.6-sol")
					.expect("test model is valid"),
				decodex_protocol::ConversationReasoningEffort::High,
				decodex_protocol::ServiceTier::standard(),
			),
		}
	}

	fn history_item(
		history_item_id: &str,
		turn_id: &str,
		role: &str,
		text: &str,
	) -> HistoryItemDto {
		serde_json::from_value(serde_json::json!({
			"history_item_id": history_item_id,
			"turn_id": turn_id,
			"runtime_session_id": "30000000-0000-4000-8000-000000000080",
			"turn_role": role,
			"possible_side_effects": "none",
			"kind": "message",
			"status": "completed",
			"payload": {"kind": "inline", "data": {"text": text}},
			"media_type": "text/markdown",
			"metadata": {},
			"revision": 1
		}))
		.expect("test history item is valid")
	}

	fn history_snapshot(
		conversation_id: &EntityId,
		items: Vec<HistoryItemDto>,
		load: HistoryLoadState,
		source: Option<HistoryPageSource>,
	) -> HistorySnapshot {
		HistorySnapshot {
			conversation_id: Some(conversation_id.clone()),
			view_generation: 1,
			load,
			visible: source.map(|_| {
				decodex_protocol::ConversationHistoryPage { items, next_cursor: None }.into()
			}),
			visible_source: source,
			next_cursor: None,
			cursor: crate::history_pager::HistoryCursorObservation::NoContinuationObserved,
			cache_diagnostic: None,
			retained_pages: 1,
			retained_items: 0,
			retained_bytes: 0,
			can_show_previous: false,
			can_show_next: false,
			can_retry: false,
			last_stale_cancellation: None,
		}
	}

	#[test]
	fn pending_prompt_is_visible_before_the_daemon_command_finishes() {
		let conversation_id = EntityId::new("10000000-0000-4000-8000-000000000081")
			.expect("test conversation identity is canonical");
		let turn_id = EntityId::new("20000000-0000-4000-8000-000000000081")
			.expect("test turn identity is canonical");
		let snapshot = transcript_snapshot(&conversation_id, Vec::new());
		let pending = PendingComposerSubmission {
			content: "Show this immediately.".to_owned(),
			result_generation: 0,
			conversation_id,
			turn_id: Some(turn_id.clone()),
			accepted: false,
		};

		assert_eq!(
			shell::conversation_transcript_rows(&snapshot, None, Some(&pending)),
			vec![TranscriptRow::Prompt {
				turn_id: Some(turn_id),
				text: "Show this immediately.".to_owned(),
				pending: true,
			}]
		);
	}

	#[test]
	fn persisted_resume_failure_is_an_activity_not_a_user_prompt() {
		let conversation_id =
			EntityId::new("10000000-0000-4000-8000-000000000082").expect("conversation");
		let snapshot = transcript_snapshot(&conversation_id, Vec::new());
		let text = "Codex could not prepare its filesystem sandbox. This input was not sent.";
		let mut item = history_item(
			"40000000-0000-4000-8000-000000000082",
			"20000000-0000-4000-8000-000000000082",
			"user",
			text,
		);

		item.kind = HistoryItemKindDto::Status;
		item.status = HistoryItemStatusDto::Failed;

		let history = history_snapshot(
			&conversation_id,
			vec![item],
			HistoryLoadState::Visible,
			Some(HistoryPageSource::FreshServer),
		);

		assert!(
			matches!(shell::conversation_transcript_rows(&snapshot, Some(&history), None).as_slice(),
			[TranscriptRow::Activity { text: actual, status: HistoryItemStatusDto::Failed, .. }] if actual == text)
		);
	}

	#[test]
	fn assistant_chunks_coalesce_into_one_response_per_turn() {
		let conversation_id = EntityId::new("10000000-0000-4000-8000-000000000082")
			.expect("test conversation identity is canonical");
		let live_turn = EntityId::new("20000000-0000-4000-8000-000000000083")
			.expect("test live turn identity is canonical");
		let live = |item: &str, text: &str| crate::conversations::ConversationLiveDelta {
			history_item_id: EntityId::new(item).expect("test history identity is canonical"),
			conversation_id: conversation_id.clone(),
			turn_id: live_turn.clone(),
			text: decodex_protocol::HistoryText::new(text).expect("test live delta is bounded"),
		};
		let snapshot = transcript_snapshot(
			&conversation_id,
			vec![
				live("40000000-0000-4000-8000-000000000083", "Streaming "),
				live("40000000-0000-4000-8000-000000000084", "response."),
			],
		);
		let history = history_snapshot(
			&conversation_id,
			vec![
				history_item(
					"40000000-0000-4000-8000-000000000081",
					"20000000-0000-4000-8000-000000000082",
					"assistant",
					"Durable ",
				),
				history_item(
					"40000000-0000-4000-8000-000000000082",
					"20000000-0000-4000-8000-000000000082",
					"assistant",
					"response.",
				),
			],
			HistoryLoadState::Visible,
			Some(HistoryPageSource::FreshServer),
		);

		assert_eq!(
			shell::conversation_transcript_rows(&snapshot, Some(&history), None),
			vec![
				TranscriptRow::Response {
					turn_id: EntityId::new("20000000-0000-4000-8000-000000000082")
						.expect("test turn identity is canonical"),
					text: "Durable response.".to_owned(),
					live: false,
				},
				TranscriptRow::Response {
					turn_id: live_turn,
					text: "Streaming response.".to_owned(),
					live: true,
				},
			]
		);
	}

	#[test]
	fn provider_refresh_waits_until_fresh_local_history_is_visible() {
		let conversation_id = EntityId::new("10000000-0000-4000-8000-000000000084")
			.expect("test conversation identity is canonical");
		let loading =
			history_snapshot(&conversation_id, Vec::new(), HistoryLoadState::InitialLoading, None);
		let cached = history_snapshot(
			&conversation_id,
			Vec::new(),
			HistoryLoadState::RefreshingVisible,
			Some(HistoryPageSource::CachedUnverified),
		);
		let fresh = history_snapshot(
			&conversation_id,
			Vec::new(),
			HistoryLoadState::Visible,
			Some(HistoryPageSource::FreshServer),
		);

		assert!(!shell::deferred_provider_refresh_ready(
			Some(&conversation_id),
			Some(&conversation_id),
			Some(&loading)
		));
		assert!(!shell::deferred_provider_refresh_ready(
			Some(&conversation_id),
			Some(&conversation_id),
			Some(&cached)
		));
		assert!(shell::deferred_provider_refresh_ready(
			Some(&conversation_id),
			Some(&conversation_id),
			Some(&fresh)
		));
	}

	#[test]
	fn outcome_unknown_offers_safe_readback_instead_of_discarding_the_conversation() {
		let task = ConversationSummary::new(
			EntityId::new("10000000-0000-4000-8000-000000000091")
				.expect("test conversation identity is canonical"),
			decodex_protocol::ConversationTitle::new("Outcome unknown")
				.expect("test title is valid"),
			None,
			decodex_protocol::EntityRevision(3),
			1_786_000_000_000_000,
			Some(
				EntityId::new("20000000-0000-4000-8000-000000000091")
					.expect("test runtime identity is canonical"),
			),
			Some(decodex_protocol::EntityRevision(4)),
			ConversationState::OutcomeUnknown,
			None,
			None,
		)
		.expect("outcome-unknown projection is valid");

		assert_eq!(shell::conversation_recovery_presentation(Some(&task)), (true, "Retry sync"));
		assert_eq!(shell::conversation_recovery_presentation(None), (false, "Recover"));
	}

	#[test]
	fn every_connection_state_has_a_bounded_deterministic_presentation() {
		let states = [
			ConnectionView::PreparingComponents { failed: false },
			ConnectionView::PreparingComponents { failed: true },
			ConnectionView::Connecting { attempt: 2 },
			ConnectionView::Online { generation: 4, applied: Some(Cursor(9)) },
			ConnectionView::OfflineRetrying { next_attempt: 3, delay: Duration::from_millis(250) },
			ConnectionView::Incompatible(CompatibilityReason::ProtocolMinor),
			ConnectionView::Quarantined {
				reason: QuarantineReason::StableServerIdentity,
				recovery: QuarantineRecovery::OperatorRequired,
			},
			ConnectionView::ShuttingDown,
			ConnectionView::Stopped,
		];
		let labels = states.map(|state| shell::connection_presentation(state).label);

		assert_eq!(
			labels,
			[
				"Preparing Codex",
				"Codex setup failed",
				"Connecting",
				"Online",
				"Reconnecting",
				"Cannot connect",
				"Connection blocked",
				"Shutting down",
				"Disconnected",
			]
		);
	}

	#[gpui::test]
	fn status_colors_follow_theme_changes_across_settings_and_conversations(
		cx: &mut TestAppContext,
	) {
		let original = (appearance::Appearance::current(), ui_theme::ColorTheme::configured());

		for mode in [appearance::Appearance::Light, appearance::Appearance::Dark] {
			cx.update(|cx| mode.apply(cx));

			for theme in ui_theme::ColorTheme::ALL {
				cx.update(|cx| theme.apply(cx));

				let palette = theme.palette(appearance::Theme::current());

				assert_eq!(
					crate::ui_theme::rgb(
						shell::connection_presentation(ConnectionView::Online {
							generation: 4,
							applied: None
						})
						.color
					),
					gpui::rgb(palette.status_success)
				);
				assert_eq!(
					crate::ui_theme::rgb(
						shell::connection_presentation(ConnectionView::Connecting { attempt: 1 })
							.color
					),
					gpui::rgb(palette.status_info)
				);

				for (status, color) in [
					(Some(DoctorStatus::Ready), palette.status_success),
					(
						Some(DoctorStatus::Unavailable(DoctorIssue::Authentication)),
						palette.status_error,
					),
					(
						Some(DoctorStatus::Unknown(DoctorIssue::Authentication)),
						palette.status_warning,
					),
					(Some(DoctorStatus::Unknown(DoctorIssue::Disabled)), palette.text_muted),
					(None, palette.text_muted),
				] {
					assert_eq!(
						crate::ui_theme::rgb(shell::component_presentation(status).tone.color()),
						gpui::rgb(color)
					);
				}
				for (state, color) in [
					(ConversationState::Ready, palette.status_success),
					(ConversationState::Running, palette.status_info),
					(ConversationState::QuotaExhausted, palette.status_warning),
					(ConversationState::ManualRecovery, palette.status_error),
				] {
					assert_eq!(
						crate::ui_theme::rgb(shell::conversation_state_color(state)),
						gpui::rgb(color)
					);
				}
				for (load, color) in [
					(HealthLoadState::NeverRequested, palette.text_muted),
					(HealthLoadState::Loading, palette.status_info),
					(HealthLoadState::Stale, palette.status_warning),
					(HealthLoadState::Refused, palette.status_error),
				] {
					let snapshot = HealthSnapshot { load, report: None, can_refresh: false };

					assert_eq!(
						crate::ui_theme::rgb(shell::health_presentation(&snapshot).tone.color()),
						gpui::rgb(color)
					);
				}
			}
		}

		cx.update(|cx| {
			original.0.apply(cx);
			original.1.apply(cx);
		});
	}

	#[test]
	fn startup_failure_details_remain_available_outside_connection_recovery() {
		let cases = [
			(ClientFailure::ConfigurationMissing, "Client configuration is missing"),
			(ClientFailure::ConfigurationMalformed, "Client configuration is malformed"),
			(ClientFailure::UnsafeHostPath, "Client configuration path is unsafe"),
			(ClientFailure::ProfileMissing, "Selected server profile is missing"),
			(ClientFailure::ServerIdentityUnavailable, "Stable server identity is unavailable"),
		];

		for (failure, detail) in cases {
			assert_eq!(shell::startup_failure(failure), detail);
		}

		assert_eq!(
			shell::startup_failure(ClientFailure::ServiceVersionMismatch),
			"The app and service use different protocol versions."
		);
	}

	#[test]
	fn quarantine_reasons_present_one_recovery_action() {
		let cases = [
			QuarantineReason::StableServerIdentity,
			QuarantineReason::CacheCorrupt,
			QuarantineReason::ApplicationOrder,
			QuarantineReason::ApplicationConfirmation,
			QuarantineReason::StaleConnectionGeneration,
		];

		for reason in cases {
			let view = ConnectionView::Quarantined {
				reason,
				recovery: QuarantineRecovery::OperatorRequired,
			};
			let presentation = shell::connection_presentation(view);

			assert_eq!(presentation.label, "Connection blocked");
			assert!(presentation.detail.contains("Diagnostics"));
		}
	}

	#[test]
	fn route_rejections_preserve_the_quit_and_login_actions() {
		assert_eq!(
			shell::account_rejection_label(AccountCommandRejectionDto::CodexIsRunning),
			"Quit ChatGPT or Codex, then switch again."
		);
		assert_eq!(
			shell::account_rejection_label(AccountCommandRejectionDto::CredentialNeedsLogin),
			"Sign in again."
		);
	}

	#[test]
	fn native_health_keeps_missing_memory_distinct_from_zero() {
		let text = shell::native_process_summary(Some(
			&decodex_protocol::NativeProcessDiagnostics::Available {
				process_id: 42,
				resident_memory_bytes: None,
				physical_footprint_bytes: Some(0),
			},
		));

		assert!(text.contains("PID: 42"));
		assert!(text.contains("Resident: Not reported"));
		assert!(text.contains("Physical footprint: 0.0 MiB"));
		assert!(
			shell::native_process_summary(Some(
				&decodex_protocol::NativeProcessDiagnostics::Inactive
			))
			.contains("No agent running")
		);
		assert!(
			shell::native_process_summary(Some(
				&decodex_protocol::NativeProcessDiagnostics::Unsupported
			))
			.contains("unsupported")
		);
	}

	#[test]
	fn health_distinguishes_core_readiness_from_deferred_capabilities() {
		let checks = DoctorComponent::ALL
			.into_iter()
			.map(|component| {
				let status = match component {
					DoctorComponent::AppServerCapability(_) | DoctorComponent::BlobIntegrity =>
						DoctorStatus::Unknown(DoctorIssue::NotProbed),
					DoctorComponent::PluginReadiness => DoctorStatus::Unknown(DoctorIssue::Plugin),
					_ => DoctorStatus::Ready,
				};

				decodex_protocol::DoctorCheck::new(component, status)
			})
			.collect();
		let snapshot = HealthSnapshot {
			load: HealthLoadState::Ready,
			report: Some(
				decodex_protocol::DoctorReport::new(
					decodex_protocol::ServerId::new("health-ui-test")
						.expect("test server identity is valid"),
					decodex_protocol::CURRENT_VERSION,
					checks,
				)
				.expect("complete health report is valid"),
			),
			can_refresh: true,
		};

		assert_eq!(shell::health_presentation(&snapshot).label, "Local services are ready");
		assert_eq!(shell::health_presentation(&snapshot).tone, crate::ui_feedback::Tone::Success);
		assert_eq!(
			shell::health_presentation(&HealthSnapshot { report: None, ..snapshot.clone() }).tone,
			crate::ui_feedback::Tone::Warning,
			"a completed query does not make missing checks successful"
		);

		let report = snapshot.report.as_ref().unwrap();
		let mut checks = report.checks().to_vec();

		checks
			.iter_mut()
			.find(|check| check.component == DoctorComponent::Configuration)
			.unwrap()
			.status = DoctorStatus::Unavailable(DoctorIssue::NotProbed);

		let unchecked = HealthSnapshot {
			report: Some(
				decodex_protocol::DoctorReport::new(
					report.server_id().clone(),
					report.version(),
					checks,
				)
				.unwrap(),
			),
			..snapshot.clone()
		};

		assert_eq!(
			shell::health_presentation(&unchecked).label,
			"Some local checks are incomplete"
		);
		assert_eq!(
			shell::component_presentation(Some(DoctorStatus::Unknown(DoctorIssue::NotProbed)))
				.label,
			"Not checked"
		);
		assert_eq!(
			shell::component_presentation(Some(DoctorStatus::Unavailable(DoctorIssue::Disabled)))
				.label,
			"Disabled"
		);
		assert_eq!(
			shell::component_presentation(Some(DoctorStatus::Unknown(DoctorIssue::Plugin))).label,
			"Not checked"
		);
		assert!(diagnostics::issues(&snapshot).is_empty());
	}

	#[test]
	fn diagnostics_show_real_feature_failures_without_repeating_the_same_cause() {
		let snapshot = HealthSnapshot {
			load: HealthLoadState::Ready,
			report: Some(
				decodex_protocol::DoctorReport::new(
					decodex_protocol::ServerId::new("diagnostics-test").unwrap(),
					decodex_protocol::CURRENT_VERSION,
					DoctorComponent::ALL
						.into_iter()
						.map(|component| {
							let status =
								if matches!(component, DoctorComponent::AppServerCapability(_)) {
									DoctorStatus::Unavailable(DoctorIssue::Authentication)
								} else {
									DoctorStatus::Ready
								};

							decodex_protocol::DoctorCheck::new(component, status)
						})
						.collect(),
				)
				.unwrap(),
			),
			can_refresh: true,
		};

		assert_eq!(diagnostics::issues(&snapshot).len(), 1);
		assert_eq!(shell::health_presentation(&snapshot).label, "Some features need attention");

		for load in [
			HealthLoadState::Loading,
			HealthLoadState::Offline,
			HealthLoadState::Stale,
			HealthLoadState::Refused,
		] {
			assert!(diagnostics::issues(&HealthSnapshot { load, ..snapshot.clone() }).is_empty());
		}
	}

	#[gpui::test]
	fn diagnostics_results_align_and_scroll_in_a_small_settings_window(cx: &mut TestAppContext) {
		let (shell, visual) = open_shell(cx);

		shell.update(visual, |s, cx| {
			s.open_settings(Destination::Health, cx);
			s.visual_accounts_and_health();

			s.health.report = s.health.report.take().map(|report| {
				report.with_native_process(decodex_protocol::NativeProcessDiagnostics::Available {
					process_id: 42,
					resident_memory_bytes: Some(1_048_576),
					physical_footprint_bytes: None,
				})
			});
			s.connection = super::ConnectionView::Online { generation: 1, applied: None };

			cx.notify();
		});

		let settings = &mut *visual;

		settings.simulate_resize(gpui::size(gpui::px(860.), gpui::px(480.)));
		settings.update(crate::ui_frame::draw_current_frame);

		verify_diagnostic_results_scroll(&shell, settings);

		let accounts = settings.debug_bounds("settings-section-Accounts").unwrap();

		settings.simulate_click(accounts.center(), Default::default());

		assert_eq!(shell.read_with(settings, |s, _| s.settings_selected), Destination::Accounts);
		assert_eq!(shell.read_with(settings, |s, _| s.selected), Destination::Agent);
	}

	fn verify_diagnostic_results_scroll(shell: &Entity<Shell>, settings: &mut VisualTestContext) {
		let scroll = shell.read_with(settings, |s, _| s.diagnostics.scroll.clone());
		let viewport = scroll.bounds();

		assert!(viewport.size.height > gpui::px(200.) && viewport.bottom() <= gpui::px(480.));
		assert!(settings.debug_bounds("health-query-status").is_none());
		assert!(scroll.max_offset().y > gpui::px(0.));

		let connection_panel = settings.debug_bounds("health-connection-panel").unwrap();
		let page_title = settings.debug_bounds("health-page-title").unwrap();
		let connection_row = settings.debug_bounds("health-connection").unwrap();
		let online_state = settings.debug_bounds("health-connection-state").unwrap();
		let codex_group = settings.debug_bounds("health-codex-components").unwrap();
		let codex_heading = settings.debug_bounds("health-codex-components-heading").unwrap();
		let codex_row = settings.debug_bounds("health-component-0").unwrap();
		let codex_state = settings.debug_bounds("health-component-state-0").unwrap();

		assert!(viewport.contains(&codex_row.center()), "checks are immediately available");
		assert_eq!(page_title.left(), connection_panel.left());
		assert_eq!(codex_heading.left(), connection_panel.left());
		assert_eq!(
			(codex_group.left(), codex_group.right()),
			(connection_panel.left(), connection_panel.right()),
		);
		assert_eq!(
			(codex_row.left(), codex_row.right()),
			(connection_row.left(), connection_row.right()),
		);
		assert_eq!(online_state.right(), codex_state.right());
		assert!(codex_row.size.height > codex_state.size.height + gpui::px(12.));
		assert_eq!(codex_state.top(), codex_row.top() + gpui::px(6.));

		let distance = gpui::px(180.).min(scroll.max_offset().y);

		settings.simulate_event(gpui::ScrollEvent {
			position: viewport.center(),
			delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), -distance)),
			..Default::default()
		});
		settings.update(crate::ui_frame::draw_current_frame);

		assert_eq!(scroll.offset().y, -distance);

		// Clicking the bottom of the track reaches the version metadata.
		let track = settings.debug_bounds("health-scrollbar").unwrap();

		settings.simulate_click(
			gpui::point(track.center().x, track.bottom() - gpui::px(1.)),
			Default::default(),
		);
		settings.update(crate::ui_frame::draw_current_frame);

		assert!(
			(scroll.offset().y + scroll.max_offset().y).abs() <= gpui::px(1.),
			"the scrollbar reaches the bottom within layout pixel rounding"
		);

		let metadata = settings.debug_bounds("health-report-metadata").unwrap();
		let memory = settings.debug_bounds("health-detail-Resident memory").unwrap();
		let version = settings.debug_bounds("health-value-App version").unwrap();

		assert!(metadata.bottom() <= viewport.bottom());
		assert_eq!(
			(metadata.left(), metadata.right()),
			(connection_panel.left(), connection_panel.right()),
		);
		assert_eq!((memory.left(), memory.right()), (codex_row.left(), codex_row.right()));
		assert_eq!(version.right(), online_state.right());

		scroll.set_offset(gpui::point(gpui::px(0.), gpui::px(0.)));
		shell.update(settings, |_, cx| cx.notify());
		settings.update(crate::ui_frame::draw_current_frame);

		let copy = settings.debug_bounds("health-copy-report").unwrap();

		settings.simulate_click(copy.center(), Default::default());

		settings.update(|_, cx| {
			let copied = cx.read_from_clipboard().unwrap().text().unwrap();

			assert!(copied.starts_with("Decodex diagnostics\nReport state: Ready\n"));

			let json = copied.splitn(3, '\n').nth(2).unwrap();
			let report = serde_json::from_str::<decodex_protocol::DoctorReport>(json).unwrap();

			assert_eq!(Some(&report), shell.read(cx).health.report.as_ref());
		});
		// Mark retained results immediately when the connection changes.
		shell.update(settings, |s, cx| {
			s.health.load = HealthLoadState::Stale;

			cx.notify();
		});

		settings.update(crate::ui_frame::draw_current_frame);

		let previous_report = settings.debug_bounds("health-previous-report").unwrap();
		let codex = settings.debug_bounds("health-codex-components").unwrap();

		assert!(settings.debug_bounds("health-query-status").is_some());
		assert!(previous_report.bottom() <= codex.top());
		assert_eq!(codex.size, codex_group.size);
		assert!(settings.debug_bounds("health-core-components").is_some());
	}

	#[gpui::test]
	fn recorded_turn_acknowledgement_preserves_later_and_failed_input(cx: &mut TestAppContext) {
		let (shell, visual) = open_shell(cx);

		for (outcome, text, expected) in [
			(decodex_protocol::ConversationTurnOutcomeState::Completed, "Original message", ""),
			(
				decodex_protocol::ConversationTurnOutcomeState::Completed,
				"Later unsent input",
				"Later unsent input",
			),
			(
				decodex_protocol::ConversationTurnOutcomeState::Failed,
				"Original message",
				"Original message",
			),
			(
				decodex_protocol::ConversationTurnOutcomeState::NotSubmitted,
				"Original message",
				"Original message",
			),
		] {
			let (conversations, server, _original) = tests::recorded_turn_fixture(outcome);

			shell.update(visual, |s, cx| {
				s.conversations = conversations.clone();
				// Controller-only fixture; shared writer coverage uses a real store separately.
				s.ordinary_syncing = true;
				s.selected = Destination::Conversations;
				s.ordinary_owner = conversations.ordinary_editor_owner();

				s.composer.update(cx, |input, cx| input.set_content(text, cx));
				s.synchronize_conversations(cx);
			});

			visual.update(|window, cx| {
				window.resize(gpui::size(gpui::px(1_440.), gpui::px(1_000.)));
				window.draw(cx).clear(cx);
			});

			let button = visual
				.debug_bounds("ordinary-turn-acknowledge-0")
				.expect("acknowledge terminal outcome");

			visual.simulate_click(button.center(), gpui::Modifiers::default());
			shell.read_with(visual, |s, cx| {
				assert_eq!(s.composer.read(cx).content(), expected);
				assert!(s.conversations.ordinary_turn_outcomes().is_empty());
			});

			assert!(tests::take_ready_command(&conversations, &server).is_none());
		}
	}

	#[gpui::test]
	fn recorded_creation_open_button_retains_later_input_without_replay(cx: &mut TestAppContext) {
		let (shell, visual) = open_shell(cx);

		for text in ["Original creation input", "Later unsent input"] {
			let (conversations, server, original) = tests::recorded_creation_fixture(text);

			shell.update(visual, |s, cx| {
				s.conversations = conversations.clone();
				// Controller-only fixture; shared writer coverage uses a real store separately.
				s.ordinary_syncing = true;
				s.selected = Destination::Conversations;
				s.ordinary_owner = None;

				s.composer.update(cx, |input, cx| input.set_content(text, cx));
				s.synchronize_conversations(cx);
			});

			visual.update(|window, cx| {
				window.resize(gpui::size(gpui::px(1_440.), gpui::px(1_000.)));
				window.draw(cx).clear(cx);
			});

			let button = visual
				.debug_bounds("ordinary-creation-open-0")
				.expect("open saved creation button");

			visual.simulate_click(button.center(), gpui::Modifiers::default());

			let decodex_protocol::CommandPayload::CreateConversation { conversation_id, .. } =
				&original.payload
			else {
				panic!("creation")
			};

			shell.read_with(visual, |s, cx| {
				assert_eq!(
					s.composer.read(cx).content(),
					if text == "Original creation input" { "" } else { text }
				);
				assert_eq!(s.conversations.ordinary_editor_owner().as_ref(), Some(conversation_id));
				assert!(s.conversations.ordinary_creation_receipts().is_empty());
				assert!(
					!s.conversations.snapshot().can_submit,
					"missing task must first be read back"
				);
			});

			// The shared writer consumes acknowledgements during synchronization.
			assert!(conversations.confirmed_ordinary_commands().is_empty());
			assert!(tests::take_ready_command(&conversations, &server).is_none());
		}
	}

	#[gpui::test]
	fn ordinary_creation_waits_for_defaults_then_sends_the_rendered_selection(
		cx: &mut TestAppContext,
	) {
		let (shell, visual) = open_shell(cx);
		let (conversations, server, _) = tests::catalog_conversations();

		conversations.begin_new();

		shell.update(visual, |s, cx| {
			s.conversations = conversations.clone();
			// Controller-only fixture; shared writer coverage uses a real store separately.
			s.ordinary_syncing = true;
			s.selected = Destination::Conversations;
			s.creating_new = true;

			s.composer.update(cx, |input, cx| input.set_content("Keep my input", cx));
			s.synchronize_conversations(cx);
		});

		visual.update(|window, cx| {
			window.resize(gpui::size(gpui::px(1_440.), gpui::px(1_000.)));
			window.draw(cx).clear(cx);
		});

		assert!(visual.debug_bounds("conversation-defaults-pending").is_some());

		let send = visual.debug_bounds("conversation-send").unwrap();

		visual.simulate_click(send.center(), gpui::Modifiers::default());
		shell.update(visual, |s, cx| {
			assert!(s.pending_submission.is_none());
			assert_eq!(s.composer.read(cx).content(), "Keep my input");
		});

		creation_defaults_tests::reply_defaults(
			&conversations,
			&server,
			decodex_protocol::InitialModelDefaults {
				configured: decodex_protocol::InitialExecutionDefaults {
					model: Some(
						decodex_protocol::ConversationModel::new("configured-model").unwrap(),
					),
					reasoning_effort: None,
					service_tier: Some(decodex_protocol::ServiceTier::new("flex").unwrap()),
				},
				managed: Default::default(),
				catalog_model: None,
			},
		);

		shell.update(visual, |s, cx| s.synchronize_conversations(cx));
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("conversation-defaults-pending").is_none());
		assert_eq!(
			conversations.snapshot().execution.reasoning_effort,
			Some(decodex_protocol::ConversationReasoningEffort::High)
		);

		let send = visual.debug_bounds("conversation-send").unwrap();

		visual.simulate_click(send.center(), gpui::Modifiers::default());

		let command = tests::dispatched_command(&conversations, &server);
		let decodex_protocol::CommandPayload::CreateConversation { message, execution, .. } =
			command.payload
		else {
			panic!("creation")
		};

		assert_eq!(message.as_str(), "Keep my input");
		assert_eq!(execution.model.as_str(), "configured-model");
		assert_eq!(
			execution.reasoning_effort,
			Some(decodex_protocol::ConversationReasoningEffort::High)
		);
		assert_eq!(execution.effective_service_tier().as_str(), "flex");
	}

	#[gpui::test]
	fn ordinary_catalog_tier_buttons_update_the_submitted_execution_settings(
		cx: &mut TestAppContext,
	) {
		let (shell, visual) = open_shell(cx);
		let (conversations, server_id, _) = tests::catalog_conversations();

		shell.update(visual, |s, cx| {
			s.conversations = conversations.clone();
			// Controller-only fixture; shared writer coverage uses a real store separately.
			s.ordinary_syncing = true;

			s.synchronize_conversations(cx);
			s.select_destination(Destination::Conversations, cx);
		});

		visual.update(|window, cx| {
			window.resize(gpui::size(gpui::px(1_440.), gpui::px(1_000.)));
			window.draw(cx).clear(cx);
		});

		for tier in ["ultrafast", "default", "ultrafast"] {
			let bounds = visual
				.debug_bounds(if tier == "default" {
					"conversation-tier-default"
				} else {
					"conversation-tier-ultrafast"
				})
				.expect("advertised tier is rendered");

			visual.simulate_click(bounds.center(), gpui::Modifiers::default());

			assert_eq!(conversations.snapshot().execution.effective_service_tier().as_str(), tier);
		}

		conversations.submit("Use the selected tier").unwrap();

		let command = tests::dispatched_command(&conversations, &server_id);
		let encoded = serde_json::to_value(command).unwrap();

		assert!(encoded.to_string().contains("ultrafast"));
	}

	#[gpui::test]
	fn keyboard_focus_and_activation_cover_rendered_workbench_destinations(
		cx: &mut TestAppContext,
	) {
		let (shell, visual) = open_shell(cx);

		for (label, expected) in [
			("General", Destination::Settings),
			("Accounts", Destination::Accounts),
			("Diagnostics", Destination::Health),
		] {
			let index = super::SETTINGS_SECTIONS
				.iter()
				.position(|(_, _, title)| *title == label)
				.expect("rendered settings section");
			let focused = shell.read_with(visual, |shell, _| shell.settings_focus[index].clone());

			shell.update(visual, |shell, cx| shell.select_destination(Destination::Settings, cx));
			visual.update(|window, cx| window.focus(&focused, cx));

			assert!(visual.update(|window, _| focused.is_focused(window)));

			visual.simulate_keystrokes("enter");

			assert_eq!(shell.read_with(visual, |shell, _| shell.settings_selected), expected);
		}
	}

	#[gpui::test]
	fn settings_sections_are_reachable_with_tab_and_enter(cx: &mut TestAppContext) {
		let (shell, visual) = open_shell(cx);

		visual.simulate_keystrokes("cmd-,");

		let settings = &mut *visual;

		settings.update(crate::ui_frame::draw_current_frame);

		let rows = [
			"settings-section-General",
			"settings-section-Accounts",
			"settings-section-Agents",
			"settings-section-Appearance",
			"settings-section-Shortcuts",
			"settings-section-Components",
			"settings-section-Diagnostics",
		]
		.map(|selector| settings.debug_bounds(selector).unwrap());
		let gap = rows[1].top() - rows[0].bottom();

		assert!(gap > gpui::px(0.), "General appears before Accounts");

		for pair in rows.windows(2) {
			assert_eq!(pair[1].top() - pair[0].bottom(), gap, "settings entries are peers");
			assert_eq!(pair[0].size.height, pair[1].size.height);
		}

		assert_eq!(settings.debug_bounds("settings-navigation-selection").unwrap(), rows[0]);

		for (index, (destination, category)) in [
			(Destination::Settings, Some(crate::settings_surface::SettingsCategory::General)),
			(Destination::Accounts, None),
			(Destination::Settings, Some(crate::settings_surface::SettingsCategory::Agents)),
			(Destination::Settings, Some(crate::settings_surface::SettingsCategory::Appearance)),
			(Destination::Settings, Some(crate::settings_surface::SettingsCategory::Shortcuts)),
			(Destination::Settings, Some(crate::settings_surface::SettingsCategory::Components)),
			(Destination::Health, None),
		]
		.into_iter()
		.enumerate()
		{
			settings.simulate_keystrokes("tab");
			settings.update(|window, cx| {
				assert!(
					shell.read(cx).settings_focus[index].is_focused(window),
					"section {index} must receive keyboard focus"
				);
			});
			settings.simulate_keystrokes("enter");
			settings.update(crate::ui_frame::draw_frame);

			shell.read_with(settings, |s, cx| {
				assert_eq!(s.settings_selected, destination);

				if let Some(category) = category {
					assert_eq!(s.settings.read(cx).category, category);
				}

				assert_eq!(s.selected, Destination::Agent);
			});
		}

		thread::sleep(Duration::from_millis(220));

		settings.update(crate::ui_frame::draw_frame);

		assert_eq!(settings.debug_bounds("settings-navigation-selection").unwrap(), rows[6]);

		settings.simulate_keystrokes("shift-tab enter");
		shell.read_with(settings, |s, cx| {
			assert_eq!(s.settings_selected, Destination::Settings);
			assert_eq!(s.settings.read(cx).category, super::SettingsCategory::Components);
		});
		settings.update(crate::ui_frame::draw_frame);

		let moving = settings.debug_bounds("settings-navigation-selection").unwrap();

		assert!(moving.top() > rows[5].top() && moving.top() <= rows[6].top());

		thread::sleep(Duration::from_millis(220));

		settings.update(crate::ui_frame::draw_frame);

		assert_eq!(settings.debug_bounds("settings-navigation-selection").unwrap(), rows[5]);
	}

	#[gpui::test]
	fn settings_pages_keep_their_first_frame_geometry(cx: &mut TestAppContext) {
		let (shell, visual) = open_shell(cx);

		shell.update(visual, |shell, _| shell.visual_accounts_and_health());
		visual.simulate_keystrokes("cmd-,");

		let settings = &mut *visual;

		for (destination, category, selector) in [
			(Destination::Settings, Some(super::SettingsCategory::Agents), "default-permissions"),
			(
				Destination::Settings,
				Some(super::SettingsCategory::Appearance),
				"color-theme-picker",
			),
			(
				Destination::Settings,
				Some(super::SettingsCategory::Components),
				"components-codex-details",
			),
			(Destination::Accounts, None, "account-card-0"),
			(Destination::Health, None, "health-codex-components"),
		] {
			shell.update(settings, |s, cx| {
				if let Some(category) = category {
					s.settings.update(cx, |surface, cx| {
						surface.category = category;

						cx.notify();
					});
				}

				s.settings_selected = destination;

				cx.notify();
			});

			settings.update(crate::ui_frame::draw_current_frame);

			let first = settings.debug_bounds(selector).expect(selector);

			for _ in 0..3 {
				settings.update(crate::ui_frame::draw_frame);

				assert_eq!(settings.debug_bounds(selector).unwrap(), first, "{selector}");
			}
		}
	}

	#[gpui::test]
	fn settings_minimum_window_keeps_five_theme_previews_per_row(cx: &mut TestAppContext) {
		let (_, visual) = open_shell(cx);

		visual.simulate_keystrokes("cmd-,");

		let settings = &mut *visual;

		settings.simulate_resize(gpui::size(gpui::px(920.), gpui::px(480.)));
		settings.update(crate::ui_frame::draw_current_frame);

		let appearance = settings.debug_bounds("settings-section-Appearance").expect("Appearance");

		settings.simulate_click(appearance.center(), gpui::Modifiers::default());
		settings.update(crate::ui_frame::draw_current_frame);

		let navigation = settings.debug_bounds("settings-navigation-pane").expect("navigation");
		let content = settings.debug_bounds("settings-content-pane").expect("content pane");

		assert_eq!(navigation.right(), content.left(), "settings panes share one flush seam");
		assert_eq!((navigation.top(), navigation.bottom()), (content.top(), content.bottom()));

		let gallery = settings.debug_bounds("color-theme-picker").expect("theme gallery");
		let themes = crate::ui_theme::ColorTheme::ALL;
		let first = settings.debug_bounds(themes[0].id()).expect("first preview");
		let fifth = settings.debug_bounds(themes[4].id()).expect("fifth preview");
		let sixth = settings.debug_bounds(themes[5].id()).expect("sixth preview");

		assert_eq!(first.top(), fifth.top(), "five previews must fit beside settings navigation");
		assert!(first.left() >= gallery.left());
		assert!(fifth.right() <= gallery.right(), "previews stay within the page column");
		assert!(sixth.top() >= first.bottom(), "keep five previews per row");
	}

	#[gpui::test]
	fn settings_command_from_a_detached_window_preserves_the_main_conversation(
		cx: &mut TestAppContext,
	) {
		let (shell, visual) = open_shell(cx);

		shell.update(visual, |s, cx| {
			s.selected = Destination::Agent;

			s.agent.update(cx, |agent, cx| {
				agent.visual_workspace_fixture(cx);
			});
			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		let conversation = shell.read_with(visual, |s, cx| s.agent.read(cx).navigation_location());
		let popup = visual.update(|_, cx| {
			cx.open_window(gpui::WindowOptions::default(), |_, cx| {
				cx.new(|_| PanelControlView(shell.clone()))
			})
			.unwrap()
		});

		popup
			.update(visual, |_, window, cx| {
				window.dispatch_action(Box::new(shell::ActivateSettings), cx);
			})
			.unwrap();
		visual.run_until_parked();
		shell.read_with(visual, |s, cx| {
			assert!(s.settings_open());
			assert_eq!(s.selected, Destination::Agent);
			assert_eq!(s.agent.read(cx).navigation_location(), conversation);
		});
	}

	#[gpui::test]
	fn assistant_speed_shortcut_reveals_the_authorization_in_short_settings(
		cx: &mut TestAppContext,
	) {
		let (shell, visual) = open_shell(cx);

		visual.simulate_resize(gpui::size(gpui::px(920.), gpui::px(360.)));

		shell.update(visual, |s, cx| {
			s.settings.update(cx, |settings, cx| {
				settings.category = shell::SettingsCategory::Agents;

				cx.notify();
			});

			s.open_settings(Destination::Settings, cx);
		});

		visual.update(crate::ui_frame::draw_current_frame);

		let before = visual.debug_bounds("assistant-speed-settings").expect("Assistant settings");

		shell.update(visual, |s, cx| {
			s.agent
				.update(cx, |_, cx| cx.emit(shell::agent_surface::CatalogEvent::OpenAgentSettings));
		});
		visual.update(crate::ui_frame::draw_current_frame);
		visual.update(crate::ui_frame::draw_frame);

		let viewport = visual.debug_bounds("settings-scroll-viewport").expect("settings viewport");
		let after = visual.debug_bounds("assistant-speed-settings").expect("Assistant settings");

		assert!(after.top() < before.top());
		assert!(after.top() >= viewport.top() && after.bottom() <= viewport.bottom());

		visual.simulate_keystrokes("escape");
		shell.read_with(visual, |s, _| assert!(!s.settings_open()));
	}

	#[gpui::test]
	fn settings_overlay_preserves_workspace_and_reuses_main_window(cx: &mut TestAppContext) {
		let (shell, visual) = open_shell(cx);

		// Match startup ordering: the menu binds its global close action after the shell.
		visual.update(|_, cx| {
			cx.bind_keys([gpui::KeyBinding::new("cmd-w", shell::CloseWindow, None)])
		});

		let before = panel_states(&shell, visual);

		visual.simulate_keystrokes("cmd-,");
		visual.update(|_, cx| assert_eq!(cx.windows().len(), 1));
		shell.update(visual, |s, cx| s.open_settings(Destination::Accounts, cx));

		visual.update(|window, cx| {
			let s = shell.read(cx);

			assert_eq!(s.selected, Destination::Agent);
			assert_eq!(s.settings_selected, Destination::Accounts);
			assert!(s.settings_open());
			assert_eq!(s.agent.read(cx).workspace_panels(window), before);
		});

		let settings = &mut *visual;

		settings.simulate_keystrokes("cmd-w");
		shell.read_with(visual, |s, _| assert!(!s.settings_open()));
		visual.update(|window, cx| {
			assert_eq!(
				cx.active_window(),
				Some(window.window_handle()),
				"closing Settings must reactivate the workspace"
			);
		});
		shell.update(visual, |s, cx| s.open_settings(Destination::Settings, cx));
		shell.read_with(visual, |s, _| {
			assert!(s.settings_open());
			assert_eq!(s.selected, Destination::Agent);
		});

		shell.update(visual, |s, cx| {
			s.settings.update(cx, |surface, cx| {
				surface.category = super::SettingsCategory::Agents;

				cx.notify();
			});
		});

		let settings = &mut *visual;

		settings.update(crate::ui_frame::draw_current_frame);

		let trigger = settings.debug_bounds("default-permissions").unwrap();

		settings.simulate_click(trigger.center(), Default::default());
		settings.update(crate::ui_frame::draw_frame);

		assert!(settings.debug_bounds("permission-choice-0").is_some());

		settings.simulate_keystrokes("down up up up up up down down down down");
		settings.update(crate::ui_frame::draw_current_frame);

		assert!(settings.debug_bounds("permission-choice-0").is_some());

		settings.simulate_keystrokes("escape");
		settings.update(crate::ui_frame::draw_current_frame);

		assert!(settings.debug_bounds("permission-choice-0").is_none());

		shell.read_with(settings, |s, _| assert!(s.settings_open()));

		for key in ["tab", "shift-tab"] {
			settings.simulate_click(trigger.center(), Default::default());
			settings.update(crate::ui_frame::draw_current_frame);
			settings.simulate_keystrokes(key);
			settings.update(crate::ui_frame::draw_current_frame);

			assert!(settings.debug_bounds("permission-choice-0").is_none());
		}

		settings.simulate_click(trigger.center(), Default::default());
		settings.update(crate::ui_frame::draw_current_frame);
		settings.simulate_keystrokes("cmd-w");
		shell.read_with(settings, |s, _| assert!(!s.settings_open()));
		settings.simulate_keystrokes("cmd-,");
		settings.update(crate::ui_frame::draw_current_frame);
		settings.simulate_keystrokes("escape");
		shell.read_with(settings, |s, _| assert!(!s.settings_open()));
	}

	#[gpui::test]
	fn workspace_overlay_keeps_keyboard_navigation_and_commands_inside(cx: &mut TestAppContext) {
		let (shell, visual) = open_shell(cx);

		shell.update(visual, |s, cx| s.agent.update(cx, |a, cx| a.visual_workspace_fixture(cx)));

		let panels = panel_states(&shell, visual);

		visual.simulate_keystrokes("cmd-,");
		visual.update(crate::ui_frame::draw_frame);

		for key in ["tab", "shift-tab"] {
			for _ in 0..24 {
				visual.simulate_keystrokes(key);
				visual.update(|window, cx| {
					assert!(
						shell.read(cx).overlay_focus.contains_focused(window, cx),
						"{key} escaped the dialog"
					);
				});
			}
		}
		for key in ["cmd-j", "cmd-e", "cmd-b", "cmd-f", "cmd-k", "cmd-,"] {
			visual.simulate_keystrokes(key);
			visual.run_until_parked();

			visual.update(|window, cx| {
				let s = shell.read(cx);

				assert!(s.settings_open(), "{key} dismissed settings");
				assert_eq!(s.agent.read(cx).workspace_panels(window), panels);
			});
		}

		visual.simulate_keystrokes("escape");
		shell.read_with(visual, |s, _| assert!(!s.settings_open()));
		visual.simulate_keystrokes("cmd-,");
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("workspace-overlay-close").is_none());

		let bounds = visual.debug_bounds("workspace-overlay-panel").unwrap();

		visual.simulate_click(
			gpui::point(bounds.left() - gpui::px(8.), bounds.center().y),
			Default::default(),
		);

		visual.update(|window, cx| {
			let s = shell.read(cx);

			assert!(!s.settings_open());
			assert_eq!(s.agent.read(cx).workspace_panels(window), panels);
		});
	}

	#[gpui::test]
	fn back_forward_restore_worker_and_settings_without_duplicate_history(cx: &mut TestAppContext) {
		let (shell, visual) = open_shell(cx);

		shell.update(visual, |s, cx| {
			s.agent.update(cx, |agent, cx| agent.visual_workspace_fixture(cx))
		});
		shell.update(visual, |s, cx| {
			s.agent.update(cx, |agent, cx| {
				assert!(agent.restore_location(
					&shell::agent_surface::AgentLocation::Conversation {
						work: Some("verify".into()),
						thread: None,
					},
					cx
				));
			});
			s.record_navigation(cx);
		});
		shell.update(visual, |s, cx| s.select_destination(Destination::Settings, cx));
		visual.update(crate::ui_frame::draw_current_frame);

		let appearance = visual.debug_bounds("settings-section-Appearance").unwrap();

		visual.simulate_click(appearance.center(), Default::default());
		visual.simulate_keystrokes("cmd-[");
		shell.read_with(visual, |s, cx| {
			assert!(s.settings_open());
			assert_eq!(s.settings.read(cx).category, super::SettingsCategory::General);
		});
		visual.simulate_keystrokes("escape");
		shell.read_with(visual, |s, cx| {
			assert!(!s.settings_open());
			assert_eq!(s.selected, Destination::Agent);
			assert_eq!(
				s.agent.read(cx).navigation_location(),
				shell::agent_surface::AgentLocation::Conversation {
					work: Some("verify".into()),
					thread: None,
				}
			);
		});
		visual.simulate_keystrokes("cmd-[");

		assert_eq!(
			shell.read_with(visual, |s, cx| s.agent.read(cx).navigation_location()),
			shell::agent_surface::AgentLocation::Root
		);

		visual.simulate_keystrokes("cmd-]");

		assert_eq!(
			shell.read_with(visual, |s, cx| s.agent.read(cx).navigation_location()),
			shell::agent_surface::AgentLocation::Conversation {
				work: Some("verify".into()),
				thread: None
			}
		);

		visual.simulate_keystrokes("cmd-]");
		shell.read_with(visual, |s, _| assert!(!s.settings_open()));
	}

	fn settle_sidebar_motion(visual: &mut VisualTestContext) {
		visual.update(crate::ui_frame::draw_frame);

		thread::sleep(ui_theme::MOTION_PANEL);

		visual.update(crate::ui_frame::draw_frame);
	}

	fn panel_states(shell: &Entity<Shell>, visual: &mut VisualTestContext) -> [(bool, bool); 3] {
		visual.update(|window, cx| shell.read(cx).agent.read(cx).workspace_panels(window))
	}

	#[gpui::test]
	fn sidebar_controls_reopen_the_panel_from_focused_chat(cx: &mut TestAppContext) {
		let (shell, visual) = open_shell(cx);

		visual.simulate_resize(gpui::size(gpui::px(1_400.), gpui::px(900.)));
		shell.update(visual, |s, cx| s.agent.update(cx, |a, cx| a.visual_workspace_fixture(cx)));

		settle_sidebar_motion(visual);

		for (slot, control, shortcut, index) in [
			("workspace-activity-pane", "agent-panel-control-2", "cmd-b", 2),
			("workspace-navigation-pane", "agent-panel-control-0", "cmd-e", 0),
		] {
			let width = visual.debug_bounds(slot).unwrap().size.width;

			// First open from a saved open preference, then from a saved closed preference.
			for click_to_open in [true, false] {
				let expand = visual.debug_bounds("chat-expand").unwrap();

				visual.simulate_click(expand.center(), Default::default());

				settle_sidebar_motion(visual);

				assert_eq!(visual.debug_bounds(slot).unwrap().size.width, gpui::px(0.));
				assert!(!panel_states(&shell, visual)[index].0);

				if click_to_open {
					let toggle = visual.debug_bounds(control).unwrap();

					visual.simulate_click(toggle.center(), Default::default());
				} else {
					visual.simulate_keystrokes(shortcut);
				}

				settle_sidebar_motion(visual);

				assert_eq!(visual.debug_bounds(slot).unwrap().size.width, width);
				assert!(panel_states(&shell, visual)[index].0);

				if click_to_open {
					visual.simulate_keystrokes(shortcut);

					settle_sidebar_motion(visual);

					assert!(visual.debug_bounds(slot).unwrap().size.width < width);
				}
			}
		}
	}

	#[gpui::test]
	fn right_sidebar_can_replace_floating_navigation(cx: &mut TestAppContext) {
		let (shell, visual) = open_shell(cx);

		visual.simulate_resize(gpui::size(gpui::px(480.), gpui::px(620.)));
		shell.update(visual, |s, cx| s.agent.update(cx, |a, cx| a.visual_workspace_fixture(cx)));

		settle_sidebar_motion(visual);

		let right = "workspace-activity-pane";
		let left = "workspace-navigation-pane";
		let rail = visual.debug_bounds(left).unwrap().size.width;
		let open = visual.debug_bounds(right).unwrap().size.width;

		assert!(open > rail);

		for click_to_open in [true, false] {
			visual.simulate_keystrokes("cmd-e");

			settle_sidebar_motion(visual);

			assert!(visual.debug_bounds(left).unwrap().size.width > rail);
			assert!(!panel_states(&shell, visual)[2].0);
			assert_eq!(visual.debug_bounds(right).unwrap().size.width, gpui::px(0.));

			if click_to_open {
				let toggle = visual.debug_bounds("agent-panel-control-2").unwrap();

				visual.simulate_click(toggle.center(), Default::default());
			} else {
				visual.simulate_keystrokes("cmd-b");
			}

			settle_sidebar_motion(visual);

			assert_eq!(visual.debug_bounds(right).unwrap().size.width, open);
			assert_eq!(visual.debug_bounds(left).unwrap().size.width, rail);
			assert!(!panel_states(&shell, visual)[0].0);
			assert!(panel_states(&shell, visual)[2].0);

			visual.simulate_keystrokes("cmd-b");

			settle_sidebar_motion(visual);

			assert_eq!(visual.debug_bounds(right).unwrap().size.width, gpui::px(0.));
		}

		visual.simulate_resize(gpui::size(gpui::px(1_400.), gpui::px(620.)));

		settle_sidebar_motion(visual);

		assert!(visual.debug_bounds(left).unwrap().size.width > rail);
		assert_eq!(visual.debug_bounds(right).unwrap().size.width, gpui::px(0.));
	}

	#[gpui::test]
	fn agent_panel_shortcuts_control_the_current_work_page(cx: &mut TestAppContext) {
		let (shell, visual) = open_shell(cx);

		visual.simulate_resize(gpui::size(gpui::px(1_400.), gpui::px(900.)));
		shell.update(visual, |s, cx| {
			s.agent.update(cx, |agent, cx| agent.visual_workspace_fixture(cx))
		});

		settle_sidebar_motion(visual);

		let widths = |visual: &mut VisualTestContext| {
			["workspace-navigation-pane", "workspace-activity-pane"]
				.map(|id| visual.debug_bounds(id).unwrap().size.width)
		};
		let initial = widths(visual);
		let panels = |visual: &mut VisualTestContext| panel_states(&shell, visual);

		assert_eq!(panels(visual), [(true, true), (true, true), (true, true)]);

		visual.simulate_keystrokes("cmd-j");

		assert_eq!(panels(visual), [(true, true), (false, true), (true, true)]);

		visual.simulate_keystrokes("cmd-e");

		assert_eq!(panels(visual), [(false, true), (false, true), (true, true)]);

		visual.simulate_keystrokes("cmd-b");

		assert_eq!(panels(visual), [(false, true), (false, true), (false, true)]);

		// Reverse both sidebar animations before they finish closing.
		visual.update(crate::ui_frame::draw_frame);

		thread::sleep(Duration::from_millis(40));

		visual.update(crate::ui_frame::draw_frame);

		let closing = widths(visual);

		assert!(closing[0] < initial[0] && closing[1] < initial[1]);

		visual.simulate_keystrokes("cmd-e cmd-j cmd-b");

		settle_sidebar_motion(visual);

		assert_eq!(widths(visual), initial);
		assert_eq!(panels(visual), [(true, true), (true, true), (true, true)]);
	}

	#[gpui::test]
	fn activity_island_keeps_work_visible_when_debug_is_disabled(cx: &mut TestAppContext) {
		ui_performance::preference(Some(true));

		let (shell, visual) = open_shell(cx);

		shell.update(visual, |s, cx| s.agent.update(cx, |a, cx| a.visual_workspace_fixture(cx)));
		visual.update(crate::ui_frame::draw_current_frame);

		let pill = visual.debug_bounds("performance-island-toggle").expect("debug activity");
		let region = visual.debug_bounds("window-drag-region").unwrap();
		let controls = shell.read_with(visual, |s, _| s.titlebar.controls.borrow().clone());

		assert!(controls.iter().any(|b| b.contains(&pill.center())));

		let work = visual.debug_bounds("activity-work-control").unwrap();
		let debug = visual.debug_bounds("activity-debug-control").unwrap();
		let blank = gpui::point((work.right() + debug.left()) / 2., region.center().y);

		assert!(!controls.iter().any(|b| b.contains(&blank)));

		ui_performance::preference(Some(false));

		visual.update(|window, cx| {
			cx.refresh_windows();
			window.draw(cx).clear(cx);
		});

		let pill = visual.debug_bounds("activity-island-toggle").expect("work activity");

		assert!(visual.debug_bounds("activity-debug-control").is_none());
		assert!(visual.debug_bounds("performance-fps").is_none());

		let controls = shell.read_with(visual, |s, _| s.titlebar.controls.borrow().clone());

		assert!(controls.iter().any(|bounds| bounds.contains(&pill.center())));

		let blank = gpui::point(pill.left() - gpui::px(20.), region.center().y);

		assert!(!controls.iter().any(|bounds| bounds.contains(&blank)));
	}

	#[gpui::test]
	fn native_titlebar_excludes_only_the_visible_control_bounds(cx: &mut TestAppContext) {
		let (shell, visual) = open_shell(cx);

		shell.update(visual, |s, cx| {
			s.agent.update(cx, |agent, cx| agent.visual_workspace_fixture(cx))
		});

		for width in [ui_theme::MAIN_WINDOW_MIN_WIDTH, 1_248.] {
			visual.simulate_resize(gpui::size(gpui::px(width), gpui::px(840.)));
			visual.update(crate::ui_frame::draw_current_frame);
			visual.run_until_parked();
			visual.update(crate::ui_frame::draw_current_frame);

			let region = visual.debug_bounds("window-drag-region").unwrap();
			let leading = visual.debug_bounds("leading-titlebar-controls").unwrap();
			let trailing = visual.debug_bounds("trailing-titlebar-controls").unwrap();
			let divider = visual.debug_bounds("titlebar-control-divider").unwrap();
			let margin = gpui::px(ui_theme::CONTROL_MARGIN);
			let gap = gpui::px(ui_theme::CONTROL_GAP);
			let size = gpui::px(ui_theme::CHROME_CONTROL_SIZE);

			assert_eq!(region.top(), gpui::px(0.));
			assert_eq!(region.left(), gpui::px(0.));
			assert_eq!(region.size.height, gpui::px(super::WINDOW_CONTROLS_CLEARANCE));
			assert_eq!(leading.left() - region.left(), margin - gpui::px(ui_theme::CONTROL_INSET));
			assert_eq!(region.right() - trailing.right(), margin);
			assert_eq!(leading.top(), trailing.top());
			assert_eq!(leading.size.height, trailing.size.height);
			assert_eq!(divider.center().y, trailing.center().y);

			let buttons = [
				"agent-panel-control-0",
				"navigate-back",
				"navigate-forward",
				"agent-panel-control-1",
				"agent-panel-control-2",
				"status-toggle",
				"open-settings",
				"activity-work-control",
			]
			.map(|selector| visual.debug_bounds(selector).unwrap());
			let [sidebar, back, forward, dock, collaboration, status, settings, _] = buttons;

			assert_eq!(back.left() - sidebar.right(), gpui::px(ui_theme::ACTION_GROUP_GAP));
			assert_eq!(forward.left(), back.right());

			for (left, right) in [
				(dock, collaboration),
				(collaboration, divider),
				(divider, status),
				(status, settings),
			] {
				assert_eq!(right.left() - left.right(), gap);
			}

			let inset = leading.right() - forward.right();

			assert_eq!(
				sidebar.left() - region.left(),
				margin + gpui::px(super::NATIVE_WINDOW_CONTROLS_RESERVE + 1.)
			);
			assert_eq!(dock.left() - trailing.left(), inset);
			assert_eq!(trailing.right() - settings.right(), inset);
			assert!(trailing.left() > leading.right());

			for bounds in &buttons[..7] {
				assert_eq!(bounds.size, gpui::size(size, size));
				assert_eq!(bounds.center().y, leading.center().y);
			}

			let controls = shell.read_with(visual, |s, _| s.titlebar.controls.borrow().clone());

			assert_eq!(controls.len(), buttons.len());

			for bounds in buttons {
				assert!(controls.contains(&bounds), "native control must match {bounds:?}");
			}

			let pill = visual.debug_bounds("activity-island-toggle").unwrap();
			let blank = gpui::point(pill.left() - gpui::px(20.), region.center().y);

			assert!(!controls.iter().any(|bounds| bounds.contains(&blank)));
		}

		let sidebar = visual.debug_bounds("agent-panel-control-0").unwrap();
		let before = panel_states(&shell, visual)[0].0;

		visual.simulate_mouse_down(sidebar.center(), gpui::MouseButton::Left, Default::default());
		visual.simulate_mouse_up(sidebar.center(), gpui::MouseButton::Left, Default::default());

		assert_ne!(panel_states(&shell, visual)[0].0, before);
	}

	#[gpui::test]
	fn dock_close_returns_focus_so_shortcut_can_reopen(cx: &mut TestAppContext) {
		let (shell, visual) = open_shell(cx);

		shell.update(visual, |s, cx| {
			s.agent.update(cx, |agent, cx| agent.visual_workspace_fixture(cx))
		});
		visual.update(crate::ui_frame::draw_current_frame);
		visual.run_until_parked();
		visual.update(crate::ui_frame::draw_current_frame);

		let close = visual.debug_bounds("graph-close").expect("Dock close control");

		visual.simulate_click(close.center(), Default::default());
		visual.run_until_parked();
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(!panel_states(&shell, visual)[1].0);

		visual.simulate_keystrokes("cmd-j");

		assert!(panel_states(&shell, visual)[1].0);

		visual.simulate_keystrokes("cmd-j");
		visual.simulate_keystrokes("cmd-j");

		assert!(panel_states(&shell, visual)[1].0);
	}

	#[gpui::test]
	fn held_panel_activation_does_not_toggle_again(cx: &mut TestAppContext) {
		let (view, visual) = cx.add_window_view(|window, cx| {
			PanelControlView(cx.new(|cx| Shell::new(window, cx, ConnectionView::Stopped)))
		});
		let shell = view.read_with(visual, |view, _| view.0.clone());

		shell.update(visual, |s, cx| s.select_destination(Destination::Conversations, cx));
		visual.update(|window, cx| {
			window.draw(cx).clear(cx);
			window.focus_next(cx);
		});

		for key in ["enter", "space"] {
			visual.simulate_keystrokes(key);

			let visible = shell.read_with(visual, |s, _| s.left_sidebar_visible);

			assert!(!visible, "fresh key closes sidebar");

			visual.simulate_event(gpui::KeyDownEvent {
				keystroke: gpui::Keystroke::parse(key).unwrap(),
				is_held: true,
				prefer_character_input: false,
			});

			assert_eq!(shell.read_with(visual, |s, _| s.left_sidebar_visible), visible);

			visual.simulate_keystrokes(key);

			assert!(
				shell.read_with(visual, |s, _| s.left_sidebar_visible),
				"fresh key reopens sidebar"
			);
		}
	}

	#[gpui::test]
	fn held_account_power_key_does_not_dispatch_another_command(cx: &mut TestAppContext) {
		let (view, visual) = cx.add_window_view(|window, cx| {
			let shell = cx.new(|cx| Shell::new(window, cx, ConnectionView::Stopped));
			let account = shell.update(cx, |s, _| {
				s.visual_accounts_and_health();

				s.accounts.accounts[0].clone()
			});

			AccountPowerView(shell, account)
		});
		let shell = view.read_with(visual, |view, _| view.0.clone());

		visual.update(|window, cx| {
			window.draw(cx).clear(cx);
			window.focus_next(cx);
		});

		for key in ["enter", "space"] {
			visual.simulate_keystrokes(key);

			assert!(
				shell.read_with(visual, |s, _| s.account_status.is_some()),
				"a fresh key must reach the offline account controller"
			);

			shell.update(visual, |s, _| s.account_status = None);

			visual.simulate_event(gpui::KeyDownEvent {
				keystroke: gpui::Keystroke::parse(key).unwrap(),
				is_held: true,
				prefer_character_input: false,
			});

			assert!(
				shell.read_with(visual, |s, _| s.account_status.is_none()),
				"a held key must not dispatch another account command"
			);
		}
	}

	#[gpui::test]
	fn panel_resize_keyboard_bindings_reach_the_focused_panel(cx: &mut TestAppContext) {
		let (shell, visual) = open_shell(cx);

		visual.simulate_resize(gpui::size(gpui::px(1_400.), gpui::px(1_000.)));
		shell.update(visual, |s, cx| s.agent.update(cx, |a, cx| a.visual_workspace_fixture(cx)));
		visual.update(crate::ui_frame::draw_current_frame);

		let dimensions = |visual: &mut VisualTestContext| {
			shell.read_with(visual, |s, cx| s.agent.read(cx).panel_dimensions())
		};
		let initial = dimensions(visual);

		visual.simulate_click(gpui::point(gpui::px(50.), gpui::px(170.)), Default::default());
		visual.simulate_keystrokes("ctrl-alt-=");

		assert_eq!(dimensions(visual), (initial.0 + 24., initial.1, initial.2));

		visual.simulate_keystrokes("ctrl-alt--");

		assert_eq!(dimensions(visual), initial);

		visual.simulate_keystrokes("ctrl-alt-shift-=");

		assert_eq!(dimensions(visual), (initial.0 + 24., initial.1 + 24., initial.2 + 24.));

		visual.simulate_keystrokes("ctrl-alt-_");

		assert_eq!(dimensions(visual), initial);

		visual.simulate_keystrokes("ctrl-alt-+");

		assert_eq!(dimensions(visual), (initial.0 + 24., initial.1 + 24., initial.2 + 24.));

		visual.simulate_keystrokes("ctrl-alt-)");

		let defaults = crate::panel_preferences::PanelDefaults::configured();

		assert_eq!(
			dimensions(visual),
			(defaults.sidebar.into(), defaults.sidebar.into(), defaults.dock.into())
		);
	}

	#[gpui::test]
	fn panel_shortcuts_toggle_both_workbench_sidebars(cx: &mut TestAppContext) {
		let (shell, visual) = open_shell(cx);

		shell.update(visual, |shell, cx| shell.select_destination(Destination::Conversations, cx));

		assert!(shell.read_with(visual, |shell, _| shell.left_sidebar_visible));
		assert!(shell.read_with(visual, |shell, _| shell.inspector_visible));

		visual.simulate_keystrokes("cmd-e");
		visual.simulate_keystrokes("cmd-b");

		assert!(!shell.read_with(visual, |shell, _| shell.left_sidebar_visible));
		assert!(!shell.read_with(visual, |shell, _| shell.inspector_visible));
		assert!(shell.read_with(visual, |shell, _| shell.left_sidebar_mounted));
		assert!(shell.read_with(visual, |shell, _| shell.inspector_mounted));

		visual.executor().advance_clock(ui_theme::MOTION_PANEL + Duration::from_millis(24));
		visual.run_until_parked();

		assert!(!shell.read_with(visual, |shell, _| shell.left_sidebar_mounted));
		assert!(!shell.read_with(visual, |shell, _| shell.inspector_mounted));

		visual.simulate_keystrokes("cmd-e");
		visual.simulate_keystrokes("cmd-b");

		assert!(shell.read_with(visual, |shell, _| shell.left_sidebar_visible));
		assert!(shell.read_with(visual, |shell, _| shell.left_sidebar_mounted));
		assert!(shell.read_with(visual, |shell, _| shell.inspector_visible));
		assert!(shell.read_with(visual, |shell, _| shell.inspector_mounted));
	}

	#[gpui::test]
	fn model_review_clicks_preserve_later_composer_draft(cx: &mut TestAppContext) {
		let (shell, visual) = open_shell(cx);
		let (conversations, server_id, review) = tests::model_review_fixture();

		shell.update(visual, |s, cx| {
			s.select_destination(Destination::Conversations, cx);

			s.conversations = conversations.clone();
			s.ordinary_syncing = true; // Controller-only fixture; shared writer tests use a real store.

			s.synchronize_conversations(cx);
			s.composer.update(cx, |composer, cx| composer.set_content("Later unsent draft", cx));
		});

		visual.update(|window, cx| {
			window.resize(gpui::size(gpui::px(1_440.), gpui::px(1_000.)));
			window.draw(cx).clear(cx);
		});

		assert!(visual.debug_bounds("model-review-original-input").is_none());

		let bounds = visual.debug_bounds("conversation-recover").expect("review button");

		visual.simulate_click(bounds.center(), gpui::Modifiers::default());

		let dispatch =
			tests::take_fixture_dispatch(&conversations, &server_id).expect("review query");
		let query = dispatch.query().expect("click only queries");

		assert!(matches!(
			query.payload,
			decodex_protocol::QueryPayload::GetConversationModelReview { .. }
		));

		conversations.route_query_result(
			1,
			&server_id,
			&decodex_protocol::QueryResultEnvelope {
				version: decodex_protocol::CURRENT_VERSION,
				server_id: server_id.clone(),
				query_id: query.query_id.clone(),
				payload: decodex_protocol::QueryResultPayload::ConversationModelReview(
					decodex_protocol::ConversationModelReviewResult::Available(Box::new(
						review.clone(),
					)),
				),
			},
		);

		assert!(
			tests::take_fixture_dispatch(&conversations, &server_id).is_none(),
			"discovery cannot start"
		);

		shell.update(visual, |s, cx| {
			s.synchronize_conversations(cx);
			cx.notify();
		});
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(
			visual.debug_bounds("model-review-original-input").is_some(),
			"saved request is rendered"
		);

		let tier = visual.debug_bounds("conversation-tier-ultrafast").expect("advertised tier");

		visual.simulate_click(tier.center(), gpui::Modifiers::default());

		let bounds = visual.debug_bounds("conversation-recover").expect("confirmation button");

		visual.simulate_click(bounds.center(), gpui::Modifiers::default());

		let dispatch = tests::take_fixture_dispatch(&conversations, &server_id)
			.expect("explicit confirmation");
		let command = dispatch.command().expect("confirmation command").clone();

		assert!(
			matches!(&command.payload, decodex_protocol::CommandPayload::ReviewConversationModelSettings {
            conversation_id, execution, ..
        } if conversation_id.as_str() == review.conversation_id.as_str() && execution.effective_service_tier().as_str() == "ultrafast")
		);

		conversations.command_sent(&dispatch);

		let mut accepted = conversations.snapshot().selected_task().expect("task").clone();

		accepted.state = ConversationState::RoutingPending;
		accepted.conversation_revision = decodex_protocol::EntityRevision(2);
		accepted.recovery_action = Some(ConversationRecoveryAction::ResumeRouting);

		conversations.route_command_result(
			1,
			&server_id,
			&decodex_protocol::CommandResultEnvelope {
				version: decodex_protocol::CURRENT_VERSION,
				server_id: server_id.clone(),
				client_command_id: command.client_command_id,
				idempotency_key: command.idempotency_key,
				outcome: decodex_protocol::CommandOutcome::Succeeded,
				entity_revision: Some(accepted.conversation_revision),
				payload: Some(decodex_protocol::ResultPayload::ConversationAccepted {
					conversation: accepted,
				}),
				error: None,
			},
		);
		shell.update(visual, |s, cx| {
			s.synchronize_conversations(cx);
			s.reconcile_pending_submission(cx);
			cx.notify();
		});
		shell.read_with(visual, |s, cx| {
			assert_eq!(s.composer.read(cx).content(), "Later unsent draft");
			assert!(s.pending_submission.is_none());
			assert_eq!(s.quick.submission_result_generation, 0);
		});
	}

	#[gpui::test]
	fn native_settings_inspector_preserves_draft_and_next_message_settings(
		cx: &mut TestAppContext,
	) {
		let (shell, visual) = open_shell(cx);
		let conversations = tests::native_settings_fixture();
		let execution = conversations.snapshot().execution.clone();

		shell.update(visual, |s, cx| {
			s.select_destination(Destination::Conversations, cx);

			s.conversations = conversations;

			s.synchronize_conversations(cx);

			s.inspector_visible = true;
			s.inspector_mounted = true;
			s.inspector_tab = InspectorTab::Context;

			s.composer.update(cx, |composer, cx| composer.set_content("Unsent local draft", cx));
		});

		visual.update(|window, cx| {
			window.resize(gpui::size(gpui::px(1_440.), gpui::px(1_000.)));
			window.draw(cx).clear(cx);
		});
		visual.executor().advance_clock(ui_theme::MOTION_PANEL + Duration::from_millis(24));
		visual.run_until_parked();
		visual.update(crate::ui_frame::draw_current_frame);
		shell.read_with(visual, |s, _| {
			assert_eq!(s.selected, Destination::Conversations);
			assert!(s.quick.selected_task().unwrap().native_settings.is_some());
		});

		assert!(
			visual.debug_bounds("conversation-native-settings").is_some(),
			"inspector={:?}, heading={:?}",
			visual.debug_bounds("workbench-inspector"),
			visual.debug_bounds("inspector-conversation-heading")
		);

		shell.update(visual, |s, cx| {
			assert_eq!(s.composer.read(cx).content(), "Unsent local draft");
			assert_eq!(s.quick.execution, execution);
			assert_eq!(
				s.quick.selected_task().unwrap().native_settings.as_ref().unwrap().model_provider,
				"native-observed-provider"
			);

			s.quick.tasks[0].native_settings = None;

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("conversation-native-settings").is_none());
		assert!(visual.debug_bounds("conversation-native-settings-unavailable").is_some());
	}
}
