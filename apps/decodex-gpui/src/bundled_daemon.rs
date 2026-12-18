//! On-demand launcher for the independent local service in Decodex.app.
#[cfg(all(test, target_os = "macos"))]
mod tests {
	use std::{
		env, fs,
		os::unix::fs::{MetadataExt as _, PermissionsExt as _},
		path::PathBuf,
		time::{Duration, Instant},
	};

	use tempfile::TempDir;
	use tokio::time;

	use crate::bundled_daemon::{
		BundledService, ClientProfile, LocalServiceLauncher, PreparationState, RuntimePreparation,
		ServiceStartup,
	};
	#[cfg(target_arch = "aarch64")] use decodex_components::{ComponentStore, RuntimeLock};
	use decodex_protocol::DoctorClient;

	struct ProcessFixture {
		_temporary: TempDir,
		daemon: PathBuf,
		home: PathBuf,
		path: PathBuf,
		root: PathBuf,
		socket: PathBuf,
	}
	impl ProcessFixture {
		fn new() -> Self {
			let temporary =
				TempDir::new_in("/private/tmp").expect("create short process test home");
			let home = temporary.path().canonicalize().expect("canonicalize process test home");
			let root = home.join(".decodex");
			let path = home.join("bin");
			let server = root.join("server");

			fs::create_dir(&root).expect("create isolated Decodex root");
			fs::create_dir(&path).expect("create isolated executable path");
			fs::create_dir(&server).expect("create isolated server root");
			fs::set_permissions(&root, fs::Permissions::from_mode(0o700))
				.expect("scope isolated Decodex root");
			fs::set_permissions(&path, fs::Permissions::from_mode(0o700))
				.expect("scope isolated executable path");
			fs::set_permissions(&server, fs::Permissions::from_mode(0o700))
				.expect("scope isolated server root");

			let config = root.join("config.toml");

			fs::write(
				&config,
				format!(
					r#"version = 1
active_profile = "local"

[profiles.local]
kind = "local"
policy = "same_uid"
service_owner_uid = {}

[cache]
max_entries = 16
max_bytes = 1048576
max_entry_bytes = 65536
"#,
					fs::metadata(&root).expect("read isolated root metadata").uid(),
				),
			)
			.expect("write isolated client/server config");
			fs::set_permissions(&config, fs::Permissions::from_mode(0o600))
				.expect("scope isolated client/server config");

			let daemon = PathBuf::from(
				env::var_os("DECODEX_TEST_SERVICE")
					.expect("repository process test runner sets DECODEX_TEST_SERVICE"),
			);
			let socket = server.join("decodex.sock");

			Self { _temporary: temporary, daemon, home, path, root, socket }
		}

		fn launcher(&self, preparation: RuntimePreparation) -> BundledService {
			let mut launcher =
				BundledService::new(&self.daemon, preparation).expect("real service executable");

			launcher.command.env("HOME", &self.home).env("PATH", &self.path);

			launcher
		}
	}

	#[cfg(target_arch = "aarch64")]
	#[tokio::test]
	async fn published_component_opens_the_service_while_verification_still_owns_readiness() {
		let temporary = TempDir::new().unwrap();
		let store = ComponentStore::new(temporary.path().to_owned());
		let lock = RuntimeLock::parse(include_bytes!(
			"../../../crates/decodex-components/tests/fixtures/official-release.json"
		))
		.unwrap();
		let root = store.paths(&lock).unwrap().root;

		fs::create_dir_all(&root).unwrap();

		// Hold the installation lease before starting the worker. An empty published directory
		// is sufficient to start local reads, but cannot pass the full package verification.
		let lease = fs::File::create(root.parent().unwrap().join("install.lock")).unwrap();

		lease.lock().unwrap();

		let preparation = RuntimePreparation::new(Ok((store, lock)));
		let mut updates = preparation.subscribe();
		let mut launcher =
			BundledService::new(std::path::Path::new("/bin/echo"), preparation.clone()).unwrap();

		assert!(matches!(launcher.start(), ServiceStartup::Preparing { failed: false, .. }));

		tokio::time::timeout(Duration::from_secs(5), async {
			updates.wait_for(|s| s.managed_directory_present).await.unwrap();

			assert!(matches!(preparation.snapshot().state, PreparationState::Preparing(_)));
			assert!(matches!(launcher.start(), ServiceStartup::Connecting));

			launcher.listening().unwrap().notified().await;

			drop(lease);

			updates.wait_for(|s| matches!(s.state, PreparationState::Failed(_))).await.unwrap();

			assert_eq!(
				preparation.snapshot().action,
				Some(crate::component_runtime::Action::Reinstall)
			);
		})
		.await
		.unwrap();
	}

