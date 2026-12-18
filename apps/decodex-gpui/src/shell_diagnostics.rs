//! Diagnostic actions and grouped results.

use std::rc::Rc;

use gpui::{
	AnyElement, ClipboardItem, Context, Div, FocusHandle, FontWeight, IntoElement, KeyDownEvent,
	Role, ScrollHandle, SharedString, Stateful, Window,
	prelude::{
		FluentBuilder as _, InteractiveElement as _, ParentElement as _,
		StatefulInteractiveElement as _, Styled as _,
	},
};

use crate::{
	client_lifecycle::{CompatibilityReason, ConnectionView, QuarantineReason, QuarantineRecovery},
	shell::{self, HEALTH_CORE_COMPONENTS, HealthLoadState, HealthSnapshot, Shell},
	ui_feedback::{self, Feedback, Tone},
	ui_motion::SmoothControl as _,
	ui_scroll::Scrollbar,
	ui_theme::{
		self, SETTINGS_GROUP_GAP, SETTINGS_INSET, SETTINGS_LABEL_SIZE, SETTINGS_WIDTH, TEXT,
		typography,
	},
};
use decodex_protocol::{
	AppServerCapability, CURRENT_VERSION, ClientFailure, CodexDiagnosticIssue, DoctorCheck,
	DoctorComponent, DoctorEvidence, DoctorIssue, DoctorReport, DoctorStatus, EgmStatus,
	NativeProcessDiagnostics, ProtocolVersion,
};

pub(super) const SIMULATIONS: [DoctorComponent; 3] = [
	DoctorComponent::BlobIntegrity,
	DoctorComponent::AppServerCapability(AppServerCapability::ThreadArchive),
	DoctorComponent::AppServerCapability(AppServerCapability::NativeCollaboration),
];

const SIMULATION_SCOPE: &str =
	"These tests use temporary data and simulated replies. They do not use your account quota.";
const SERVICE_CHECKS_UNAVAILABLE: &str = "The connected Decodex service does not provide Codex check results. Restart Decodex with the updated service, then run checks again.";

#[derive(Default)]
pub(super) struct Diagnostics {
	pub(super) scroll: ScrollHandle,
	pub(super) copied: bool,
}

/// Only an issue in the current report can describe the current connection.
pub(super) fn issues(snapshot: &HealthSnapshot) -> Vec<DoctorIssue> {
	if snapshot.load != HealthLoadState::Ready {
		return vec![];
	}

	let mut issues = vec![];

	for check in snapshot.report.iter().flat_map(|report| report.checks()) {
		let issue = match check.status {
			DoctorStatus::Ready
			| DoctorStatus::Unknown(DoctorIssue::NotProbed | DoctorIssue::Disabled)
			| DoctorStatus::Unavailable(DoctorIssue::NotProbed | DoctorIssue::Disabled) => continue,
			DoctorStatus::Unknown(DoctorIssue::Plugin)
				if check.component == DoctorComponent::PluginReadiness =>
				continue,
			DoctorStatus::Unavailable(issue) | DoctorStatus::Unknown(issue) => issue,
		};

		if !issues.contains(&issue) {
			issues.push(issue);
		}
	}

	issues
}

pub(super) fn controls(
	shell: &Shell,
	refresh_focus: FocusHandle,
	window: &Window,
	cx: &mut Context<Shell>,
) -> AnyElement {
	gpui::div()
		.flex()
		.items_center()
		.gap_2()
		.child(
			control(
				"health-copy-report",
				if shell.diagnostics.copied { "Copied" } else { "Copy report" },
				cx,
				|shell, cx| {
					cx.write_to_clipboard(ClipboardItem::new_string(report_text(
						&shell.health,
						shell.connection,
					)));

					shell.diagnostics.copied = true;
				},
			)
			.min_w(gpui::px(84.))
			.smooth(),
		)
		.child(shell::refresh_control(refresh_focus, shell.health.can_refresh, window, cx))
		.into_any_element()
}

pub(super) fn title() -> Stateful<Div> {
	ui_theme::settings_title("Diagnostics")
		.debug_selector(|| "health-page-title".into())
		.text_size(typography::text_size(16.))
		.line_height(typography::text_size(22.))
		.font_weight(FontWeight::SEMIBOLD)
}

