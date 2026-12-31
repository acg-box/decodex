//! Private homes for Codex sign-in and transport for account-owned token refresh.

mod system_proxy;
pub use system_proxy::{RefreshTransport, RefreshTransportError};

use std::{
	env,
	fs::{self, DirBuilder, Metadata, OpenOptions},
	io::{ErrorKind, Write as _},
	os::unix::fs::{DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _},
	path::{Path, PathBuf},
};

/// OAuth authority used for account-owned refresh grants.
pub const OAUTH_CLIENT_ID: &str = "app_EMoamEEZ73f0CkXaXp7hrann";

const OAUTH_ORIGINATOR: &str = "codex_cli_rs";
const LOGIN_ROOT_PREFIX: &str = "decodex-account-login-";
const LOGIN_HOME_PREFIX: &str = "session-";
const MAX_STALE_LOGIN_HOMES: usize = 32;

/// The private login directory or credential file could not be verified.
#[derive(Debug, Eq, PartialEq)]
pub struct LoginHomeError;

/// Exact owner-private temporary home for one daemon login session.
pub struct LoginHome {
	path: PathBuf,
	device: u64,
	inode: u64,
	cleaned: bool,
}
impl LoginHome {
	/// Create a fresh HOME with a private file-backed Codex configuration.
	pub fn create(session_id: &str, system_proxy_fallback: bool) -> Result<Self, LoginHomeError> {
		Self::create_under(&login_root_path()?, session_id, system_proxy_fallback)
	}

	fn create_under(
		root: &Path,
		session_id: &str,
		system_proxy_fallback: bool,
	) -> Result<Self, LoginHomeError> {
		if !is_canonical_uuid(session_id) {
			return Err(LoginHomeError);
		}

		let path = root.join(format!("{LOGIN_HOME_PREFIX}{session_id}"));

		DirBuilder::new().mode(0o700).create(&path).map_err(|_| LoginHomeError)?;

		let metadata = match private_directory_metadata(&path) {
			Ok(metadata) => metadata,
			Err(error) => {
				let _ = fs::remove_dir(&path);

				return Err(error);
			},
		};
		let home = Self { path, device: metadata.dev(), inode: metadata.ino(), cleaned: false };
		let codex_home = home.codex_home();

		DirBuilder::new().mode(0o700).create(&codex_home).map_err(|_| LoginHomeError)?;

		let mut config = OpenOptions::new()
			.create_new(true)
			.write(true)
			.mode(0o600)
			.open(codex_home.join("config.toml"))
			.map_err(|_| LoginHomeError)?;

		writeln!(
			config,
			"cli_auth_credentials_store = \"file\"\n[features]\nsystem_proxy_fallback = {system_proxy_fallback}"
		)
		.map_err(|_| LoginHomeError)?;

		Ok(home)
	}

	/// Isolated HOME and working directory. The child inherits no CODEX_HOME.
	pub fn path(&self) -> &Path {
		&self.path
	}

	/// Only this Codex home can complete initialization for this session.
	pub fn codex_home(&self) -> PathBuf {
		self.path.join(".codex")
	}

	/// Verify ownership again before resuming the native process and importing its output.
	fn verify(&self) -> Result<(), LoginHomeError> {
		let metadata = private_directory_metadata(&self.path)?;

		if self.cleaned || metadata.dev() != self.device || metadata.ino() != self.inode {
			return Err(LoginHomeError);
		}

		private_directory_metadata(&self.codex_home())?;

		Ok(())
	}

	/// A fresh login never has a pre-existing credential, including a broken symlink.
	pub fn verify_fresh(&self) -> Result<(), LoginHomeError> {
		self.verify()?;

		match fs::symlink_metadata(self.codex_home().join("auth.json")) {
			Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
			Ok(_) | Err(_) => Err(LoginHomeError),
		}
	}

	/// Resolve only the native auth file after the login process has exited.
	pub fn credential_path(&self) -> Result<PathBuf, LoginHomeError> {
		self.verify()?;

		let expected = self.codex_home().join("auth.json");
		let metadata = fs::symlink_metadata(&expected).map_err(|_| LoginHomeError)?;

		if !metadata.is_file()
			|| metadata.nlink() != 1
			|| metadata.uid() != effective_uid()
			|| metadata.mode() & 0o077 != 0
			|| fs::canonicalize(&expected).map_err(|_| LoginHomeError)? != expected
		{
			return Err(LoginHomeError);
		}

		Ok(expected)
	}

