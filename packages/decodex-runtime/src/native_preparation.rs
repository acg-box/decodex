//! One daemon-owned native preflight, independent of account HTTP observations.
#[cfg(unix)] use std::os::unix::fs::MetadataExt as _;
use std::{
	future::Future,
	path::{Path, PathBuf},
	sync::{Arc, Mutex, PoisonError},
	time::Duration,
};

use tokio::{
	sync::watch::{self, Receiver, Sender},
	task,
};

use crate::{
	account_launch::AttestedAppServerProfile, account_service::AccountService, startup_trace::Phase,
};
#[cfg(target_os = "macos")] use decodex_components::{ComponentStore, RuntimeLock};

#[derive(Clone)]
pub(crate) enum PreparationState {
	Pending,
	Ready(Arc<AttestedAppServerProfile>),
	Unavailable(Option<Arc<Publication>>),
}

/// Shared immutable evidence after the owned preparation task completes.
#[derive(Clone)]
pub(crate) struct NativePreparation(Arc<Inner>);
impl NativePreparation {
	pub(crate) fn pending(root: PathBuf, accounts: Arc<AccountService>) -> Self {
		Self(Arc::new(Inner {
			state: watch::channel(PreparationState::Pending).0,
			inputs: Mutex::new(Some(Inputs { root, accounts })),
		}))
	}

	pub(crate) fn state(&self) -> PreparationState {
		self.retry_after_replacement();

		self.0.state.borrow().clone()
	}

	// Reinstall can finish while this daemon continues to serve local history.
	// Wake its existing owner only when a caller needs readiness for a new publication.
	fn retry_after_replacement(&self) {
		if !matches!(*self.0.state.borrow(), PreparationState::Unavailable(Some(_))) {
			return;
		}

		self.0.state.send_if_modified(|state| {
			let PreparationState::Unavailable(Some(publication)) = state else { return false };

			if !publication.replaced() {
				return false;
			}

			*state = PreparationState::Pending;

			true
		});
	}

	pub(crate) async fn profile(&self) -> Option<AttestedAppServerProfile> {
		let mut state = self.0.state.subscribe();

		self.retry_after_replacement();

		let completed =
			state.wait_for(|state| !matches!(state, PreparationState::Pending)).await.ok()?;

		match &*completed {
			PreparationState::Ready(profile) => Some(profile.as_ref().clone()),
			PreparationState::Pending | PreparationState::Unavailable(_) => None,
		}
	}

	pub(crate) async fn daemon_service(self, mut stop: Receiver<bool>) {
		if *stop.borrow() {
			self.0.state.send_replace(PreparationState::Unavailable(None));

			return;
		}

		let inputs = self.0.inputs.lock().unwrap_or_else(PoisonError::into_inner).take();

		if let Some(inputs) = inputs {
			self.prepare_until_stop(stop, || inputs.attest(), published_installation).await;
		} else {
			let _ = stop.wait_for(|stop| *stop).await;
		}
	}

	async fn prepare_until_stop<F>(
		self,
		mut stop: Receiver<bool>,
		mut prepare: impl FnMut() -> F,
		installation: impl Fn() -> Option<Arc<Publication>>,
	) where
		F: Future<Output = Option<AttestedAppServerProfile>>,
	{
		loop {
			let attempted = installation();
			// Drain the bounded preflight even if shutdown starts, so its child and
			// immutable executable snapshot stay under the daemon's ownership.
			let profile = prepare().await;

			if *stop.borrow() {
				self.0.state.send_replace(PreparationState::Unavailable(None));

				return;
			}

			if let Some(profile) = profile {
				self.0.state.send_replace(PreparationState::Ready(Arc::new(profile)));

				let _ = stop.wait_for(|stop| *stop).await;

				return;
			}

			let mut changes = self.0.state.subscribe();

			self.0.state.send_replace(PreparationState::Unavailable(attempted));

			tokio::select! {
				_ = stop.wait_for(|stop| *stop) => {
					self.0.state.send_replace(PreparationState::Unavailable(None));

					return;
				},
				_ = changes.wait_for(|state| matches!(state, PreparationState::Pending)) => {},
			}

			if *stop.borrow() {
				self.0.state.send_replace(PreparationState::Unavailable(None));

				return;
			}
		}
	}
}