pub(super) fn content(shell: &Shell) -> AnyElement {
	let content = report_content(shell);

	// The report scrolls in a bounded viewport while its actions stay visible.
	gpui::div()
		.flex_1()
		.min_h_0()
		.relative()
		.child(
			gpui::div()
				.id("health-scroll-viewport")
				.debug_selector(|| "health-scroll-viewport".into())
				.absolute()
				.inset_0()
				.overflow_y_scroll()
				.track_scroll(&shell.diagnostics.scroll)
				.child(
					gpui::div()
						.px(gpui::px(SETTINGS_INSET))
						.pt(gpui::px(SETTINGS_GROUP_GAP))
						.pb(gpui::px(SETTINGS_INSET))
						.child(content),
				),
		)
		.child(Scrollbar::new(
			"health-scrollbar",
			"Scroll diagnostics",
			shell.diagnostics.scroll.clone(),
		))
		.into_any_element()
}

fn issue_description(issue: DoctorIssue) -> (&'static str, &'static str) {
	match issue {
		DoctorIssue::Authentication =>
			("Account access needs attention", "Check sign-in and availability in Accounts."),
		DoctorIssue::ConfigurationMissing | DoctorIssue::ConfigurationMalformed => (
			"App settings could not be read",
			"Restart and check again. Copy the report if the problem continues.",
		),
		DoctorIssue::ConfigurationVersion | DoctorIssue::ProtocolVersionMismatch =>
			("App components do not match", "Check for updates in General, then restart Decodex."),
		DoctorIssue::DatabaseNotConfigured
		| DoctorIssue::DatabaseMalformedConfig
		| DoctorIssue::DatabaseUnreachable
		| DoctorIssue::DatabaseIncompatible
		| DoctorIssue::UnsafeDatabaseAuthority
		| DoctorIssue::Integrity =>
			("Saved data could not be checked", "Copy the report for storage troubleshooting."),
		DoctorIssue::ProtocolDisconnected
		| DoctorIssue::ServerIdentityMismatch
		| DoctorIssue::ServerIdentityUnavailable =>
			("Local connection needs attention", "Restart to reconnect, then check again."),
		DoctorIssue::UnsafeHostPath =>
			("A required folder is unavailable", "Copy the report for file access troubleshooting."),
		DoctorIssue::Plugin => ("EGM is unavailable", "Check the EGM plugin status below."),
		DoctorIssue::Simulation =>
			("A simulation failed", "Review the test results below and run checks again."),
		DoctorIssue::NotProbed | DoctorIssue::Disabled => ("Check incomplete", "Check again."),
	}
}

fn report_text(snapshot: &HealthSnapshot, connection: ConnectionView) -> String {
	let heading = format!("Decodex diagnostics\nReport state: {:?}\n", snapshot.load);

	if let Some(report) = snapshot.report.as_ref()
		&& let Ok(json) = serde_json::to_string_pretty(report)
	{
		return heading + &json;
	}

	let status = connection_status(connection);
	let detail = connection_detail(connection, status.detail);

	format!(
		"{heading}App version: {}\nApp protocol: {}\nConnection: {}\n{detail}No service report is available.",
		env!("CARGO_PKG_VERSION"),
		protocol_version(CURRENT_VERSION),
		status.label,
		detail = if detail.is_empty() { detail } else { detail + "\n" },
	)
}

fn protocol_version(version: ProtocolVersion) -> String {
	format!("{}.{}", version.major, version.minor)
}

fn connection_status(view: ConnectionView) -> shell::HealthPresentation {
	let presentation = shell::connection_presentation(view);
	let (tone, detail) = match view {
		ConnectionView::Online { .. } => (Tone::Success, ""),
		ConnectionView::PreparingComponents { failed: false } =>
			(Tone::Info, "Installing the required Codex runtime."),
		ConnectionView::PreparingComponents { failed: true } =>
			(Tone::Error, "Open Settings > Components to retry setup."),
		ConnectionView::Connecting { .. } => (Tone::Info, ""),
		ConnectionView::OfflineRetrying { .. } =>
			(Tone::Warning, "Decodex will retry the connection automatically."),
		ConnectionView::Incompatible(reason) => (Tone::Error, compatibility_detail(reason)),
		ConnectionView::Quarantined { reason, .. } => (Tone::Error, quarantine_detail(reason)),
		ConnectionView::ShuttingDown => (Tone::Neutral, ""),
		ConnectionView::Stopped => (Tone::Neutral, ""),
	};

	shell::HealthPresentation { label: presentation.label, detail, tone }
}

