//! One application-owned runtime preparation shared by startup and Settings.

use std::{
	env,
	path::{Path, PathBuf},
	thread::Builder,
};

use gpui::{App, Global};
use tokio::sync::watch::{self, Receiver};

use crate::frame_trace;
use decodex_components::{
	ComponentStore, InstallProgress, InstalledRuntime, NativePlugins, PluginAction, RuntimeLock,
};

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) enum PreparationState {
	#[default]
	Unchecked,
	Preparing(InstallProgress),
	Ready,
	Failed(String),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Action {
	Install,
	Reinstall,
}

pub(crate) enum StartupSetup {
	Checking,
	Install(RequiredComponents),
	Ready,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct Snapshot {
	pub(crate) state: PreparationState,
	pub(crate) action: Option<Action>,
	/// Lets the bundled service open local history while both processes verify the runtime.
	/// Only the verifier can set Ready or authorize a native action.
	pub(crate) managed_directory_present: bool,
	pub(crate) required: Option<RequiredComponents>,
}
impl Snapshot {
	pub(crate) fn workspace_ready(&self) -> bool {
		self.required.as_ref().is_some_and(RequiredComponents::ready)
	}
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct RequiredComponents {
	pub(crate) codex: Option<String>,
	pub(crate) egm: Option<String>,
	pub(crate) archify: Option<String>,
	pub(crate) installing: bool,
	pub(crate) error: Option<String>,
}
impl RequiredComponents {
	pub(crate) fn ready(&self) -> bool {
		self.codex.is_some()
			&& self.egm.is_some()
			&& self.archify.is_some()
			&& !self.installing
			&& self.error.is_none()
	}
}

#[derive(Clone)]
pub(crate) struct RuntimePreparation {
	state: watch::Sender<Snapshot>,
	requirement: Result<(ComponentStore, RuntimeLock), String>,
	startup_gate: bool,
}
impl RuntimePreparation {
	pub(crate) fn new(requirement: Result<(ComponentStore, RuntimeLock), String>) -> Self {
		Self { state: watch::Sender::new(Default::default()), requirement, startup_gate: false }
	}

	/// Inspect the three required components without authorizing any acquisition.
	pub(crate) fn for_startup() -> Self {
		let preparation = Self { startup_gate: true, ..Self::default() };

		preparation.run_required(false);

		preparation
	}

	pub(crate) fn startup_setup(&self) -> StartupSetup {
		if !self.startup_gate {
			return StartupSetup::Ready;
		}

		match self.state.borrow().required.as_ref() {
			None => StartupSetup::Checking,
			Some(required) if required.ready() => StartupSetup::Ready,
			Some(required) => StartupSetup::Install(required.clone()),
		}
	}

	pub(crate) fn workspace_enabled(&self) -> bool {
		!self.startup_gate || self.state.borrow().workspace_ready()
	}

	pub(crate) fn snapshot(&self) -> Snapshot {
		self.state.borrow().clone()
	}

	pub(crate) fn subscribe(&self) -> Receiver<Snapshot> {
		self.state.subscribe()
	}

	pub(crate) fn prepare(&self) {
		self.run(Action::Install);
	}

	pub(crate) fn reinstall(&self) {
		self.run(Action::Reinstall);
	}

	/// This is the only startup entry point that authorizes downloading components.
	pub(crate) fn install_required(&self) {
		if !self.state.send_if_modified(|snapshot| {
			let Some(required) = snapshot.required.as_mut() else { return false };

			if required.installing || required.ready() {
				return false;
			}

			required.installing = true;
			required.error = None;

			true
		}) {
			return;
		}

		self.run_required(true);
	}

	fn run_required(&self, install: bool) {
		let shared = self.clone();
		let spawned = Builder::new().name("decodex-required-setup".into()).spawn(move || {
			let required = match (&shared.requirement, native_codex_home()) {
				(Ok((store, lock)), Ok(home)) => setup_required(store, lock, &home, install),
				(Err(error), _) =>
					RequiredComponents { error: Some(error.clone()), ..Default::default() },
				(_, Err(error)) => RequiredComponents { error: Some(error), ..Default::default() },
			};

			shared.finish_required(required);
		});

		if let Err(error) = spawned {
			self.state.send_modify(|snapshot| {
				let required = snapshot.required.get_or_insert_with(RequiredComponents::default);

				required.installing = false;
				required.error = Some(error.to_string());
			});
		}
	}

	fn finish_required(&self, required: RequiredComponents) {
		self.state.send_modify(|snapshot| {
			if required.codex.is_some() {
				snapshot.state = PreparationState::Ready;
				snapshot.action = Some(Action::Reinstall);
				snapshot.managed_directory_present = true;
			}

			snapshot.required = Some(required);
		});
	}

	fn run(&self, action: Action) {
		let requirement = self.requirement.clone();
		let shared = self.state.clone();

		self.start(action, move |progress| {
			let prepared = requirement.and_then(|(store, lock)| {
				let paths = store.paths(&lock)?;

				Ok((store, lock, paths))
			});
			let (store, lock, paths) = match prepared {
				Ok(prepared) => prepared,
				Err(error) => {
					shared.send_modify(|snap| snap.action = None);

					return Err(error);
				},
			};
			let root_metadata = paths.root.symlink_metadata().ok();

			shared.send_modify(|snap| {
				snap.managed_directory_present = root_metadata.as_ref().is_some_and(|m| m.is_dir());

				snap.action = Some(if action == Action::Reinstall || root_metadata.is_some() {
					Action::Reinstall
				} else {
					Action::Install
				})
			});

			match action {
				Action::Install => store.ensure(&lock, progress),
				Action::Reinstall => store.reinstall(&lock, progress),
			}
			.map(|_| ())
		});
	}

	fn start(
		&self,
		action: Action,
		prepare: impl FnOnce(&mut dyn FnMut(InstallProgress)) -> Result<(), String> + Send + 'static,
	) {
		if !self.state.send_if_modified(|snapshot| {
			if matches!(snapshot.state, PreparationState::Preparing(_)) {
				return false;
			}

			snapshot.state = PreparationState::Preparing(InstallProgress::Waiting);
			snapshot.action = Some(action);
			snapshot.managed_directory_present = false;

			true
		}) {
			return;
		}

		let shared = self.clone();
		let spawned = Builder::new().name("decodex-runtime-setup".into()).spawn(move || {
			let result = prepare(&mut |progress| {
				shared
					.state
					.send_modify(|snapshot| snapshot.state = PreparationState::Preparing(progress));
			});

			shared.finish(result);
		});

		if let Err(error) = spawned {
			self.finish(Err(error.to_string()));
		}
	}

	#[cfg(any(test, feature = "visual-capture"))]
	pub(crate) fn fixture(state: PreparationState) -> Self {
		let value = Self {
			state: tokio::sync::watch::Sender::new(Default::default()),
			requirement: Err("No runtime is available in this UI fixture.".into()),
			startup_gate: false,
		};

		value.state.send_replace(Snapshot {
			action: match state {
				PreparationState::Ready => Some(Action::Reinstall),
				PreparationState::Preparing(_) | PreparationState::Failed(_) =>
					Some(Action::Install),
				PreparationState::Unchecked => None,
			},
			managed_directory_present: false,
			required: None,
			state,
		});

		value
	}

	#[cfg(test)]
	pub(crate) fn fixture_checking_required() -> Self {
		Self { startup_gate: true, ..Self::fixture(PreparationState::Unchecked) }
	}

	#[cfg(test)]
	pub(crate) fn finish_required_fixture(&self, required: RequiredComponents) {
		self.finish_required(required);
	}

	#[cfg(test)]
	pub(crate) fn finish_fixture(&self, result: Result<(), String>) {
		self.finish(result);
	}

	fn finish(&self, result: Result<(), String>) {
		frame_trace::startup_milestone(if result.is_ok() {
			"runtime-preparation-ready"
		} else {
			"runtime-preparation-failed"
		});

		self.state.send_modify(|state| {
			state.state = match result {
				Ok(()) => {
					state.action = Some(Action::Reinstall);

					PreparationState::Ready
				},
				Err(error) => PreparationState::Failed(error),
			};
		});
	}
}

impl Default for RuntimePreparation {
	fn default() -> Self {
		Self::new(RuntimeLock::embedded().and_then(|lock| Ok((ComponentStore::for_user()?, lock))))
	}
}

struct PreparationGlobal(RuntimePreparation);
impl Global for PreparationGlobal {}

pub(crate) fn initialize(cx: &mut App, preparation: RuntimePreparation) {
	cx.set_global(PreparationGlobal(preparation));
}

pub(crate) fn shared(cx: &mut App) -> RuntimePreparation {
	if !cx.has_global::<PreparationGlobal>() {
		initialize(cx, RuntimePreparation::default());
	}

	cx.global::<PreparationGlobal>().0.clone()
}

fn native_codex_home() -> Result<PathBuf, String> {
	env::var_os("HOME")
		.filter(|home| !home.is_empty())
		.map(|home| PathBuf::from(home).join(".codex"))
		.ok_or_else(|| "Home is unavailable.".into())
}

fn setup_required(
	store: &ComponentStore,
	lock: &RuntimeLock,
	home: &Path,
	install: bool,
) -> RequiredComponents {
	let mut required = RequiredComponents::default();
	let mut errors = Vec::new();

	match resolve_required_runtime(store, lock, install) {
		Ok(Some(runtime)) => {
			required.codex = Some(lock.version.clone());

			if install || home.is_dir() {
				let native = NativePlugins::new(runtime.executable, home.into());

				match ensure_egm(&native, install) {
					Ok(version) => required.egm = version,
					Err(error) => errors.push(format!("EGM setup failed. {error}")),
				}
			}
		},
		Ok(None) => {},
		Err(error) => errors.push(format!("Codex App Server setup failed. {error}")),
	}
	match decodex_components::archify_installation(home) {
		None if install => match decodex_components::install_archify(home) {
			Ok(version) => required.archify = Some(version),
			Err(error) => errors.push(format!("Archify setup failed. {error}")),
		},
		version => required.archify = version,
	}

	required.error = (!errors.is_empty()).then(|| errors.join("\n"));

	required
}

fn resolve_required_runtime(
	store: &ComponentStore,
	lock: &RuntimeLock,
	install: bool,
) -> Result<Option<InstalledRuntime>, String> {
	match store.installed(lock) {
		Ok(None) if install => store.ensure(lock, |_| {}).map(Some),
		Err(_) if install => store.reinstall(lock, |_| {}).map(Some),
		result => result,
	}
}

fn ensure_egm(native: &NativePlugins, install: bool) -> Result<Option<String>, String> {
	let component = decodex_components::egm_component();
	let current = native.apply(&component, PluginAction::Refresh)?;
	let enabled = current.filter(|plugin| plugin.enabled);
	let installed = if enabled.is_none() && install {
		native.apply(&component, PluginAction::Reinstall)?
	} else {
		enabled
	};

	Ok(installed.map(|plugin| plugin.version))
}

#[cfg(test)]
mod tests {
	use std::{
		env, fs,
		sync::{
			Arc,
			atomic::{AtomicUsize, Ordering},
			mpsc,
		},
		thread,
		time::Duration,
	};

	use crate::component_runtime::{
		self, Action, PreparationState, RequiredComponents, RuntimePreparation,
	};
	use decodex_components::{ComponentStore, RuntimeLock};

	#[test]
	fn startup_inspection_never_prepares_missing_components() {
		let temporary = tempfile::tempdir().expect("isolated profile");
		let root = temporary.path().join("components");
		let home = temporary.path().join(".codex");
		let store = ComponentStore::new(root.clone());
		let lock = RuntimeLock::embedded().expect("runtime pin");
		let required = component_runtime::setup_required(&store, &lock, &home, false);

		assert_eq!(required, RequiredComponents::default());
		assert!(!root.exists());
		assert!(!home.exists());
	}

	#[test]
	#[ignore = "requires the qualified native artifact directory in DECODEX_TEST_COMPONENT_ARTIFACT"]
	fn first_install_prepares_an_empty_isolated_store_from_the_qualified_artifact() {
		let artifact = std::path::PathBuf::from(
			env::var_os("DECODEX_TEST_COMPONENT_ARTIFACT").expect("qualified artifact directory"),
		);
		let temporary = tempfile::tempdir().expect("isolated component root");
		let store = ComponentStore::new(temporary.path().join("components"));
		let lock = RuntimeLock::embedded().expect("runtime pin");
		let resolved =
			RuntimeLock::read(&artifact.join("artifact.json")).expect("qualified receipt");
		let platform = lock.target().expect("supported platform").0;
		let directory = temporary
			.path()
			.join("components/artifacts")
			.join(platform)
			.join(&lock.upstream_commit);

		fs::create_dir_all(&directory).expect("private artifact cache");
		fs::copy(artifact.join("artifact.json"), directory.join("artifact.json")).expect("receipt");

		let digest = &resolved.targets[platform].sha256;

		fs::copy(
			artifact.join(format!("{digest}.tar.gz")),
			directory.join(format!("{digest}.tar.gz")),
		)
		.expect("qualified archive");

		assert!(store.installed(&lock).expect("empty store").is_none());

		let preparation = RuntimePreparation {
			state: tokio::sync::watch::Sender::new(Default::default()),
			requirement: Ok((store.clone(), lock.clone())),
			startup_gate: false,
		};

		preparation.prepare();

		let deadline = std::time::Instant::now() + Duration::from_secs(120);

		loop {
			match preparation.snapshot().state {
				PreparationState::Ready => break,
				PreparationState::Failed(error) => panic!("first install failed: {error}"),
				_ => {
					assert!(std::time::Instant::now() < deadline, "first install completes");

					thread::sleep(Duration::from_millis(20));
				},
			}
		}

		assert!(store.installed(&lock).expect("verified installation").is_some());

		let installed = store.paths(&lock).expect("installed paths");
		let marker = installed.root.join("previous-installation");
		let user_file = temporary.path().join("saved-conversation");

		fs::write(&marker, "old package").expect("installation marker");
		fs::write(&user_file, "keep").expect("user data");

		store.reinstall(&lock, |_| {}).expect("explicit reinstall of a healthy runtime");

		assert!(!marker.exists(), "Reinstall must replace the package even when it is valid");

		fs::write(&installed.executable, "damaged").expect("damaged private runtime");

		assert!(
			component_runtime::resolve_required_runtime(&store, &lock, false).is_err(),
			"startup must not silently repair a runtime"
		);
		assert_eq!(fs::read(&installed.executable).unwrap(), b"damaged");
		assert!(
			component_runtime::resolve_required_runtime(&store, &lock, true)
				.expect("explicit repair")
				.is_some()
		);
		assert!(store.installed(&lock).expect("repaired installation").is_some());

		fs::write(directory.join(format!("{digest}.tar.gz")), "incomplete").unwrap();

		assert!(store.reinstall(&lock, |_| {}).is_err());
		assert!(
			store
				.installed(&lock)
				.expect("failed replacement preserves the installation")
				.is_some()
		);
		assert_eq!(fs::read_to_string(user_file).unwrap(), "keep");
	}

	#[test]
	fn preparation_starts_once_and_failed_work_can_be_retried() {
		let preparation = RuntimePreparation::default();
		let count = Arc::new(AtomicUsize::new(0));
		let (entered, started) = mpsc::channel();
		let (release, waiting) = mpsc::channel();
		let calls = Arc::clone(&count);

		preparation.start(Action::Install, move |_| {
			calls.fetch_add(1, Ordering::SeqCst);
			entered.send(()).expect("started");
			waiting.recv().expect("released");

			Err("fixture download failed".into())
		});
		started.recv_timeout(Duration::from_secs(2)).expect("startup begins preparation");
		preparation.start(Action::Reinstall, |_| {
			panic!("another click must not duplicate active preparation")
		});
		release.send(()).expect("release preparation");

		let deadline = std::time::Instant::now() + Duration::from_secs(2);

		while !matches!(preparation.snapshot().state, PreparationState::Failed(_)) {
			assert!(std::time::Instant::now() < deadline);

			thread::yield_now();
		}

		assert_eq!(count.load(Ordering::SeqCst), 1);
		assert_eq!(preparation.snapshot().action, Some(Action::Install));

		let (done, completed) = mpsc::channel();

		preparation.start(Action::Install, move |_| {
			done.send(()).expect("retry");

			Ok(())
		});
		completed.recv_timeout(Duration::from_secs(2)).expect("retry starts");

		let deadline = std::time::Instant::now() + Duration::from_secs(2);

		while preparation.snapshot().state != PreparationState::Ready {
			assert!(std::time::Instant::now() < deadline);

			thread::yield_now();
		}

		assert_eq!(preparation.snapshot().action, Some(Action::Reinstall));
	}
}