impl From<AttestedAppServerProfile> for NativePreparation {
	fn from(profile: AttestedAppServerProfile) -> Self {
		Self(Arc::new(Inner {
			state: watch::channel(PreparationState::Ready(Arc::new(profile))).0,
			inputs: Mutex::new(None),
		}))
	}
}

/// File identities trigger another full attestation after an installer publishes a
/// replacement. They do not participate in validation or grant native access.
pub(crate) struct Publication(Vec<(PathBuf, Option<(u64, u64)>)>);
impl Publication {
	fn capture(paths: Vec<PathBuf>) -> Option<Arc<Self>> {
		(!paths.is_empty()).then(|| {
			Arc::new(Self(
				paths
					.into_iter()
					.map(|path| {
						let id = Self::identity(&path);

						(path, id)
					})
					.collect(),
			))
		})
	}

	fn replaced(&self) -> bool {
		self.0.iter().any(|(path, before)| {
			Self::identity(path).is_some_and(|current| *before != Some(current))
		})
	}

	#[cfg(unix)]
	fn identity(path: &Path) -> Option<(u64, u64)> {
		let entry = path.symlink_metadata().ok()?;

		Some((entry.dev(), entry.ino()))
	}

	#[cfg(not(unix))]
	fn identity(_path: &Path) -> Option<(u64, u64)> {
		None
	}
}

struct Inputs {
	root: PathBuf,
	accounts: Arc<AccountService>,
}
impl Inputs {
	async fn attest(&self) -> Option<AttestedAppServerProfile> {
		let root = self.root.clone();
		let profile = task::spawn_blocking(move || {
			let _phase = Phase::new("executable_attestation");

			AttestedAppServerProfile::attest(root, Duration::from_secs(30)).ok()
		})
		.await
		.ok()
		.flatten()?;

		self.accounts
			.attest_callback_capability(profile.account_callback_attestation())
			.await
			.ok()?
			.then_some(profile)
	}
}

struct Inner {
	state: Sender<PreparationState>,
	inputs: Mutex<Option<Inputs>>,
}

#[cfg(target_os = "macos")]
fn published_installation() -> Option<Arc<Publication>> {
	let store = ComponentStore::for_user().ok()?;

	Publication::capture(store.publication_paths(&RuntimeLock::embedded().ok()?))
}

#[cfg(not(target_os = "macos"))]
fn published_installation() -> Option<Arc<Publication>> {
	None
}