fn compatibility_detail(reason: CompatibilityReason) -> &'static str {
	match reason {
		CompatibilityReason::Startup(ClientFailure::ProtocolDisconnected) =>
			"The service disconnected during startup. Restart Decodex.",
		CompatibilityReason::Startup(ClientFailure::ProtocolTimeout) =>
			"The service did not reply in time. Restart Decodex.",
		CompatibilityReason::Startup(ClientFailure::ServiceVersionMismatch) =>
			"The service and app versions differ. Restart Decodex.",
		CompatibilityReason::Startup(failure) => shell::startup_failure(failure),
		CompatibilityReason::InvalidEndpoint => "The configured service address is invalid.",
		CompatibilityReason::ProtocolMinor =>
			"The service uses an incompatible protocol version. Check for updates, then restart Decodex.",
		CompatibilityReason::PublicationIdentityUnavailable =>
			"The service did not provide a publication identity.",
	}
}

fn quarantine_detail(reason: QuarantineReason) -> &'static str {
	match reason {
		QuarantineReason::StableServerIdentity => "The service identity does not match.",
		QuarantineReason::AuthorityChanged => "The data owner changed.",
		QuarantineReason::PublicationInstanceChanged => "The service publication changed.",
		QuarantineReason::CheckpointMismatch =>
			"The retained checkpoint does not match the service.",
		QuarantineReason::CacheCorrupt => "Decodex could not read its local cache.",
		QuarantineReason::CacheRootUnsafe => "The local cache folder failed safety checks.",
		QuarantineReason::ContentAttestation => "Decodex could not verify data from the service.",
		QuarantineReason::ApplicationOrder => "The service sent updates out of order.",
		QuarantineReason::ApplicationConfirmation => "The service did not confirm an update.",
		QuarantineReason::StaleConnectionGeneration => "An earlier connection sent an update.",
	}
}

fn quarantine_recovery(recovery: QuarantineRecovery) -> &'static str {
	match recovery {
		QuarantineRecovery::VerifiedSnapshotReplacement =>
			"Decodex needs a verified snapshot before it can reuse the cache.",
		QuarantineRecovery::DisposedBeforeRebuild =>
			"Decodex cleared the local cache before rebuilding it.",
		QuarantineRecovery::OperatorRequired => "Copy the report for troubleshooting.",
	}
}

fn summary_presentation(snapshot: &HealthSnapshot) -> shell::HealthPresentation {
	let mut presentation = shell::health_presentation(snapshot);

	presentation.detail = match snapshot.load {
		HealthLoadState::Stale => "Connection changed.",
		HealthLoadState::Offline | HealthLoadState::Refused | HealthLoadState::Ready =>
			presentation.detail,
		_ => "",
	};

	presentation
}

fn report_content(shell: &Shell) -> AnyElement {
	let snapshot = &shell.health;
	let presentation = summary_presentation(snapshot);
	let mut status = ui_theme::settings_rows().gap_1().child(
		ui_feedback::status_line(
			"health-query-status",
			presentation.tone,
			presentation.label,
			presentation.detail,
			presentation.tone.icon(),
		)
		.debug_selector(|| "health-query-status".into())
		.text_size(typography::text_size(SETTINGS_LABEL_SIZE))
		.line_height(typography::text_size(18.))
		.min_h(gpui::px(32.)),
	);

	for (index, issue) in issues(snapshot).into_iter().enumerate() {
		let (title, detail) = issue_description(issue);

		status = status.child(
			gpui::div()
				.id(("health-issue", index))
				.debug_selector(move || format!("health-issue-{index}"))
				.children(ui_feedback::inline_feedback(
					format!("health-issue-message-{index}"),
					title,
					&Feedback::warning(detail),
				)),
		);
	}

	let connection = connection_row(shell.connection);
	let status_rows = if matches!(shell.connection, ConnectionView::Online { .. })
		&& presentation.tone == Tone::Success
	{
		vec![connection]
	} else {
		vec![connection, status.py(gpui::px(3.)).into_any_element()]
	};

	ui_theme::settings_sections()
		.max_w(gpui::px(SETTINGS_WIDTH))
		.mx_auto()
		.child(
			ui_theme::settings_panel(ui_theme::settings_divided_rows(status_rows))
				.debug_selector(|| "health-connection-panel".into()),
		)
		.when_some(snapshot.report.as_ref(), |sections, report| {
			let codex = AppServerCapability::ALL
				.into_iter()
				.map(DoctorComponent::AppServerCapability)
				.filter(|component| !SIMULATIONS.contains(component))
				.chain([DoctorComponent::PluginReadiness])
				.collect::<Vec<_>>();

			sections
				.when(snapshot.load != HealthLoadState::Ready, |sections| {
					sections.child(
						ui_theme::settings_description("Showing the previous report.")
							.id("health-previous-report")
							.role(Role::Label)
							.aria_label("Showing the previous report.")
							.debug_selector(|| "health-previous-report".into()),
					)
				})
				.child(component_section(
					"health-codex-components",
					"Codex capabilities",
					0,
					&codex,
					report,
				))
				.child(component_section(
					"health-simulations",
					"Simulations",
					codex.len(),
					&SIMULATIONS,
					report,
				))
				.child(component_section(
					"health-core-components",
					"Local services",
					codex.len() + SIMULATIONS.len(),
					&HEALTH_CORE_COMPONENTS,
					report,
				))
				.child(diagnostic_section(
					"health-process-details",
					"Agent process",
					ui_theme::settings_divided_rows(native_process_rows(report.native_process())),
				))
		})
		.child(report_metadata(snapshot.report.as_ref()))
		.into_any_element()
}

