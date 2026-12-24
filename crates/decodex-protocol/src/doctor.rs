//! Bounded, redacted doctor/status contract carried only by the versioned protocol.

use std::{
	collections::BTreeSet,
	error::Error,
	fmt::{Display, Formatter},
};

use serde::{Deserialize, Deserializer, Serialize, de::Error as _};

use crate::{ProtocolVersion, ServerId};

/// Maximum number of typed checks in one doctor report.
pub const MAX_DOCTOR_CHECKS: usize = 32;

/// One refresh of the active native process; this is not a leak diagnosis.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum NativeProcessDiagnostics {
	/// No native Agent process is active. A Health refresh does not start one.
	Inactive,
	/// The installed native process has no diagnostics endpoint.
	Unsupported,
	/// The sample failed or its process changed during the query.
	Unavailable,
	/// Native process-local resource observations.
	Available {
		/// Native process ID.
		process_id: u32,
		/// Resident memory, when the platform reports it.
		resident_memory_bytes: Option<u64>,
		/// Physical footprint, when the platform reports it.
		physical_footprint_bytes: Option<u64>,
	},
}

/// One authoritative, server-produced doctor/status report.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct DoctorReport {
	server_id: ServerId,
	version: ProtocolVersion,
	checks: Vec<DoctorCheck>,
	#[serde(skip_serializing_if = "Option::is_none")]
	native_process: Option<NativeProcessDiagnostics>,
}
impl DoctorReport {
	/// Construct a bounded report with at most one check for each typed component.
	pub fn new(
		server_id: ServerId,
		version: ProtocolVersion,
		checks: Vec<DoctorCheck>,
	) -> Result<Self, DoctorContractError> {
		if checks.len() > MAX_DOCTOR_CHECKS {
			return Err(DoctorContractError::TooManyChecks);
		}

		let unique = checks.iter().map(|check| check.component).collect::<BTreeSet<_>>();

		if unique.len() != checks.len() {
			return Err(DoctorContractError::DuplicateComponent);
		}

		Ok(Self { server_id, version, checks, native_process: None })
	}

	/// Attach an optional process observation without changing component readiness.
	pub fn with_native_process(mut self, observation: NativeProcessDiagnostics) -> Self {
		self.native_process = Some(observation);

		self
	}

	/// Most recent native process observation in this report.
	pub fn native_process(&self) -> Option<&NativeProcessDiagnostics> {
		self.native_process.as_ref()
	}

	/// Stable identity of the server host that produced the report.
	pub fn server_id(&self) -> &ServerId {
		&self.server_id
	}

	/// Protocol version owning this report shape.
	pub const fn version(&self) -> ProtocolVersion {
		self.version
	}

	/// Fixed, bounded typed checks. No server-host path or credential text is representable.
	pub fn checks(&self) -> &[DoctorCheck] {
		&self.checks
	}

	/// Look up one typed component without relying on report ordering.
	pub fn check(&self, component: DoctorComponent) -> Option<&DoctorCheck> {
		self.checks.iter().find(|check| check.component == component)
	}

	/// Whether this report contains exactly the complete current component set.
	///
	/// Ordering is not authoritative. Construction and decoding separately enforce
	/// boundedness and uniqueness.
	pub fn has_current_component_set(&self) -> bool {
		self.checks.len() == DoctorComponent::ALL.len()
			&& DoctorComponent::ALL.into_iter().all(|component| self.check(component).is_some())
	}
}

impl<'de> Deserialize<'de> for DoctorReport {
	fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
	where
		D: Deserializer<'de>,
	{
		#[derive(Deserialize)]
		struct RawDoctorReport {
			server_id: ServerId,
			version: ProtocolVersion,
			checks: Vec<DoctorCheck>,
			native_process: Option<NativeProcessDiagnostics>,
		}

		let raw = RawDoctorReport::deserialize(deserializer)?;
		let mut report =
			Self::new(raw.server_id, raw.version, raw.checks).map_err(D::Error::custom)?;

		report.native_process = raw.native_process;

		Ok(report)
	}
}

