use std::{
	env,
	fs::{self, Permissions},
	os::unix::fs::PermissionsExt as _,
	path::Path,
	process::Command,
	thread,
	time::{Duration, Instant},
};

use tempfile::TempDir;
use tokio::{net::UnixStream, time};

use crate::startup::{self, INSTALL_CODEX};
use decodex_components::{ComponentStore, RuntimeLock};
use decodex_core::{DecodexClientConfig, DecodexRoot};
use decodex_protocol::{ClientProfile, DoctorClient};

#[test]
fn helper_must_be_an_executable_file_in_the_bundle() {
	let temp = TempDir::new().unwrap();
	let contents = temp.path().join("Decodex.app/Contents");
	let executable = contents.join("MacOS/decodex-client");
	let helper = contents.join("Helpers/decodex");

	fs::create_dir_all(contents.join("Helpers")).unwrap();
	fs::write(&helper, "").unwrap();
	fs::set_permissions(&helper, Permissions::from_mode(0o600)).unwrap();

	assert_eq!(startup::bundled_helper(&executable), None);

	fs::set_permissions(&helper, Permissions::from_mode(0o700)).unwrap();

	assert_eq!(startup::bundled_helper(&executable).as_ref(), Some(&helper));
	assert_eq!(startup::bundled_helper(&contents.join("debug/decodex-client")), None);

	fs::rename(&helper, contents.join("other")).unwrap();
	std::os::unix::fs::symlink(contents.join("other"), helper).unwrap();

	assert_eq!(startup::bundled_helper(&executable), None);
}

#[test]
fn explicit_root_does_not_initialize_a_profile_or_select_a_helper() {
	let temp = TempDir::new().unwrap();
	let home = temp.path().canonicalize().unwrap();
	let root = DecodexRoot::from_home(&home).unwrap();
	let helper = home.join("decodex");

	assert!(startup::select_profile(Some(root.as_path()), Some(helper.clone())).is_err());
	assert!(!root.as_path().exists());

	DecodexClientConfig::load_or_initialize_local(&root.paths()).unwrap();

	let (profile, launcher) = startup::select_profile(Some(root.as_path()), Some(helper)).unwrap();

	assert_eq!(profile, ClientProfile::load(root.as_path(), None).unwrap());
	assert_eq!(launcher, None);
}

#[test]
fn missing_codex_offers_setup_without_preparing_a_component() {
	let temp = TempDir::new().unwrap();
	let components = temp.path().join("components");
	let store = ComponentStore::new(components.clone());
	let lock = RuntimeLock::embedded().unwrap();

	assert!(startup::check_codex(&store, &lock).unwrap_err().starts_with(INSTALL_CODEX));
	assert!(!components.exists());
}

#[tokio::test]
#[ignore = "run through scripts/test_client_bundled_daemon_supervision.sh with a freshly built decodex"]
async fn process_keeps_the_same_service_after_client_exit_and_concurrent_starts() {
	let temp = TempDir::new_in("/private/tmp").unwrap();
	let home = temp.path().canonicalize().unwrap();
	let root = DecodexRoot::from_home(&home).unwrap();
	let daemon =
		env::var_os("DECODEX_TEST_SERVICE").expect("the process test sets DECODEX_TEST_SERVICE");
	let path = home.join("bin");

	fs::create_dir(&path).unwrap();
	DecodexClientConfig::load_or_initialize_local(&root.paths()).unwrap();

	let launch = || {
		let mut command = Command::new(&daemon);

		command.env("HOME", &home).env("PATH", &path);

		startup::start_service(command).unwrap();
	};

	thread::scope(|scope| {
		scope.spawn(launch);

		launch();
	});

	let socket = root.paths().local_transport_socket();
	let pid = wait_for_service(root.as_path(), &socket).await;

	assert_eq!(wait_for_service(root.as_path(), &socket).await, pid);
	// SAFETY: the peer PID came from the private fixture socket in this isolated home.
	assert_eq!(unsafe { libc::kill(pid, libc::SIGTERM) }, 0);

	let deadline = Instant::now() + Duration::from_secs(20);

	while socket.exists() {
		assert!(Instant::now() < deadline, "service did not release its endpoint");

		time::sleep(Duration::from_millis(25)).await;
	}
}

async fn wait_for_service(root: &Path, socket: &Path) -> i32 {
	let deadline = Instant::now() + Duration::from_secs(20);

	loop {
		let profile = ClientProfile::load(root, None).unwrap();

		if DoctorClient::new(profile).query().await.is_ok() {
			let stream = UnixStream::connect(socket).await.unwrap();

			return stream.peer_cred().unwrap().pid().unwrap();
		}

		assert!(Instant::now() < deadline, "service did not accept a new client");

		time::sleep(Duration::from_millis(25)).await;
	}
}