#[cfg(test)]
mod tests {
	#[cfg(unix)] use std::{
		fs,
		sync::atomic::{AtomicUsize, Ordering},
	};
	use std::{
		future,
		sync::{Arc, Mutex},
		task::Poll,
	};

	use tokio::{
		sync::{oneshot, watch},
		task,
	};

	#[cfg(unix)] use crate::native_preparation::Publication;
	use crate::{
		account_launch::process::tests,
		native_preparation::{Inner, NativePreparation, PreparationState},
	};

	fn pending() -> NativePreparation {
		NativePreparation(Arc::new(Inner {
			state: watch::channel(PreparationState::Pending).0,
			inputs: Mutex::new(None),
		}))
	}

	#[tokio::test]
	async fn pending_native_preparation_allows_other_startup_work_and_stays_owned_until_stop() {
		let temp = tempfile::tempdir().unwrap();
		let profile = tests::ordinary_runtime_fixture_profile(temp.path());
		let preparation = pending();
		let changed = preparation.0.state.subscribe();
		let (stop, stopped) = watch::channel(false);
		let (release, receive) = oneshot::channel();
		let owner = preparation.clone();
		let mut preflight = Some(async move {
			receive.await.unwrap();

			Some(profile)
		});
		let task = tokio::spawn(owner.prepare_until_stop(
			stopped,
			move || preflight.take().unwrap(),
			|| None,
		));
		let mut changed = changed;
		let mut native = std::pin::pin!(preparation.profile());

		future::poll_fn(|cx| {
			assert!(native.as_mut().poll(cx).is_pending());

			Poll::Ready(())
		})
		.await;

		// Independent account observation can finish while the native proof is pending.
		let (observation, observed) = oneshot::channel();

		tokio::spawn(async move {
			observation.send(()).unwrap();
		});

		observed.await.unwrap();

		assert!(matches!(preparation.state(), PreparationState::Pending));

		release.send(()).unwrap();
		changed.changed().await.unwrap();

		assert!(native.await.is_some());
		assert!(!task.is_finished(), "a completed preflight must not end the daemon service");

		stop.send_replace(true);
		task.await.unwrap();
	}

	#[tokio::test]
	async fn failed_preparation_releases_waiters_without_admitting_a_native_process() {
		let preparation = pending();
		let changed = preparation.0.state.subscribe();
		let (stop, stopped) = watch::channel(false);
		let task = tokio::spawn(preparation.clone().prepare_until_stop(
			stopped,
			|| async { None },
			|| None,
		));
		let mut changed = changed;

		changed.changed().await.unwrap();

		assert!(preparation.profile().await.is_none());
		assert!(!task.is_finished());

		stop.send_replace(true);
		task.await.unwrap();
	}

	#[cfg(unix)]
	#[tokio::test]
	async fn querying_a_replaced_component_runs_one_full_preflight_before_admission() {
		let temp = tempfile::tempdir().unwrap();
		let installed = temp.path().join("installed");

		fs::create_dir(&installed).unwrap();

		let calls = Arc::new(AtomicUsize::new(0));
		let counter = calls.clone();
		let profile = tests::ordinary_runtime_fixture_profile(temp.path());
		let (release, receive) = oneshot::channel();
		let mut retry = Some(receive);
		let preparation = pending();
		let mut changes = preparation.0.state.subscribe();
		let (stop, stopped) = watch::channel(false);
		let path = installed.clone();
		let task = tokio::spawn(preparation.clone().prepare_until_stop(
			stopped,
			move || {
				let attempt = counter.fetch_add(1, Ordering::SeqCst);
				let profile = profile.clone();
				let wait = (attempt == 1).then(|| retry.take().unwrap());

				async move {
					match wait {
						Some(wait) => {
							wait.await.unwrap();

							Some(profile)
						},
						None => None,
					}
				}
			},
			move || Publication::capture(vec![path.clone()]),
		));

		changes.changed().await.unwrap();

		assert!(preparation.profile().await.is_none());
		assert!(preparation.profile().await.is_none());
		assert_eq!(calls.load(Ordering::SeqCst), 1);

		fs::rename(&installed, temp.path().join("previous")).unwrap();

		assert!(preparation.profile().await.is_none());

		fs::create_dir(&installed).unwrap();

		let mut user_action = std::pin::pin!(preparation.profile());

		future::poll_fn(|cx| {
			assert!(user_action.as_mut().poll(cx).is_pending());

			Poll::Ready(())
		})
		.await;

		assert!(matches!(preparation.state(), PreparationState::Pending));

		release.send(()).unwrap();

		assert!(user_action.await.is_some());
		assert!(preparation.profile().await.is_some());
		assert_eq!(calls.load(Ordering::SeqCst), 2);

		stop.send_replace(true);
		task.await.unwrap();
	}

	#[tokio::test]
	async fn shutdown_drains_preflight_and_never_publishes_it_as_ready() {
		let temp = tempfile::tempdir().unwrap();
		let profile = tests::ordinary_runtime_fixture_profile(temp.path());
		let preparation = pending();
		let (stop, stopped) = watch::channel(false);
		let (release, receive) = oneshot::channel();
		let mut preflight = Some(async move {
			receive.await.unwrap();

			Some(profile)
		});
		let task = tokio::spawn(preparation.clone().prepare_until_stop(
			stopped,
			move || preflight.take().unwrap(),
			|| None,
		));

		stop.send_replace(true);

		task::yield_now().await;

		assert!(!task.is_finished(), "shutdown must retain the unfinished preflight");

		release.send(()).unwrap();
		task.await.unwrap();

		assert!(preparation.profile().await.is_none());
	}
}