/// What a check verified. The absence of evidence is not a successful simulation.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "source", rename_all = "snake_case")]
pub enum DoctorEvidence {
	/// Decodex exercised a temporary fixture, with no user content or paid inference.
	Simulation,
	/// A redacted summary of the native catalog. Optional plugin names stay private.
	CodexPlugins {
		/// Installed plugins, excluding install suggestions.
		installed: u16,
		/// Installed plugins reported as enabled by Codex.
		enabled: u16,
		/// Whether Codex failed to read one or more marketplaces.
		partial: bool,
		/// Availability of the optional EGM plugin.
		egm: EgmStatus,
	},
}

/// What the Codex plugin inventory establishes about EGM.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EgmStatus {
	/// Codex reports the installed plugin as enabled.
	Enabled,
	/// The plugin is installed but switched off.
	Disabled,
	/// The plugin is unavailable under current policy.
	Restricted,
	/// A complete inventory has no installation.
	Missing,
	/// An incomplete inventory cannot establish the current state.
	Unconfirmed,
}

/// A single bounded doctor observation.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct DoctorCheck {
	/// Typed subsystem or authority boundary observed by `decodex serve`.
	pub component: DoctorComponent,
	/// Typed readiness and failure class with no free-form external text.
	pub status: DoctorStatus,
	/// Optional redacted detail for one Codex capability. Older services may omit it.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub codex_issue: Option<CodexDiagnosticIssue>,
	/// The source and scope of the evidence, when available.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub evidence: Option<DoctorEvidence>,
}
impl DoctorCheck {
	/// Construct one typed check.
	pub const fn new(component: DoctorComponent, status: DoctorStatus) -> Self {
		Self { component, status, codex_issue: None, evidence: None }
	}

	/// Keep the evidence with the result in desktop and command-line reports.
	pub const fn with_evidence(mut self, evidence: DoctorEvidence) -> Self {
		self.evidence = Some(evidence);

		self
	}

	/// Attach a redacted Codex reason while retaining the existing readiness state.
	pub const fn with_codex_issue(mut self, issue: Option<CodexDiagnosticIssue>) -> Self {
		self.codex_issue = issue;

		self
	}
}

/// Additional detail from a bounded native Codex capability check.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CodexDiagnosticIssue {
	/// The native runtime is still preparing.
	RuntimePreparing,
	/// No attested native runtime is available.
	RuntimeUnavailable,
	/// The generated schema or native process does not support the method.
	MethodUnsupported,
	/// The installed schema includes the capability and live execution was not tested.
	SchemaOnly,
	/// No Agent process is active.
	NoActiveProcess,
	/// The running process has no signed-in account.
	SignInRequired,
	/// The bounded lookup found no suitable thread or turn.
	NoHistory,
	/// A prerequisite history lookup failed.
	HistoryLookupFailed,
	/// The native request exceeded the check deadline.
	CheckTimedOut,
	/// The native process rejected the read-only request.
	CheckRejected,
	/// The native response did not match the expected bounded data.
	ResponseInvalid,
	/// The native process changed before the result could be accepted.
	ProcessChanged,
	/// The retained native connection could not carry the check.
	ConnectionUnavailable,
}
impl CodexDiagnosticIssue {
	/// Stable machine-readable name used in a diagnostic report.
	pub const fn as_str(self) -> &'static str {
		match self {
			Self::RuntimePreparing => "runtime_preparing",
			Self::RuntimeUnavailable => "runtime_unavailable",
			Self::MethodUnsupported => "method_unsupported",
			Self::SchemaOnly => "schema_only",
			Self::NoActiveProcess => "no_active_process",
			Self::SignInRequired => "sign_in_required",
			Self::NoHistory => "no_history",
			Self::HistoryLookupFailed => "history_lookup_failed",
			Self::CheckTimedOut => "check_timed_out",
			Self::CheckRejected => "check_rejected",
			Self::ResponseInvalid => "response_invalid",
			Self::ProcessChanged => "process_changed",
			Self::ConnectionUnavailable => "connection_unavailable",
		}
	}
}