	#[tokio::test]
	#[ignore = "run through scripts/test_gpui_bundled_daemon_supervision.sh with a freshly built decodex"]
	async fn process_keeps_the_same_service_after_client_exit_and_concurrent_starts() {
		let fixture = ProcessFixture::new();
		let preparation = RuntimePreparation::fixture(PreparationState::Preparing(
			decodex_components::InstallProgress::Waiting,
		));
		let mut first = fixture.launcher(preparation.clone());

		assert!(matches!(first.start(), ServiceStartup::Preparing { failed: false, .. }));

		preparation.finish_fixture(Err("Setup failed".into()));

		assert!(matches!(first.start(), ServiceStartup::Preparing { failed: true, .. }));
		assert!(first.waiter.is_none());

		preparation.finish_fixture(Ok(()));

		let mut second = fixture.launcher(preparation);

		first.start();
		second.start();

		time::timeout(Duration::from_secs(20), async {
			tokio::select! {
				() = first.listening().unwrap().notified() => {},
				() = second.listening().unwrap().notified() => {},
			}
		})
		.await
		.expect("the child that acquired the endpoint reports its bind");

		let pid = wait_for_service(&fixture).await;
		let inode = fixture.socket.metadata().unwrap().ino();

		drop(first);
		drop(second);

		assert_eq!(wait_for_service(&fixture).await, pid);
		assert_eq!(fixture.socket.metadata().unwrap().ino(), inode);
		// The peer PID came from the private fixture socket, whose directory we still own.
		assert_eq!(unsafe { libc::kill(pid, libc::SIGTERM) }, 0);

		let deadline = Instant::now() + Duration::from_secs(20);

		while fixture.socket.exists() {
			assert!(Instant::now() < deadline, "service did not release its endpoint");

			time::sleep(Duration::from_millis(25)).await;
		}
	}

	async fn wait_for_service(fixture: &ProcessFixture) -> i32 {
		let deadline = Instant::now() + Duration::from_secs(20);

		loop {
			if let Ok(profile) = ClientProfile::load(&fixture.root, None)
				&& DoctorClient::new(profile).query().await.is_ok()
			{
				let stream = tokio::net::UnixStream::connect(&fixture.socket)
					.await
					.expect("connect to the test service");

				return stream
					.peer_cred()
					.expect("test service credentials")
					.pid()
					.expect("test service process ID");
			}

			assert!(Instant::now() < deadline, "service did not accept a fresh client");

			time::sleep(Duration::from_millis(25)).await;
		}
	}
}

#[cfg(unix)] use std::os::unix::fs::PermissionsExt as _;
use std::{env, path::PathBuf, process::Stdio, sync::Arc};

use tokio::{io::AsyncReadExt as _, process::Command, sync::Notify, task::JoinHandle};

use crate::{
	client_lifecycle::{LocalServiceLauncher, ServiceStartup},
	component_runtime::{PreparationState, RuntimePreparation},
	frame_trace,
};
use decodex_protocol::{ClientFailure, ClientProfile, ProfileKind};

pub(crate) struct BundledService {
	command: Command,
	preparation: RuntimePreparation,
	waiter: Option<(JoinHandle<()>, Arc<Notify>)>,
}
impl BundledService {
	pub(crate) fn load_profile() -> Result<ClientProfile, ClientFailure> {
		#[cfg(target_os = "macos")]
		if Self::bundled_executable().is_some_and(|path| is_executable(&path)) {
			return ClientProfile::load_bundled_default();
		}

		ClientProfile::load_default(None)
	}

	pub(crate) fn for_profile(
		profile: &ClientProfile,
		preparation: RuntimePreparation,
	) -> Option<Self> {
		if !cfg!(target_os = "macos") || profile.kind() != ProfileKind::Local {
			return None;
		}

		Self::new(&Self::bundled_executable()?, preparation)
	}

	fn bundled_executable() -> Option<PathBuf> {
		let executable = env::current_exe().ok()?;
		let macos = executable.parent().filter(|dir| dir.ends_with("MacOS"))?;
		let contents = macos.parent().filter(|dir| dir.ends_with("Contents"))?;

		Some(contents.join("Helpers/decodex"))
	}

	fn new(executable: &std::path::Path, preparation: RuntimePreparation) -> Option<Self> {
		if !is_executable(executable) {
			return None;
		}

		let mut command = Command::new(executable);

		command.arg("serve").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
		#[cfg(unix)]
		command.process_group(0);

		Some(Self { command, preparation, waiter: None })
	}
}

impl LocalServiceLauncher for BundledService {
	fn start(&mut self) -> ServiceStartup {
		if self.waiter.as_ref().is_some_and(|(waiter, _)| !waiter.is_finished()) {
			return ServiceStartup::Connecting;
		}

		let mut updates = self.preparation.subscribe();
		let snapshot = updates.borrow_and_update().clone();

		if !snapshot.managed_directory_present && snapshot.state != PreparationState::Ready {
			if snapshot.state == PreparationState::Unchecked {
				self.preparation.prepare();
			}

			return ServiceStartup::Preparing {
				failed: matches!(snapshot.state, PreparationState::Failed(_)),
				updates,
			};
		}

		// The service arbitrates concurrent starts with its existing endpoint lock.
		// The task reaps our child. Disconnecting or dropping it never signals the service.
		self.waiter = self.command.spawn().ok().map(|mut child| {
			frame_trace::startup_milestone("bundled-service-spawned");

			let bound = Arc::new(Notify::new());
			let notify = bound.clone();
			let waiter = tokio::spawn(async move {
				if let Some(mut status) = child.stdout.take()
					&& status.read_exact(&mut [0]).await.is_ok()
				{
					// This only wakes the next authenticated connection attempt.
					notify.notify_one();
				}

				let _ = child.wait().await;
			});

			(waiter, bound)
		});

		ServiceStartup::Connecting
	}

	fn listening(&self) -> Option<&Notify> {
		self.waiter.as_ref().map(|(_, bound)| bound.as_ref())
	}
}

fn is_executable(path: &std::path::Path) -> bool {
	path.symlink_metadata().is_ok_and(|metadata| {
		#[cfg(unix)]
		{
			if metadata.permissions().mode() & 0o111 == 0 {
				return false;
			}
		}

		metadata.is_file()
	})
}