fn diagnostic_section(id: &'static str, title: &'static str, rows: impl IntoElement) -> Div {
	ui_theme::settings_rows()
		.debug_selector(move || id.into())
		.gap_2()
		.child(
			ui_theme::settings_section_title(title)
				.font_weight(FontWeight::SEMIBOLD)
				.text_color(ui_theme::rgb(TEXT))
				.debug_selector(move || format!("{id}-heading")),
		)
		.child(ui_theme::settings_panel(rows))
}

fn connection_row(view: ConnectionView) -> AnyElement {
	let status = connection_status(view);

	ui_theme::settings_row()
		.debug_selector(|| "health-connection".into())
		.child(ui_theme::settings_label(
			"Service connection",
			connection_detail(view, status.detail),
		))
		.child(status_value("health-connection-state", status))
		.into_any_element()
}

fn connection_detail(view: ConnectionView, detail: &'static str) -> String {
	if let ConnectionView::Quarantined { recovery, .. } = view {
		format!("{detail} {}", quarantine_recovery(recovery))
	} else {
		detail.to_owned()
	}
}

fn report_metadata(report: Option<&DoctorReport>) -> impl IntoElement {
	let mut versions = vec![
		("App version", env!("CARGO_PKG_VERSION").to_owned()),
		("App protocol", protocol_version(CURRENT_VERSION)),
	];

	if let Some(report) = report {
		versions.extend([
			("Report protocol", protocol_version(report.version())),
			("Server identity", report.server_id().as_str().to_owned()),
		]);
	}

	diagnostic_section(
		"health-report-metadata",
		"Versions and identity",
		ui_theme::settings_divided_rows(
			versions.into_iter().map(|(label, value)| detail_value_row(label, value)).collect(),
		),
	)
}

fn native_process_rows(value: Option<&NativeProcessDiagnostics>) -> Vec<AnyElement> {
	let Some(NativeProcessDiagnostics::Available {
		process_id,
		resident_memory_bytes,
		physical_footprint_bytes,
	}) = value
	else {
		return vec![
			ui_theme::settings_row()
				.min_h(gpui::px(30.))
				.child(ui_theme::settings_description(shell::native_process_summary(value)))
				.into_any_element(),
		];
	};

	[
		("Process ID", process_id.to_string()),
		("Resident memory", shell::native_memory_summary(*resident_memory_bytes)),
		("Physical footprint", shell::native_memory_summary(*physical_footprint_bytes)),
	]
	.into_iter()
	.map(|(label, value)| detail_value_row(label, value))
	.collect()
}

fn detail_value_row(label: &'static str, value: String) -> AnyElement {
	ui_theme::settings_row()
		.id(label)
		.debug_selector(move || format!("health-detail-{label}"))
		.role(Role::Label)
		.aria_label(format!("{label}, {value}"))
		.min_h(gpui::px(30.))
		.child(ui_theme::settings_label(label, ""))
		.child(
			ui_theme::settings_description(value)
				.debug_selector(move || format!("health-value-{label}"))
				.line_height(typography::text_size(18.))
				.min_w_0()
				.max_w(gpui::relative(0.65))
				.whitespace_nowrap()
				.text_ellipsis()
				.text_right()
				.font_features(ui_theme::tabular_figures()),
		)
		.into_any_element()
}

fn service_did_not_report(check: &DoctorCheck) -> bool {
	check.codex_issue.is_none()
		&& matches!(
			check.status,
			DoctorStatus::Unknown(DoctorIssue::NotProbed)
				| DoctorStatus::Unavailable(DoctorIssue::NotProbed)
		)
}

fn component_title(component: DoctorComponent, check: Option<&DoctorCheck>) -> SharedString {
	let label = shell::component_label(component);

	match check.and_then(|check| check.evidence) {
		Some(DoctorEvidence::CodexPlugins { installed, enabled, partial: false, .. })
			if installed > 0 =>
			format!("{label} ({enabled} of {installed} enabled)").into(),
		_ => label.into(),
	}
}