/// Doctor components owned by the current server slice.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Deserialize, Serialize)]
#[serde(tag = "kind", content = "detail", rename_all = "snake_case")]
pub enum DoctorComponent {
	/// Typed operator configuration.
	Configuration,
	/// Bundled local product-state authority.
	ProductStore,
	/// Ordinary Conversation execution composition.
	Conversation,
	/// Versioned WebSocket application protocol.
	Protocol,
	/// Negotiated protocol compatibility window and current report schema.
	ProtocolVersion,
	/// Stable server-host identity.
	ServerIdentity,
	/// Shared Codex-owned home used for continuation.
	SharedCodexHome,
	/// One exact typed app-server capability.
	AppServerCapability(AppServerCapability),
	/// Content-addressed blob-store integrity.
	BlobIntegrity,
	/// Daemon-private credential storage boundary.
	CredentialVault,
	/// Codex plugin inventory and EGM availability.
	PluginReadiness,
}
impl DoctorComponent {
	/// Complete closed component set in stable diagnostic order.
	pub const ALL: [Self; 18] = [
		Self::Configuration,
		Self::ProductStore,
		Self::Conversation,
		Self::Protocol,
		Self::ProtocolVersion,
		Self::ServerIdentity,
		Self::SharedCodexHome,
		Self::AppServerCapability(AppServerCapability::Initialize),
		Self::AppServerCapability(AppServerCapability::AccountRead),
		Self::AppServerCapability(AppServerCapability::ThreadList),
		Self::AppServerCapability(AppServerCapability::ThreadRead),
		Self::AppServerCapability(AppServerCapability::ThreadArchive),
		Self::AppServerCapability(AppServerCapability::PaginatedHistory),
		Self::AppServerCapability(AppServerCapability::NativeCollaboration),
		Self::AppServerCapability(AppServerCapability::ThreadSearch),
		Self::BlobIntegrity,
		Self::CredentialVault,
		Self::PluginReadiness,
	];
}

/// App-server capabilities exposed without raw method or schema text.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AppServerCapability {
	/// JSON-RPC initialization handshake.
	Initialize,
	/// Active-account identity readback.
	AccountRead,
	/// Bounded thread listing.
	ThreadList,
	/// Exact-ID thread readback.
	ThreadRead,
	/// Explicit thread archival.
	ThreadArchive,
	/// Paginated persisted history.
	PaginatedHistory,
	/// Native run-local collaboration events.
	NativeCollaboration,
	/// Read-only thread search without a global-discovery claim.
	ThreadSearch,
}
impl AppServerCapability {
	/// Complete closed capability set in stable report order.
	pub const ALL: [Self; 8] = [
		Self::Initialize,
		Self::AccountRead,
		Self::ThreadList,
		Self::ThreadRead,
		Self::ThreadArchive,
		Self::PaginatedHistory,
		Self::NativeCollaboration,
		Self::ThreadSearch,
	];
}

/// Readiness classification for one doctor component.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "state", content = "issue", rename_all = "snake_case")]
pub enum DoctorStatus {
	/// The server established readiness through the owning boundary.
	Ready,
	/// The component cannot currently serve its contract.
	Unavailable(DoctorIssue),
	/// No bounded observation currently establishes readiness or unavailability.
	Unknown(DoctorIssue),
}

/// Closed, redacted doctor failure classes and deterministic fixture outcomes.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DoctorIssue {
	/// A required credential or authenticated boundary was unavailable.
	Authentication,
	/// The plugin inventory or EGM availability could not be verified.
	Plugin,
	/// The typed operator configuration file was absent.
	ConfigurationMissing,
	/// The typed operator configuration was malformed.
	ConfigurationMalformed,
	/// The operator configuration schema version was unsupported.
	ConfigurationVersion,
	/// No usable local database configuration was available.
	DatabaseNotConfigured,
	/// Local database configuration was malformed.
	DatabaseMalformedConfig,
	/// The local product database could not be opened.
	DatabaseUnreachable,
	/// Exact-current database verification found an incompatible state.
	DatabaseIncompatible,
	/// The steady-state database owner or file retains forbidden authority.
	UnsafeDatabaseAuthority,
	/// No connection to the daemon protocol was established.
	ProtocolDisconnected,
	/// The requested protocol revision was outside the compatibility window.
	ProtocolVersionMismatch,
	/// The connected server did not match the expected stable identity.
	ServerIdentityMismatch,
	/// No durable stable server identity could be loaded or created.
	ServerIdentityUnavailable,
	/// A server-host path failed its safety contract.
	UnsafeHostPath,
	/// Content or storage integrity could not be established.
	Integrity,
	/// The isolated sample did not pass. This is not evidence of damaged user data.
	Simulation,
	/// The owning boundary was intentionally not probed.
	NotProbed,
	/// The capability is intentionally disabled by an active gate.
	Disabled,
}
impl DoctorIssue {
	/// Complete closed issue set in stable diagnostic order.
	pub const ALL: [Self; 19] = [
		Self::Authentication,
		Self::Plugin,
		Self::ConfigurationMissing,
		Self::ConfigurationMalformed,
		Self::ConfigurationVersion,
		Self::DatabaseNotConfigured,
		Self::DatabaseMalformedConfig,
		Self::DatabaseUnreachable,
		Self::DatabaseIncompatible,
		Self::UnsafeDatabaseAuthority,
		Self::ProtocolDisconnected,
		Self::ProtocolVersionMismatch,
		Self::ServerIdentityMismatch,
		Self::ServerIdentityUnavailable,
		Self::UnsafeHostPath,
		Self::Integrity,
		Self::Simulation,
		Self::NotProbed,
		Self::Disabled,
	];
}