	/// Remove this exact inode-owned home and prove its absence.
	pub fn cleanup(&mut self) -> Result<(), LoginHomeError> {
		if self.cleaned {
			return Ok(());
		}

		let metadata = match fs::symlink_metadata(&self.path) {
			Ok(metadata) => metadata,
			Err(error) if error.kind() == ErrorKind::NotFound => {
				self.cleaned = true;

				return Ok(());
			},
			Err(_) => return Err(LoginHomeError),
		};

		if !metadata.file_type().is_dir()
			|| metadata.uid() != effective_uid()
			|| metadata.dev() != self.device
			|| metadata.ino() != self.inode
		{
			return Err(LoginHomeError);
		}

		fs::remove_dir_all(&self.path).map_err(|_| LoginHomeError)?;

		match fs::symlink_metadata(&self.path) {
			Err(error) if error.kind() == ErrorKind::NotFound => {
				self.cleaned = true;

				Ok(())
			},
			Ok(_) | Err(_) => Err(LoginHomeError),
		}
	}
}

impl Drop for LoginHome {
	fn drop(&mut self) {
		let _ = self.cleanup();
	}
}

/// Remove only bounded, exact daemon-owned stale login homes after singleton acquisition.
pub fn cleanup_stale_login_homes() -> Result<(), LoginHomeError> {
	let root = login_root_path()?;

	cleanup_stale_login_homes_in(&root)
}

fn cleanup_stale_login_homes_in(root: &Path) -> Result<(), LoginHomeError> {
	let entries = fs::read_dir(root).map_err(|_| LoginHomeError)?;

	for (index, entry) in entries.enumerate() {
		if index >= MAX_STALE_LOGIN_HOMES {
			return Err(LoginHomeError);
		}

		let entry = entry.map_err(|_| LoginHomeError)?;
		let name = entry.file_name();
		let name = name.to_str().ok_or(LoginHomeError)?;
		let session_id = name.strip_prefix(LOGIN_HOME_PREFIX).ok_or(LoginHomeError)?;

		if !is_canonical_uuid(session_id) || entry.path() != root.join(name) {
			return Err(LoginHomeError);
		}

		let metadata = private_directory_metadata(&entry.path())?;

		if metadata.mode() & 0o777 != 0o700 {
			return Err(LoginHomeError);
		}

		fs::remove_dir_all(entry.path()).map_err(|_| LoginHomeError)?;

		if fs::symlink_metadata(root.join(name)).is_ok() {
			return Err(LoginHomeError);
		}
	}

	Ok(())
}

fn login_root_path() -> Result<PathBuf, LoginHomeError> {
	let base = fs::canonicalize(env::temp_dir()).map_err(|_| LoginHomeError)?;
	let root = base.join(format!("{LOGIN_ROOT_PREFIX}{}", effective_uid()));

	match DirBuilder::new().mode(0o700).create(&root) {
		Ok(()) => {},
		Err(error) if error.kind() == ErrorKind::AlreadyExists => {},
		Err(_) => return Err(LoginHomeError),
	}

	let metadata = private_directory_metadata(&root)?;

	if metadata.mode() & 0o777 != 0o700 {
		return Err(LoginHomeError);
	}

	Ok(root)
}

fn private_directory_metadata(path: &Path) -> Result<Metadata, LoginHomeError> {
	let metadata = fs::symlink_metadata(path).map_err(|_| LoginHomeError)?;

	if !metadata.file_type().is_dir()
		|| metadata.uid() != effective_uid()
		|| metadata.mode() & 0o077 != 0
	{
		return Err(LoginHomeError);
	}

	Ok(metadata)
}

fn effective_uid() -> u32 {
	// SAFETY: `geteuid` has no preconditions and returns the current effective user ID.
	unsafe { libc::geteuid() }
}

fn is_canonical_uuid(value: &str) -> bool {
	value.len() == 36
		&& value.bytes().enumerate().all(|(index, byte)| match index {
			8 | 13 | 18 | 23 => byte == b'-',
			_ => byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'),
		})
}