fn component_row(
	index: usize,
	label: SharedString,
	presentation: shell::HealthPresentation,
) -> AnyElement {
	ui_theme::settings_row()
		.id(("health-component", index))
		.debug_selector(move || format!("health-component-{index}"))
		.role(Role::ListItem)
		.aria_label(format!("{label} ({})", presentation.label))
		.aria_description(presentation.detail)
		.min_w_0()
		.min_h(gpui::px(30.))
		.items_start()
		.child(ui_theme::settings_label(label, presentation.detail))
		.child(status_value(format!("health-component-state-{index}"), presentation))
		.into_any_element()
}

fn simulation_presentation(check: &DoctorCheck) -> shell::HealthPresentation {
	let (label, detail, tone) = if check.status == DoctorStatus::Ready {
		let detail = match check.component {
			DoctorComponent::BlobIntegrity =>
				"Decodex read the sample and rejected the damaged copy.",
			DoctorComponent::AppServerCapability(AppServerCapability::ThreadArchive) =>
				"Codex archived a test conversation and restored it.",
			DoctorComponent::AppServerCapability(AppServerCapability::NativeCollaboration) =>
				"An Agent started a child Agent that completed its task and replied.",
			_ => return shell::component_presentation(Some(check.status)),
		};

		("Passed", detail, Tone::Success)
	} else if check.codex_issue == Some(CodexDiagnosticIssue::CheckTimedOut) {
		("Timed out", "The simulation took too long. Run checks again.", Tone::Warning)
	} else if check.codex_issue == Some(CodexDiagnosticIssue::ConnectionUnavailable) {
		("Failed", "Decodex could not start the test session. Run checks again.", Tone::Error)
	} else {
		let detail = match check.component {
			DoctorComponent::BlobIntegrity =>
				"The temporary sample failed the storage test. Run checks again.",
			DoctorComponent::AppServerCapability(AppServerCapability::ThreadArchive) =>
				"Codex could not archive and restore the test conversation. Run checks again.",
			_ => "Decodex could not verify the child Agent’s reply. Run checks again.",
		};

		("Failed", detail, Tone::Error)
	};

	shell::HealthPresentation { label, detail, tone }
}

fn plugin_presentation(egm: EgmStatus, partial: bool) -> shell::HealthPresentation {
	let (label, detail, tone) = match egm {
		EgmStatus::Enabled if partial =>
			("EGM enabled", "Codex could not load the full plugin list.", Tone::Success),
		EgmStatus::Enabled => ("Ready", "The required EGM plugin is enabled.", Tone::Success),
		EgmStatus::Disabled =>
			("EGM disabled", "Enable EGM in Codex, then run checks again.", Tone::Warning),
		EgmStatus::Restricted =>
			("EGM restricted", "Codex has blocked EGM. Check your plugin settings.", Tone::Warning),
		EgmStatus::Missing =>
			("EGM not installed", "Open Components to set up EGM.", Tone::Warning),
		EgmStatus::Unconfirmed => (
			"Not verified",
			"Codex returned an incomplete plugin list. Run checks again.",
			Tone::Warning,
		),
	};

	shell::HealthPresentation { label, detail, tone }
}

fn check_presentation(
	component: DoctorComponent,
	check: Option<&DoctorCheck>,
) -> shell::HealthPresentation {
	let status = check.map(|check| check.status);
	let mut presentation = shell::component_presentation(status);

	if let Some(check) = check {
		match check.evidence {
			Some(DoctorEvidence::Simulation) => return simulation_presentation(check),
			Some(DoctorEvidence::CodexPlugins { egm, partial, .. }) =>
				return plugin_presentation(egm, partial),
			None => {},
		}

		if let Some(issue) = check.codex_issue {
			return codex_issue_presentation(issue);
		}
	}

	let DoctorComponent::AppServerCapability(capability) = component else { return presentation };

	if check.is_some_and(service_did_not_report) {
		return shell::HealthPresentation {
			label: "Unavailable",
			detail: SERVICE_CHECKS_UNAVAILABLE,
			tone: Tone::Neutral,
		};
	}
	if status == Some(DoctorStatus::Ready) {
		presentation.label = "Passed";
		presentation.detail = match capability {
			AppServerCapability::Initialize => "A Codex app-server session is connected.",
			AppServerCapability::AccountRead => "Codex returned signed-in account status.",
			AppServerCapability::ThreadList =>
				"Codex replied to a local conversation list request.",
			AppServerCapability::ThreadRead => "Codex returned one conversation’s metadata.",
			AppServerCapability::PaginatedHistory =>
				"Codex returned saved turns and replied to a bounded item request.",
			AppServerCapability::ThreadSearch => "Codex replied to a local conversation search.",
			_ => "Codex returned a verified result.",
		};
	}

	presentation
}