/// A report violated its mechanical boundedness or uniqueness contract.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DoctorContractError {
	/// The report exceeded [`MAX_DOCTOR_CHECKS`].
	TooManyChecks,
	/// More than one check named the same typed component.
	DuplicateComponent,
}
impl Display for DoctorContractError {
	fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
		match self {
			Self::TooManyChecks => formatter.write_str("doctor report exceeds the check limit"),
			Self::DuplicateComponent => formatter.write_str("doctor report repeats a component"),
		}
	}
}

impl Error for DoctorContractError {}

#[cfg(test)]
mod tests {
	use crate::{
		CURRENT_VERSION, DoctorCheck, DoctorComponent, DoctorContractError, DoctorIssue,
		DoctorReport, DoctorStatus, MAX_DOCTOR_CHECKS, ServerId,
	};

	#[test]
	fn codex_issue_is_additive_to_the_current_doctor_check() {
		#[derive(serde::Deserialize)]
		struct LegacyDoctorCheck {
			component: DoctorComponent,
			status: DoctorStatus,
		}

		let component =
			DoctorComponent::AppServerCapability(super::AppServerCapability::ThreadArchive);
		let status = DoctorStatus::Unknown(DoctorIssue::NotProbed);
		let without_reason = DoctorCheck::new(component, status);
		let old = serde_json::to_value(without_reason).unwrap();

		assert!(old.get("codex_issue").is_none());
		assert_eq!(serde_json::from_value::<DoctorCheck>(old).unwrap(), without_reason);

		let issue = super::CodexDiagnosticIssue::SchemaOnly;
		let with_reason = without_reason.with_codex_issue(Some(issue));
		let new = serde_json::to_value(with_reason).unwrap();

		assert_eq!(new["codex_issue"], issue.as_str());
		assert_eq!(serde_json::from_value::<DoctorCheck>(new.clone()).unwrap(), with_reason);

		let old_reader = serde_json::from_value::<LegacyDoctorCheck>(new).unwrap();

		assert_eq!(old_reader.component, component);
		assert_eq!(old_reader.status, status);
	}

	#[test]
	fn evidence_identifies_the_source_without_changing_older_checks() {
		let check = DoctorCheck::new(DoctorComponent::BlobIntegrity, DoctorStatus::Ready);
		let old = serde_json::to_value(check).unwrap();

		assert!(old.get("evidence").is_none());
		assert_eq!(serde_json::from_value::<DoctorCheck>(old).unwrap().evidence, None);

		let sample = check.with_evidence(super::DoctorEvidence::Simulation);
		let catalog = DoctorCheck::new(DoctorComponent::PluginReadiness, DoctorStatus::Ready)
			.with_evidence(super::DoctorEvidence::CodexPlugins {
				installed: 4,
				enabled: 3,
				partial: false,
				egm: super::EgmStatus::Enabled,
			});

		for (check, source) in [(sample, "simulation"), (catalog, "codex_plugins")] {
			let encoded = serde_json::to_value(check).unwrap();

			assert_eq!(encoded["evidence"]["source"], source);
			assert_eq!(serde_json::from_value::<DoctorCheck>(encoded).unwrap(), check);
		}
	}

