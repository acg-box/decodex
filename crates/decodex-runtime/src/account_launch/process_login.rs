//! A fresh native login runs without a selected account, vault projection or shared home.

use std::time::Duration;

use tokio::sync::mpsc::Receiver;

#[cfg(target_os = "macos")]
use crate::account_launch::process::{
	self, ExactBuildLaunchCapability, ManagedChild, ProcessGuard, macos_attested_spawn,
};
use crate::account_launch::process::{
	AttestedAppServerProfile, ProcessGroupOwner, SupervisionError,
};
use decodex_account_login::LoginHome;
use decodex_codex::app_server_client::{AppServerClient, ServerEvent};

pub(crate) struct LoginProcess {
	pub(crate) client: AppServerClient,
	pub(crate) events: Receiver<ServerEvent>,
	owner: ProcessGroupOwner,
}
impl LoginProcess {
	/// Confirm that Codex can no longer change the login file before AccountService reads it.
	pub(crate) fn shutdown(mut self) -> Result<(), SupervisionError> {
		self.client.close();

		self.owner.shutdown(Duration::from_secs(2)).map(|_| ())
	}
}

impl AttestedAppServerProfile {
	#[cfg(target_os = "macos")]
	pub(crate) fn spawn_login(&self, home: &LoginHome) -> Result<LoginProcess, SupervisionError> {
		let schema = self.generated.contract();

		if ExactBuildLaunchCapability::attest_profile(&self.command)? != self.capability
			|| !schema.advertises_request("account/login/start")
			|| !schema.advertises_request("account/login/cancel")
			|| !schema.advertises_request("config/read")
			|| !schema.advertises_notification("account/login/completed")
		{
			return Err(SupervisionError::LaunchCapabilityUnavailable);
		}

		let identity = self
			.command
			.attested_code_identity
			.as_ref()
			.ok_or(SupervisionError::LaunchCapabilityUnavailable)?;
		let guard = ProcessGuard::prepare(None)?;

		home.verify_fresh().map_err(|_| SupervisionError::InvalidBinding)?;

		// This launch supplies only HOME, the fixed system PATH and the private-stdio flag.
		// With no CODEX_HOME override Codex resolves HOME/.codex. Check its answer at initialize.
		let suspended = macos_attested_spawn::spawn_private_stdio_suspended(
			identity,
			&self.command.app_server_args,
			home.path(),
			home.path(),
			None,
		)
		.map_err(|_| SupervisionError::SpawnFailed)?;

		process::verify_canonical_executable_identity(&self.command)?;

		home.verify_fresh().map_err(|_| SupervisionError::InvalidBinding)?;

		let spawned =
			suspended.attest_and_resume(identity).map_err(|_| SupervisionError::SpawnFailed)?;
		let owner = ProcessGroupOwner::new(ManagedChild::Attested(spawned.child), guard);
		// Darwin kqueue can miss large writes to these unlinked FIFOs. A blocking reader is
		// bounded to this single session and the process owner closes the peer on every exit.
		let (client, events) = AppServerClient::from_io(
			tokio::fs::File::from_std(spawned.stdout),
			tokio::fs::File::from_std(spawned.stdin),
		);

		Ok(LoginProcess { client, events, owner })
	}

	#[cfg(not(target_os = "macos"))]
	pub(crate) fn spawn_login(&self, _home: &LoginHome) -> Result<LoginProcess, SupervisionError> {
		Err(SupervisionError::LaunchCapabilityUnavailable)
	}
}
