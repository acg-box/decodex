//! Connect to the selected local service from the desktop startup worker.

#[cfg(test)] mod tests;

use std::{
	env,
	io::Read as _,
	os::unix::{fs::PermissionsExt as _, process::CommandExt as _},
	path::{Path, PathBuf},
	process::{Command, Stdio},
	sync::mpsc,
	thread,
	time::Duration,
};

use decodex_components::{ComponentStore, RuntimeLock};
use decodex_protocol::{
	ClientProfile, RetainedSession, RetainedSessionFailure, SessionCancellation,
};
use tokio::runtime::Builder;

const PROFILE_ROOT: &str = "DECODEX_CLIENT_PROFILE";
pub(crate) const INSTALL_CODEX: &str = "Install Codex App Server";

/// Show an installation action only for the explicit component setup prompt.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Recovery {
	pub label: &'static str,
	pub install: bool,
}

pub(crate) fn recovery(message: &str) -> Recovery {
	let install = message.starts_with(INSTALL_CODEX);
	Recovery { label: if install { INSTALL_CODEX } else { "Retry" }, install }
}

pub(crate) struct Connection {
	pub profile: ClientProfile,
}

pub(crate) fn connect() -> Result<Connection, String> {
	let root = env::var_os(PROFILE_ROOT).map(PathBuf::from);
	let helper = env::current_exe().ok().as_deref().and_then(bundled_helper);
	let (profile, helper) = select_profile(root.as_deref(), helper)?;
	let config = profile.retained_session_config().map_err(connection_error)?;
	let runtime = Builder::new_current_thread()
		.enable_all()
		.build()
		.map_err(|error| format!("Could not start the local client. {error}"))?;
	let probe = || {
		runtime.block_on(async {
			let session =
				RetainedSession::connect(config.clone(), None, SessionCancellation::new()).await?;

			// The service client opens its own session on its long-lived runtime.
			let _ = session.close().await;

			Ok(())
		})
	};

	match (probe(), helper) {
		(Ok(()), _) => {},
		(Err(RetainedSessionFailure::LocalEndpointUnavailable), Some(executable)) => {
			check_codex(&ComponentStore::for_user()?, &RuntimeLock::embedded()?)?;
			start_service(Command::new(executable))?;

			// Another launch may have acquired the endpoint lock before it published the socket.
			let mut result = probe();
			for delay in [100, 250, 500, 1_000] {
				if result != Err(RetainedSessionFailure::LocalEndpointUnavailable) {
					break;
				}
				thread::sleep(Duration::from_millis(delay));
				result = probe();
			}
			result.map_err(connection_error)?;
		},
		(Err(error), _) => return Err(connection_error(error)),
	}

	Ok(Connection { profile })
}

fn select_profile(
	root: Option<&Path>,
	helper: Option<PathBuf>,
) -> Result<(ClientProfile, Option<PathBuf>), String> {
	// An explicit root is always connect-only, even inside an installed bundle.
	let (profile, helper) = match root {
		Some(root) => (ClientProfile::load(root, None), None),
		None if helper.is_some() => (ClientProfile::load_bundled_default(), helper),
		None => (ClientProfile::load_default(None), None),
	};

	profile
		.map(|profile| (profile, helper))
		.map_err(|error| format!("Could not load the Decodex profile ({error})."))
}

fn bundled_helper(executable: &Path) -> Option<PathBuf> {
	let macos = executable.parent().filter(|dir| dir.ends_with("MacOS"))?;
	let contents = macos.parent().filter(|dir| dir.ends_with("Contents"))?;
	let helper = contents.join("Helpers/decodex");
	let metadata = helper.symlink_metadata().ok()?;

	(metadata.is_file() && metadata.permissions().mode() & 0o111 != 0).then_some(helper)
}

fn connection_error(error: RetainedSessionFailure) -> String {
	match error {
		RetainedSessionFailure::ServiceVersionMismatch =>
			"The local service uses a different version. Restart the service and try again.".into(),
		RetainedSessionFailure::LocalEndpointUnavailable =>
			"Decodex could not reach the local service. Check the service and try again.".into(),
		_ => format!("Could not connect to the Decodex service ({error})."),
	}
}

fn check_codex(store: &ComponentStore, lock: &RuntimeLock) -> Result<(), String> {
	match store.installed(lock) {
		Ok(Some(_)) => Ok(()),
		Ok(None) => Err(format!("{INSTALL_CODEX} to start the local service.")),
		Err(error) => Err(format!("{INSTALL_CODEX} again to repair it. {error}")),
	}
}

/// Run only when the user requests installation or repair.
pub(crate) fn install_codex() -> Result<(), String> {
	if env::var_os(PROFILE_ROOT).is_some() {
		return Err("Component installation is disabled for an explicit profile.".into());
	}
	let store = ComponentStore::for_user()?;
	let lock = RuntimeLock::embedded()?;

	match store.installed(&lock) {
		Ok(Some(_)) => Ok(()),
		Ok(None) => store.ensure(&lock, |_| {}).map(|_| ()),
		Err(_) => store.reinstall(&lock, |_| {}).map(|_| ()),
	}
}

fn start_service(mut command: Command) -> Result<(), String> {
	let (notify, bound) = mpsc::channel();

	// The service survives the app. This thread only reaps the child and reports its first
	// stdout write. The authenticated protocol handshake remains the readiness check.
	thread::Builder::new()
		.name("decodex-service".into())
		.spawn(move || {
			let mut child = match command
				.arg("serve")
				.process_group(0)
				.stdin(Stdio::null())
				.stdout(Stdio::piped())
				.stderr(Stdio::null())
				.spawn()
			{
				Ok(child) => child,
				Err(error) => {
					let _ = notify.send(Err(format!("Could not start the local service. {error}")));
					return;
				},
			};
			if let Some(mut status) = child.stdout.take() {
				let _ = status.read_exact(&mut [0]);
			}
			let _ = notify.send(Ok(()));
			let _ = child.wait();
		})
		.map_err(|error| format!("Could not start the service launcher. {error}"))?;

	bound
		.recv_timeout(Duration::from_secs(15))
		.map_err(|_| "The local service did not start in time. Try again.")?
}