	#[test]
	fn report_roundtrips_and_rejects_duplicate_components() {
		let report = DoctorReport::new(
			ServerId::new("018f0f9e-7b6e-4a31-8f4c-1d2e3f405162").unwrap(),
			CURRENT_VERSION,
			vec![
				DoctorCheck::new(DoctorComponent::ProductStore, DoctorStatus::Ready),
				DoctorCheck::new(
					DoctorComponent::SharedCodexHome,
					DoctorStatus::Unavailable(DoctorIssue::UnsafeHostPath),
				),
			],
		)
		.unwrap();
		let encoded = serde_json::to_string(&report).unwrap();

		assert!(encoded.contains("unsafe_host_path"));
		assert_eq!(serde_json::from_str::<DoctorReport>(&encoded).unwrap(), report);

		let observed =
			report.clone().with_native_process(super::NativeProcessDiagnostics::Available {
				process_id: 42,
				resident_memory_bytes: Some(1_024),
				physical_footprint_bytes: None,
			});
		let encoded = serde_json::to_string(&observed).unwrap();

		assert_eq!(serde_json::from_str::<DoctorReport>(&encoded).unwrap(), observed);

		let duplicate = DoctorReport::new(
			ServerId::new("server").unwrap(),
			CURRENT_VERSION,
			vec![
				DoctorCheck::new(DoctorComponent::Protocol, DoctorStatus::Ready),
				DoctorCheck::new(DoctorComponent::Protocol, DoctorStatus::Ready),
			],
		);

		assert_eq!(duplicate.unwrap_err(), DoctorContractError::DuplicateComponent);

		let mut raw = serde_json::to_value(&report).unwrap();
		let checks = raw["checks"].as_array_mut().unwrap();

		checks.push(checks[0].clone());

		assert!(serde_json::from_value::<DoctorReport>(raw).is_err());
	}

	#[test]
	fn oversized_report_is_rejected_on_construction_and_decode() {
		let checks = (0..=MAX_DOCTOR_CHECKS)
			.map(|_| DoctorCheck::new(DoctorComponent::Protocol, DoctorStatus::Ready))
			.collect();

		assert_eq!(
			DoctorReport::new(ServerId::new("server").unwrap(), CURRENT_VERSION, checks),
			Err(DoctorContractError::TooManyChecks)
		);

		let raw = serde_json::json!({
			"server_id": "server",
			"version": CURRENT_VERSION,
			"checks": (0..=MAX_DOCTOR_CHECKS).map(|_| serde_json::json!({
				"component": { "kind": "protocol" },
				"status": { "state": "ready" }
			})).collect::<Vec<_>>()
		});

		assert!(serde_json::from_value::<DoctorReport>(raw).is_err());
	}

	#[test]
	fn current_component_set_is_exact_and_order_independent() {
		let server = || ServerId::new("server").unwrap();
		let checks = || {
			DoctorComponent::ALL
				.into_iter()
				.map(|component| DoctorCheck::new(component, DoctorStatus::Ready))
				.collect::<Vec<_>>()
		};

		for incomplete in [Vec::new(), vec![checks()[0]], checks()[1..].to_vec()] {
			let report = DoctorReport::new(server(), CURRENT_VERSION, incomplete).unwrap();

			assert!(!report.has_current_component_set());
		}

		let mut arbitrary_order = checks();

		arbitrary_order.reverse();

		let report = DoctorReport::new(server(), CURRENT_VERSION, arbitrary_order).unwrap();

		assert!(report.has_current_component_set());
	}

	#[test]
	fn disconnected_version_server_auth_plugin_database_and_integrity_states_are_typed() {
		for issue in [
			DoctorIssue::ProtocolDisconnected,
			DoctorIssue::ProtocolVersionMismatch,
			DoctorIssue::ServerIdentityMismatch,
			DoctorIssue::Authentication,
			DoctorIssue::Plugin,
			DoctorIssue::DatabaseUnreachable,
			DoctorIssue::UnsafeDatabaseAuthority,
			DoctorIssue::Integrity,
		] {
			let encoded = serde_json::to_string(&DoctorStatus::Unavailable(issue)).unwrap();

			assert_eq!(
				serde_json::from_str::<DoctorStatus>(&encoded).unwrap(),
				DoctorStatus::Unavailable(issue)
			);
		}
	}
}