#[cfg(test)]
mod tests {
	use std::{
		fs, mem,
		os::unix::fs::{MetadataExt as _, PermissionsExt as _},
	};

	use crate::{LoginHome, LoginHomeError};

	#[test]
	fn native_file_store_and_proxy_policy_are_local_to_the_session() {
		let root = tempfile::tempdir().expect("temporary owner root");
		let root = root.path().canonicalize().unwrap();

		for fallback in [false, true] {
			let home =
				LoginHome::create_under(&root, "048f0f9e-7b6e-4a31-8f4c-1d2e3f405166", fallback)
					.unwrap();
			let config = home.codex_home().join("config.toml");

			assert_eq!(fs::metadata(&config).unwrap().mode() & 0o777, 0o600);
			assert_eq!(
				fs::read_to_string(config).unwrap(),
				format!(
					"cli_auth_credentials_store = \"file\"\n[features]\nsystem_proxy_fallback = {fallback}\n"
				)
			);
			assert!(home.credential_path().is_err());
			assert!(home.verify_fresh().is_ok());

			let auth = home.codex_home().join("auth.json");

			fs::write(&auth, b"{}").unwrap();

			assert!(home.verify_fresh().is_err());

			fs::set_permissions(&auth, fs::Permissions::from_mode(0o600)).unwrap();

			assert_eq!(home.credential_path().unwrap(), auth);

			fs::set_permissions(&auth, fs::Permissions::from_mode(0o644)).unwrap();

			assert!(home.credential_path().is_err());

			fs::set_permissions(&auth, fs::Permissions::from_mode(0o600)).unwrap();

			let other = home.path().join("auth.json");

			fs::hard_link(&auth, &other).unwrap();

			assert!(home.credential_path().is_err());

			fs::remove_file(&auth).unwrap();
			std::os::unix::fs::symlink(&other, &auth).unwrap();

			assert!(home.credential_path().is_err());

			fs::remove_file(other).unwrap();

			assert!(home.verify_fresh().is_err());
		}
	}

	#[test]
	fn login_home_is_private_and_removed_on_drop() {
		let root = tempfile::tempdir().expect("temporary owner root");
		let session_id = "018f0f9e-7b6e-4a31-8f4c-1d2e3f405162";
		let home =
			LoginHome::create_under(root.path(), session_id, true).expect("private login home");
		let path = home.path().to_owned();
		let metadata = fs::metadata(&path).expect("login home metadata");

		assert_eq!(metadata.permissions().mode() & 0o777, 0o700);

		drop(home);

		assert!(!path.exists());
	}

	#[test]
	fn login_home_cleanup_rejects_identity_drift() {
		let root = tempfile::tempdir().expect("temporary owner root");
		let session_id = "028f0f9e-7b6e-4a31-8f4c-1d2e3f405163";
		let mut home =
			LoginHome::create_under(root.path(), session_id, true).expect("private login home");
		let path = home.path().to_owned();
		let moved = path.with_extension("moved");

		fs::rename(&path, &moved).expect("move original home");
		fs::create_dir(&path).expect("replacement home");

		assert!(home.verify().is_err());
		assert!(matches!(home.cleanup(), Err(LoginHomeError)));
		assert!(path.exists());

		fs::remove_dir(&path).expect("remove replacement");
		fs::rename(&moved, &path).expect("restore original");

		home.cleanup().expect("cleanup restored home");
	}

	#[test]
	fn startup_cleanup_removes_only_exact_bounded_stale_homes() {
		let root = tempfile::tempdir().expect("temporary owner root");
		let session_id = "038f0f9e-7b6e-4a31-8f4c-1d2e3f405164";
		let home =
			LoginHome::create_under(root.path(), session_id, true).expect("private login home");
		let path = home.path().to_owned();

		mem::forget(home);
		crate::cleanup_stale_login_homes_in(root.path()).expect("bounded startup cleanup");

		assert!(!path.exists());
	}

	#[test]
	fn startup_cleanup_refuses_unknown_entries() {
		let root = tempfile::tempdir().expect("temporary owner root");
		let unknown = root.path().join("unowned-entry");

		fs::create_dir(&unknown).expect("unknown entry");

		assert!(matches!(crate::cleanup_stale_login_homes_in(root.path()), Err(LoginHomeError)));
		assert!(unknown.exists());
	}
}