fn codex_issue_presentation(issue: CodexDiagnosticIssue) -> shell::HealthPresentation {
	let (label, detail, tone) = match issue {
		CodexDiagnosticIssue::RuntimePreparing =>
			("Preparing", "Decodex is preparing the Codex runtime.", Tone::Info),
		CodexDiagnosticIssue::RuntimeUnavailable => (
			"Unavailable",
			"Open Components to check preparation of the Codex runtime.",
			Tone::Warning,
		),
		CodexDiagnosticIssue::MethodUnsupported => (
			"Unsupported",
			"The installed Codex schema does not advertise this capability.",
			Tone::Neutral,
		),
		CodexDiagnosticIssue::SchemaOnly => (
			"Not tested",
			"Codex supports this feature. The simulation has not run.",
			Tone::Neutral,
		),
		CodexDiagnosticIssue::NoActiveProcess =>
			("Needs a session", "Open an Agent conversation and run checks again.", Tone::Neutral),
		CodexDiagnosticIssue::SignInRequired =>
			("Sign-in required", "No account is signed in on this Codex session.", Tone::Warning),
		CodexDiagnosticIssue::NoHistory =>
			("Needs history", "The check needs a conversation with saved turns.", Tone::Neutral),
		CodexDiagnosticIssue::HistoryLookupFailed => (
			"History unavailable",
			"Codex could not list a conversation to use for this check.",
			Tone::Warning,
		),
		CodexDiagnosticIssue::CheckTimedOut =>
			("Timed out", "Codex did not reply before the check timed out.", Tone::Warning),
		CodexDiagnosticIssue::CheckRejected =>
			("Failed", "Codex rejected the diagnostic request.", Tone::Error),
		CodexDiagnosticIssue::ResponseInvalid =>
			("Failed", "Codex returned a response in an unexpected format.", Tone::Error),
		CodexDiagnosticIssue::ProcessChanged => (
			"Session changed",
			"The Agent session changed during the check. Run checks again.",
			Tone::Warning,
		),
		CodexDiagnosticIssue::ConnectionUnavailable => (
			"Unavailable",
			"Decodex could not reach the running Codex session. Run checks again.",
			Tone::Warning,
		),
	};

	shell::HealthPresentation { label, detail, tone }
}

fn status_value(id: impl Into<SharedString>, status: shell::HealthPresentation) -> Div {
	let id = id.into();

	gpui::div()
		.debug_selector({
			let id = id.clone();

			move || id.to_string()
		})
		.flex_none()
		.flex()
		.items_center()
		.gap_1()
		.child(ui_feedback::status_indicator(id, status.label, status.tone))
		.child(ui_theme::settings_description(status.label).line_height(typography::text_size(18.)))
}

fn component_section(
	id: &'static str,
	title: &'static str,
	index_offset: usize,
	components: &[DoctorComponent],
	report: &DoctorReport,
) -> AnyElement {
	let simulations = components == SIMULATIONS;
	let codex = !simulations && components.contains(&DoctorComponent::PluginReadiness);
	let no_live_results = codex
		&& components
			.iter()
			.filter(|component| matches!(component, DoctorComponent::AppServerCapability(_)))
			.all(|component| report.check(*component).is_some_and(service_did_not_report));
	let rows = components
		.iter()
		.copied()
		.enumerate()
		.map(|(index, component)| {
			let check = report.check(component);
			let mut presentation = check_presentation(component, check);

			if (no_live_results && component != DoctorComponent::PluginReadiness)
				|| (components == HEALTH_CORE_COMPONENTS
					&& !matches!(presentation.tone, Tone::Warning | Tone::Error))
			{
				presentation.detail = "";
			}

			component_row(index_offset + index, component_title(component, check), presentation)
		})
		.collect();
	let list = ui_theme::settings_divided_rows(rows).id(id).role(Role::List).aria_label(title);

	diagnostic_section(
		id,
		title,
		ui_theme::settings_rows()
			.when(simulations, |rows| {
				rows.child(
					ui_theme::settings_description(SIMULATION_SCOPE)
						.id("health-simulation-scope")
						.role(Role::Label)
						.aria_label(SIMULATION_SCOPE)
						.py(gpui::px(6.)),
				)
			})
			.when(no_live_results, |rows| {
				rows.child(
					ui_theme::settings_description(SERVICE_CHECKS_UNAVAILABLE)
						.id("health-service-checks-unavailable")
						.role(Role::Label)
						.aria_label(SERVICE_CHECKS_UNAVAILABLE)
						.debug_selector(|| "health-service-checks-unavailable".into())
						.py(gpui::px(6.)),
				)
			})
			.child(list),
	)
	.into_any_element()
}

