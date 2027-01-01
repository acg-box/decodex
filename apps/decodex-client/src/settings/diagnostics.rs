//! Service diagnostics. Only the protocol's bounded doctor report can reach the clipboard.
use nsh_core::prelude::{
	self, AnyElement, Element as _, FontWeight, Interactive as _, IntoElement as _,
	ParentElement as _, Signal, Styled as _, View,
};

use crate::{
	motion,
	settings::{self, Client, Request, Tab},
	startup, timeline,
};
use decodex_protocol::{
	AppServerCapability, CURRENT_VERSION, CodexDiagnosticIssue, DoctorCheck, DoctorClient,
	DoctorComponent, DoctorEvidence, DoctorIssue, DoctorReport, DoctorStatus, EgmStatus,
	NativeProcessDiagnostics, ProtocolVersion,
};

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
const SIMULATIONS: [DoctorComponent; 4] = [
	DoctorComponent::BlobIntegrity,
	DoctorComponent::AppServerCapability(AppServerCapability::ThreadSearch),
	DoctorComponent::AppServerCapability(AppServerCapability::ThreadArchive),
	DoctorComponent::AppServerCapability(AppServerCapability::NativeCollaboration),
];
const SIMULATION_SCOPE: &str =
	"These tests use temporary data and simulated replies. They do not use your account quota.";
const SERVICE_CHECKS_UNAVAILABLE: &str = "The connected Decodex service does not provide Codex check results. Restart Decodex with the updated service, then run checks again.";