fn control(
	id: &'static str,
	label: &'static str,
	cx: &Context<Shell>,
	action: impl Fn(&mut Shell, &mut Context<Shell>) + 'static,
) -> Stateful<Div> {
	let action = Rc::new(action);
	let click = action.clone();

	ui_theme::settings_button(id, label)
		.on_click(cx.listener(move |shell, _, _, cx| {
			click(shell, cx);

			cx.notify();
		}))
		.on_key_down(cx.listener(move |shell, event: &KeyDownEvent, _, cx| {
			if !event.is_held && ["enter", "space"].contains(&event.keystroke.key.as_str()) {
				action(shell, cx);

				cx.notify();
				cx.stop_propagation();
			}
		}))
}

#[cfg(test)]
mod tests {
	use crate::{
		client_lifecycle::{CompatibilityReason, ConnectionView},
		shell::diagnostics::{
			self, AppServerCapability, CodexDiagnosticIssue, DoctorCheck, DoctorComponent,
			DoctorEvidence, DoctorIssue, DoctorReport, DoctorStatus, EgmStatus,
			HEALTH_CORE_COMPONENTS, HealthLoadState, HealthSnapshot, Tone,
		},
	};

	#[test]
	fn unchecked_codex_capabilities_do_not_hide_local_service_readiness() {
		let report = |native_status, issue| {
			DoctorReport::new(
				decodex_protocol::ServerId::new("check-guidance").unwrap(),
				decodex_protocol::CURRENT_VERSION,
				HEALTH_CORE_COMPONENTS
					.into_iter()
					.map(|component| {
						decodex_protocol::DoctorCheck::new(component, DoctorStatus::Ready)
					})
					.chain(AppServerCapability::ALL.into_iter().map(|capability| {
						decodex_protocol::DoctorCheck::new(
							DoctorComponent::AppServerCapability(capability),
							native_status,
						)
						.with_codex_issue(issue)
					}))
					.collect(),
			)
			.unwrap()
		};
		let mut snapshot = HealthSnapshot {
			load: HealthLoadState::Ready,
			report: Some(report(
				DoctorStatus::Unknown(DoctorIssue::NotProbed),
				Some(CodexDiagnosticIssue::NoActiveProcess),
			)),
			can_refresh: true,
		};

		assert_eq!(diagnostics::summary_presentation(&snapshot).label, "Local services are ready");
		assert_eq!(diagnostics::summary_presentation(&snapshot).tone, Tone::Success);
		assert!(diagnostics::summary_presentation(&snapshot).detail.is_empty());

		snapshot.load = HealthLoadState::Stale;

		assert_eq!(diagnostics::summary_presentation(&snapshot).label, "Report needs an update");
		assert_eq!(diagnostics::summary_presentation(&snapshot).detail, "Connection changed.");

		snapshot.load = HealthLoadState::Offline;

		assert_eq!(
			diagnostics::summary_presentation(&snapshot).detail,
			"Restart Decodex, then check again."
		);

		snapshot.load = HealthLoadState::Ready;
		snapshot.report = Some(report(
			DoctorStatus::Unavailable(DoctorIssue::Authentication),
			Some(CodexDiagnosticIssue::SignInRequired),
		));

		assert_eq!(diagnostics::summary_presentation(&snapshot).tone, Tone::Warning);

		snapshot.report = Some(report(DoctorStatus::Ready, None));

		assert_eq!(diagnostics::summary_presentation(&snapshot).tone, Tone::Success);
	}

	#[test]
	fn codex_checks_distinguish_live_results_from_schema_and_blocked_checks() {
		let present = |capability, status, issue| {
			let component = DoctorComponent::AppServerCapability(capability);
			let check = DoctorCheck::new(component, status).with_codex_issue(issue);

			diagnostics::check_presentation(component, Some(&check))
		};
		let passed = present(AppServerCapability::ThreadSearch, DoctorStatus::Ready, None);
		let archiving = present(
			AppServerCapability::ThreadArchive,
			DoctorStatus::Unknown(DoctorIssue::NotProbed),
			Some(CodexDiagnosticIssue::SchemaOnly),
		);
		let history = present(
			AppServerCapability::PaginatedHistory,
			DoctorStatus::Unknown(DoctorIssue::NotProbed),
			Some(CodexDiagnosticIssue::NoHistory),
		);
		let legacy = present(
			AppServerCapability::ThreadSearch,
			DoctorStatus::Unknown(DoctorIssue::NotProbed),
			None,
		);

		assert_eq!(legacy.label, "Unavailable");
		assert!(legacy.detail.contains("connected Decodex service"));
		assert_eq!(passed.label, "Passed");
		assert_eq!(archiving.label, "Not tested");
		assert!(archiving.detail.contains("has not run"));
		assert_eq!(history.label, "Needs history");
		assert!(history.detail.contains("saved turns"));
	}