#[derive(Clone, Copy)]
enum Tone {
	Neutral,
	Info,
	Success,
	Warning,
	Error,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum State {
	Offline,
	Reconnecting,
	Connecting,
	Loading,
	Refused,
	Ready,
}

struct HealthPresentation {
	label: &'static str,
	detail: &'static str,
	tone: Tone,
}

pub(super) fn panel(client: Client) -> View {
	// Rebuild the request owner when the connection changes. A result from the previous
	// session must not replace the report for the current service.
	prelude::view().flex_1().min_h(prelude::px(0.)).child(prelude::dynamic(move || {
		let connected = client.connected.get();

		prelude::untracked(move || session(client, connected))
	}))
}

fn session(client: Client, connected: bool) -> View {
	let request = Request::<DoctorReport>::new();
	let refresh = move || {
		if !connected {
			return;
		}

		request.run("Running checks…", async move {
			let profile = client.profile.get().ok_or("Cannot connect to local services.")?;

			crate::background(async move { DoctorClient::new(profile).query().await })
				.await
				.ok()
				.and_then(Result::ok)
				.ok_or_else(|| "Could not update the report. Run checks again.".into())
		});
	};

	refresh();

	let pending = prelude::computed(move || request.active());
	let state = prelude::computed(move || report_state(client, request));
	let copy = timeline::copy_button("Copy report", move || {
		let value = request.data.with_untracked(|r| report_text(state.get_untracked(), r.as_ref()));

		(value, move |error| client.error(error))
	})
	.disabled(move || pending.get())
	.focusable(move || !pending.get())
	.opacity(move || if pending.get() { 0.45_f32 } else { 1. });
	let controls = settings::actions().child(copy).child(if connected {
		super::page_refresh("Run diagnostic checks", pending, refresh).into_element()
	} else {
		prelude::dynamic(move || {
			let error = client.connection_error.get().unwrap_or_default();
			let recovery = startup::recovery(&error);

			settings::choice_button(recovery.label, recovery.label, false, move || {
				client.connect(recovery.install)
			})
			.disabled(client.connecting.get())
		})
		.into_element()
	});
	let header = prelude::view()
		.w_full()
		.flex_none()
		.px(prelude::px(24.))
		.pt(prelude::px(16.))
		.items_center()
		.child(
			settings::actions()
				.w_full()
				.max_w(prelude::px(620.))
				.justify_between()
				.child(super::page_title(Tab::Diagnostics))
				.child(controls),
		);
	let reveal = motion::extent(move || if state.get() == State::Loading { 0. } else { 1. }, 160.);
	let content = motion::scroll().flex_1().min_h(prelude::px(0.)).child(
		prelude::view()
			.w_full()
			.px(prelude::px(24.))
			.pt(prelude::px(16.))
			.pb(prelude::px(24.))
			.items_center()
			.child(prelude::dynamic(move || {
				let state = state.get();

				request.data.with(|r| {
					report_content(
						state,
						r.as_ref(),
						client.connection_error.get().as_deref(),
						reveal,
					)
				})
			})),
	);

	prelude::view().flex_1().min_h(prelude::px(0.)).child(header).child(content)
}

fn report_state(client: Client, request: Request<DoctorReport>) -> State {
	if client.connecting.get() {
		State::Connecting
	} else if client.reconnecting() {
		State::Reconnecting
	} else if !client.connected.get() {
		State::Offline
	} else if request.active() && request.data.with(Option::is_none) {
		State::Loading
	} else if request.error.get().is_some() {
		State::Refused
	} else {
		State::Ready
	}
}

fn report_text(state: State, report: Option<&DoctorReport>) -> String {
	let heading = format!("Decodex diagnostics\nReport state: {state:?}\n");

	if let Some(report) = report
		&& let Ok(json) = serde_json::to_string_pretty(report)
	{
		return heading + &json;
	}

	format!(
		"{heading}App version: {}\nApp protocol: {}\nNo service report is available.",
		env!("CARGO_PKG_VERSION"),
		protocol_version(CURRENT_VERSION)
	)
}

fn codex_checks() -> Vec<DoctorComponent> {
	AppServerCapability::ALL
		.into_iter()
		.map(DoctorComponent::AppServerCapability)
		.filter(|component| !SIMULATIONS.contains(component))
		.chain([DoctorComponent::PluginReadiness])
		.collect()
}

fn report_content(
	state: State,
	report: Option<&DoctorReport>,
	error: Option<&str>,
	reveal: Signal<f32>,
) -> View {
	let page = settings::column().max_w(prelude::px(620.)).child(connection(state, report, error));

	if state == State::Loading {
		return page;
	}

	let mut sections = settings::column().opacity(move || reveal.get());
	let mut versions = vec![
		value_row("App version", env!("CARGO_PKG_VERSION").into()),
		value_row("App protocol", protocol_version(CURRENT_VERSION)),
	];

	if let Some(report) = report {
		sections = sections
			.child(checks("Codex capabilities", &codex_checks(), report))
			.child(checks("Simulations", &SIMULATIONS, report))
			.child(checks("Local services", &HEALTH_CORE_COMPONENTS, report))
			.child(section("Agent process", process(report.native_process())));

		versions.extend([
			value_row("Report protocol", protocol_version(report.version())),
			value_row("Server identity", report.server_id().as_str().into()),
		]);
	}

	page.child(sections.child(section("Versions and identity", settings::divided(versions))))
}

fn connection(state: State, report: Option<&DoctorReport>, error: Option<&str>) -> View {
	let (label, tone) = match state {
		State::Connecting => ("Connecting", Tone::Warning),
		State::Reconnecting => ("Reconnecting", Tone::Warning),
		State::Offline => ("Disconnected", Tone::Warning),
		_ => ("Online", Tone::Success),
	};
	let mut rows = vec![settings::row("Service connection", "", badge(label, tone)).into_element()];
	let status = match state {
		State::Connecting => Some("Decodex is connecting to the local service."),
		State::Reconnecting =>
			Some(error.unwrap_or("Work may still be running. Decodex will retry the connection.")),
		State::Offline => Some(error.unwrap_or("Decodex could not reach the local service.")),
		State::Refused if report.is_some() =>
			Some("Could not refresh. Showing the previous report. Run checks again."),
		State::Refused => Some("Could not load the report. Run checks again."),
		State::Ready | State::Loading => None,
	};

	if let Some(message) = status {
		rows.push(settings::body(message).selectable(true).py(prelude::px(7.)).into_element());
	} else if let Some(report) = report {
		for (title, detail) in issues(report) {
			rows.push(super::label(title, detail).py(prelude::px(6.)).into_element());
		}
	}

	settings::card(settings::divided(rows))
}

fn issues(report: &DoctorReport) -> Vec<(&'static str, &'static str)> {
	let mut issues = Vec::new();

	for check in report.checks() {
		let issue = match check.status {
			DoctorStatus::Ready
			| DoctorStatus::Unknown(DoctorIssue::NotProbed | DoctorIssue::Disabled)
			| DoctorStatus::Unavailable(DoctorIssue::NotProbed | DoctorIssue::Disabled) => continue,
			// Optional EGM availability belongs in the plugin details, not the
			// list of failures that require intervention to restore service.
			DoctorStatus::Unknown(DoctorIssue::Plugin)
			| DoctorStatus::Unavailable(DoctorIssue::Plugin)
				if check.component == DoctorComponent::PluginReadiness =>
				continue,
			DoctorStatus::Unknown(issue) | DoctorStatus::Unavailable(issue) =>
				issue_description(issue),
		};

		if !issues.contains(&issue) {
			issues.push(issue);
		}
	}

	issues
}

fn section(title: &'static str, rows: View) -> View {
	prelude::view()
		.w_full()
		.min_w(prelude::px(0.))
		.gap(prelude::px(8.))
		.child(
			settings::body(title)
				.text_size(prelude::px(12.))
				.font_weight(FontWeight::SEMIBOLD)
				.px(prelude::px(12.)),
		)
		.child(settings::card(rows))
}

fn value_row(label: &'static str, value: String) -> AnyElement {
	settings::row(
		label,
		"",
		settings::note(value)
			.line_height(prelude::px(18.))
			.max_w(prelude::relative(0.65))
			.truncate()
			.text_right(),
	)
	.min_h(prelude::px(30.))
	.into_element()
}

fn process(value: Option<&NativeProcessDiagnostics>) -> View {
	let message = match value {
		Some(NativeProcessDiagnostics::Available {
			process_id,
			resident_memory_bytes,
			physical_footprint_bytes,
		}) =>
			return settings::divided(vec![
				value_row("Process ID", process_id.to_string()),
				value_row("Resident memory", native_memory_summary(*resident_memory_bytes)),
				value_row("Physical footprint", native_memory_summary(*physical_footprint_bytes)),
			]),
		None => "No process measurements yet.",
		Some(NativeProcessDiagnostics::Inactive) => "No agent running.",
		Some(NativeProcessDiagnostics::Unsupported) =>
			"Process diagnostics unsupported by this Codex version.",
		Some(NativeProcessDiagnostics::Unavailable) =>
			"Process details unavailable. Refresh to retry.",
	};

	prelude::view().min_h(prelude::px(30.)).justify_center().child(settings::note(message))
}

fn badge(label: &'static str, tone: Tone) -> View {
	let color = move || {
		let colors = super::palette();

		prelude::rgb(match tone {
			Tone::Neutral => colors.text_muted,
			Tone::Info => colors.status_info,
			Tone::Success => colors.status_success,
			Tone::Warning => colors.status_warning,
			Tone::Error => colors.status_error,
		})
	};

	settings::actions()
		.flex_none()
		.gap(prelude::px(4.))
		.child(
			prelude::view()
				.w(prelude::px(10.))
				.h(prelude::px(18.))
				.items_center()
				.justify_center()
				.child(prelude::view().size(prelude::px(6.)).rounded(prelude::px(3.)).bg(color)),
		)
		.child(settings::note(label).line_height(prelude::px(18.)))
}

fn checks(title: &'static str, components: &[DoctorComponent], report: &DoctorReport) -> View {
	let no_live_results = components.contains(&DoctorComponent::PluginReadiness)
		&& components
			.iter()
			.filter(|c| matches!(c, DoctorComponent::AppServerCapability(_)))
			.all(|c| report.check(*c).is_some_and(service_did_not_report));
	let mut list = prelude::view().w_full();

	if components == SIMULATIONS {
		list = list.child(settings::note(SIMULATION_SCOPE).py(prelude::px(6.)));
	} else if no_live_results {
		list = list.child(settings::note(SERVICE_CHECKS_UNAVAILABLE).py(prelude::px(6.)));
	}

	let rows = components
		.iter()
		.copied()
		.map(|component| {
			let check = report.check(component);
			let mut p = check_presentation(component, check);

			if (no_live_results && component != DoctorComponent::PluginReadiness)
				|| (components == HEALTH_CORE_COMPONENTS
					&& !matches!(p.tone, Tone::Error | Tone::Warning))
			{
				p.detail = "";
			}

			settings::row(component_title(component, check), p.detail, badge(p.label, p.tone))
				.min_h(prelude::px(30.))
				.items_start()
				.into_element()
		})
		.collect();

	section(title, list.child(settings::divided(rows)))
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

fn service_did_not_report(check: &DoctorCheck) -> bool {
	check.codex_issue.is_none()
		&& matches!(
			check.status,
			DoctorStatus::Unknown(DoctorIssue::NotProbed)
				| DoctorStatus::Unavailable(DoctorIssue::NotProbed)
		)
}

fn component_title(component: DoctorComponent, check: Option<&DoctorCheck>) -> String {
	let label = component_label(component);

	match check.and_then(|check| check.evidence) {
		Some(DoctorEvidence::CodexPlugins { installed, enabled, partial: false, .. })
			if installed > 0 =>
			format!("{label} ({enabled} of {installed} enabled)"),
		_ => label.into(),
	}
}

fn simulation_presentation(check: &DoctorCheck) -> HealthPresentation {
	let (label, detail, tone) = if check.status == DoctorStatus::Ready {
		let detail = match check.component {
			DoctorComponent::BlobIntegrity =>
				"Decodex read the sample and rejected the damaged copy.",
			DoctorComponent::AppServerCapability(AppServerCapability::ThreadSearch) =>
				"Codex found the sample message in a temporary conversation.",
			DoctorComponent::AppServerCapability(AppServerCapability::ThreadArchive) =>
				"Codex archived a test conversation and restored it.",
			DoctorComponent::AppServerCapability(AppServerCapability::NativeCollaboration) =>
				"An Agent started a child Agent that completed its task and replied.",
			_ => return component_presentation(Some(check.status)),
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
			DoctorComponent::AppServerCapability(AppServerCapability::ThreadSearch) =>
				"Codex could not find the sample message. Run checks again.",
			DoctorComponent::AppServerCapability(AppServerCapability::ThreadArchive) =>
				"Codex could not archive and restore the test conversation. Run checks again.",
			_ => "Decodex could not verify the child Agent’s reply. Run checks again.",
		};

		("Failed", detail, Tone::Error)
	};

	HealthPresentation { label, detail, tone }
}

fn plugin_presentation(egm: EgmStatus, partial: bool) -> HealthPresentation {
	let (label, detail, tone) = match egm {
		EgmStatus::Enabled if partial =>
			("EGM enabled", "Codex could not load the full plugin list.", Tone::Success),
		EgmStatus::Enabled => ("Ready", "EGM is available for design and review.", Tone::Success),
		EgmStatus::Disabled => (
			"EGM disabled",
			"Enable EGM in Codex to use its design and review tools.",
			Tone::Neutral,
		),
		EgmStatus::Restricted =>
			("EGM restricted", "Codex policy blocks this optional plugin.", Tone::Info),
		EgmStatus::Missing => (
			"EGM not installed",
			"You can install EGM in Components for design and review.",
			Tone::Neutral,
		),
		EgmStatus::Unconfirmed => (
			"Not verified",
			"Codex returned an incomplete plugin list. Run checks again.",
			Tone::Warning,
		),
	};

	HealthPresentation { label, detail, tone }
}

fn check_presentation(
	component: DoctorComponent,
	check: Option<&DoctorCheck>,
) -> HealthPresentation {
	let status = check.map(|check| check.status);
	let mut presentation = component_presentation(status);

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
		return HealthPresentation {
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

fn codex_issue_presentation(issue: CodexDiagnosticIssue) -> HealthPresentation {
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

	HealthPresentation { label, detail, tone }
}

fn native_memory_summary(value: Option<u64>) -> String {
	value.map_or_else(
		|| "Not reported".into(),
		|bytes| format!("{:.1} MiB", bytes as f64 / 1_048_576.),
	)
}

fn protocol_version(version: ProtocolVersion) -> String {
	format!("{}.{}", version.major, version.minor)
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

#[cfg(test)]
mod tests {
	use crate::{
		client::tests,
		settings::diagnostics::{
			self, AppServerCapability, CURRENT_VERSION, CodexDiagnosticIssue, DoctorCheck,
			DoctorComponent, DoctorEvidence, DoctorIssue, DoctorReport, DoctorStatus, EgmStatus,
			HEALTH_CORE_COMPONENTS, Request, SIMULATIONS, State, Tone,
		},
	};

	#[test]
	fn a_refresh_keeps_the_previous_results_in_place_until_the_response() {
		tests::run(|client| {
			let request = Request::new();

			client.connected.set(true);
			request.busy.set(Some("Running checks…"));

			assert_eq!(diagnostics::report_state(client, request), State::Loading);

			let report = DoctorReport::new(
				decodex_protocol::ServerId::new("service").unwrap(),
				CURRENT_VERSION,
				vec![DoctorCheck::new(DoctorComponent::Configuration, DoctorStatus::Ready)],
			)
			.unwrap();

			request.data.set(Some(report));
			request.busy.set(None);

			assert_eq!(diagnostics::report_state(client, request), State::Ready);

			request.busy.set(Some("Running checks…"));

			assert!(request.active());
			assert_eq!(diagnostics::report_state(client, request), State::Ready);

			request.error.set(Some("Offline".into()));
			request.busy.set(None);

			assert_eq!(diagnostics::report_state(client, request), State::Refused);
			assert!(request.data.with(Option::is_some));
		});
	}

	#[test]
	fn display_order_accounts_for_each_protocol_component_once() {
		let all = diagnostics::codex_checks()
			.into_iter()
			.chain(SIMULATIONS)
			.chain(HEALTH_CORE_COMPONENTS)
			.collect::<Vec<_>>();

		assert_eq!(all.len(), DoctorComponent::ALL.len());
		assert!(DoctorComponent::ALL.iter().all(|component| all.contains(component)));
		assert_eq!(diagnostics::native_memory_summary(Some(1_572_864)), "1.5 MiB");
		assert_eq!(diagnostics::native_memory_summary(None), "Not reported");
	}

	#[test]
	fn disconnected_copy_has_no_previous_report_or_private_error_text() {
		let copied = diagnostics::report_text(State::Offline, None);

		assert!(copied.starts_with("Decodex diagnostics\nReport state: Offline\n"));
		assert!(copied.contains("No service report is available."));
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
			assert!(!state.detail.contains("required"));

			if matches!(egm, EgmStatus::Disabled | EgmStatus::Missing) {
				assert!(matches!(state.tone, Tone::Neutral));
			}

			let report = DoctorReport::new(
				decodex_protocol::ServerId::new("plugins").unwrap(),
				CURRENT_VERSION,
				vec![check],
			)
			.unwrap();

			assert!(diagnostics::issues(&report).is_empty());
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

		for (component, detail) in SIMULATIONS.into_iter().zip([
			"damaged copy",
			"sample message",
			"restored it",
			"child Agent",
		]) {
			let sample = DoctorCheck::new(component, DoctorStatus::Ready)
				.with_evidence(DoctorEvidence::Simulation);
			let state = diagnostics::check_presentation(component, Some(&sample));

			assert_eq!(state.label, "Passed");
			assert!(state.detail.contains(detail));

			checks.push(sample);
		}

		let report = DoctorReport::new(
			decodex_protocol::ServerId::new("sample-report").unwrap(),
			CURRENT_VERSION,
			checks,
		)
		.unwrap();
		let text = diagnostics::report_text(State::Ready, Some(&report));

		assert_eq!(text.matches("simulation").count(), SIMULATIONS.len());

		let component = DoctorComponent::AppServerCapability(AppServerCapability::ThreadArchive);
		let failed =
			DoctorCheck::new(component, DoctorStatus::Unavailable(DoctorIssue::Simulation))
				.with_evidence(DoctorEvidence::Simulation)
				.with_codex_issue(Some(CodexDiagnosticIssue::CheckTimedOut));
		let presentation = diagnostics::check_presentation(component, Some(&failed));

		assert_eq!(presentation.label, "Timed out");
		assert!(presentation.detail.contains("simulation"));
	}
}