	#[test]
	fn plugin_totals_need_a_complete_list_and_session_errors_are_actionable() {
		let component = DoctorComponent::PluginReadiness;

		for (egm, partial, label) in [
			(EgmStatus::Enabled, false, "Ready"),
			(EgmStatus::Enabled, true, "EGM enabled"),
			(EgmStatus::Disabled, false, "EGM disabled"),
			(EgmStatus::Restricted, false, "EGM restricted"),
			(EgmStatus::Missing, false, "EGM not installed"),
			(EgmStatus::Unconfirmed, true, "Not verified"),
		] {
			let status = match egm {
				EgmStatus::Enabled => DoctorStatus::Ready,
				EgmStatus::Unconfirmed => DoctorStatus::Unknown(DoctorIssue::Plugin),
				_ => DoctorStatus::Unavailable(DoctorIssue::Plugin),
			};
			let check =
				DoctorCheck::new(component, status).with_evidence(DoctorEvidence::CodexPlugins {
					installed: 4,
					enabled: 2,
					egm,
					partial,
				});

			assert_eq!(
				diagnostics::component_title(component, Some(&check)).contains("2 of 4 enabled"),
				!partial
			);

			let state = diagnostics::check_presentation(component, Some(&check));

			assert_eq!(state.label, label);
			assert!(!state.detail.is_empty());
		}

		let check = DoctorCheck::new(component, DoctorStatus::Unknown(DoctorIssue::Plugin))
			.with_codex_issue(Some(CodexDiagnosticIssue::NoActiveProcess));

		assert_eq!(
			diagnostics::check_presentation(component, Some(&check)).label,
			"Needs a session"
		);
	}

	#[test]
	fn simulation_results_explain_the_sample_and_keep_the_source_when_copied() {
		let mut checks = vec![];

		for (component, detail) in
			diagnostics::SIMULATIONS.into_iter().zip(["damaged copy", "restored it", "child Agent"])
		{
			let sample = DoctorCheck::new(component, DoctorStatus::Ready)
				.with_evidence(DoctorEvidence::Simulation);
			let state = diagnostics::check_presentation(component, Some(&sample));

			assert_eq!(state.label, "Passed");
			assert!(state.detail.contains(detail));

			checks.push(sample);
		}

		let snapshot = HealthSnapshot {
			load: HealthLoadState::Ready,
			report: Some(
				DoctorReport::new(
					decodex_protocol::ServerId::new("sample-report").unwrap(),
					decodex_protocol::CURRENT_VERSION,
					checks,
				)
				.unwrap(),
			),
			can_refresh: true,
		};
		let text = diagnostics::report_text(
			&snapshot,
			ConnectionView::Online { generation: 1, applied: None },
		);

		assert_eq!(text.matches("simulation").count(), 3);

		let component = DoctorComponent::AppServerCapability(AppServerCapability::ThreadArchive);
		let failed =
			DoctorCheck::new(component, DoctorStatus::Unavailable(DoctorIssue::Simulation))
				.with_evidence(DoctorEvidence::Simulation)
				.with_codex_issue(Some(CodexDiagnosticIssue::CheckTimedOut));
		let presentation = diagnostics::check_presentation(component, Some(&failed));

		assert_eq!(presentation.label, "Timed out");
		assert!(presentation.detail.contains("simulation"));
	}

	#[test]
	fn startup_failure_is_copyable_before_a_service_report() {
		let snapshot =
			HealthSnapshot { load: HealthLoadState::Offline, report: None, can_refresh: false };
		let copied = diagnostics::report_text(
			&snapshot,
			ConnectionView::Incompatible(CompatibilityReason::ProtocolMinor),
		);

		assert!(copied.starts_with("Decodex diagnostics\nReport state: Offline\n"));
		assert!(copied.contains("Connection: Cannot connect\n"));
		assert!(copied.contains("The service uses an incompatible protocol version."));
		assert!(copied.contains("No service report is available."));
	}
}
