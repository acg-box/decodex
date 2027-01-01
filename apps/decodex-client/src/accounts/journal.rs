//! Durable native-client intent before the service acknowledges a Reset Card request.
//! The native client owns this file and its fcntl lock.
use std::{
	collections::HashSet,
	fs::{self, DirBuilder, File, Metadata, OpenOptions, Permissions},
	io::{Error, ErrorKind, Read, Write as _},
	mem,
	os::{
		fd::AsRawFd,
		unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
	},
	path::{Path, PathBuf},
	process,
	sync::{
		Mutex, OnceLock,
		atomic::{AtomicU64, Ordering},
	},
};

use libc::{
	F_FULLFSYNC, F_SETLK, F_SETLKW, F_UNLCK, F_WRLCK, O_DIRECTORY, O_NOFOLLOW, SEEK_SET, flock,
};
use serde::{Deserialize, Serialize};

use decodex_protocol::{
	ClientProfile, EntityId, EntityRevision, IdempotencyKey, ResetCardDescriptorDto,
};

const SCHEMA: &str = "decodex/reset-card-pending/2";
const LIMIT: usize = 64;
const BYTES: u64 = 64 * 1_024;

static KEYS: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();
static NEXT: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct Attempt {
	target: Target,
	#[serde(rename = "idempotencyKey")]
	key: String,
}
impl Attempt {
	pub fn new(
		profile: &ClientProfile,
		account: &EntityId,
		revision: EntityRevision,
		descriptor: ResetCardDescriptorDto,
		key: &IdempotencyKey,
	) -> Self {
		Self {
			target: Target {
				authority: Authority {
					profile: profile.name().to_owned(),
					server: profile.expected_server_id().as_str().to_owned(),
				},
				account: account.as_str().to_owned(),
				revision: revision.0,
				descriptor: Descriptor {
					granted: descriptor.granted_at_unix_seconds(),
					expires: descriptor.expires_at_unix_seconds(),
				},
			},
			key: key.as_str().to_owned(),
		}
	}

	pub fn belongs_to(&self, profile: &ClientProfile) -> bool {
		self.target.authority.profile == profile.name()
			&& self.target.authority.server == profile.expected_server_id().as_str()
	}

	pub fn account_id(&self) -> &str {
		&self.target.account
	}

	pub fn descriptor(&self) -> ResetCardDescriptorDto {
		let saved = &self.target.descriptor;

		ResetCardDescriptorDto::new(saved.granted, saved.expires)
			.expect("validated journal descriptor")
	}

	pub fn key(&self) -> IdempotencyKey {
		IdempotencyKey::new(self.key.clone()).expect("validated journal key")
	}

	pub fn retire(&self, path: &Path) -> Option<()> {
		let _lock = Lock::acquire(path, true).ok()?;

		remove(path, writable(path)?, self).map(|_| ())
	}

	fn valid(&self) -> bool {
		let t = &self.target;

		!t.authority.profile.is_empty()
			&& t.authority.profile.len() <= 64
			&& t.authority
				.profile
				.bytes()
				.all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
			&& is_canonical_uuid(&t.authority.server)
			&& is_canonical_uuid(&t.account)
			&& is_canonical_uuid(&self.key)
			&& t.revision > 0
			&& t.descriptor.granted >= 0
			&& t.descriptor.expires.is_none_or(|expiry| expiry > t.descriptor.granted)
	}

	fn same_target(&self, other: &Self) -> bool {
		self.target.account == other.target.account
			&& self.target.descriptor == other.target.descriptor
	}
}

pub struct Loaded {
	pub blocked: bool,
	pub attempts: Vec<Attempt>,
}
impl Loaded {
	fn blocked() -> Self {
		Self { blocked: true, attempts: vec![] }
	}
}

pub struct Dispatch {
	_lock: Lock,
	path: PathBuf,
	attempt: Attempt,
}
/// Record a new interactive confirmation under the same lock used by native clients.
impl Dispatch {
	pub fn record(path: &Path, attempt: Attempt) -> Option<Self> {
		let lock = Lock::acquire(path, false).ok()?;
		let current = writable(path)?;

		if current.iter().any(|record| record.key == attempt.key) {
			return None;
		}

		insert(path, current, &attempt)?;

		Some(Self { _lock: lock, path: path.to_owned(), attempt })
	}

	pub fn retire(self) -> Option<()> {
		remove(&self.path, writable(&self.path)?, &self.attempt).map(|_| ())
	}
}

#[derive(Clone, Debug, Eq, Hash, PartialEq, Deserialize, Serialize)]
struct Descriptor {
	#[serde(rename = "grantedAtUnixSeconds")]
	granted: i64,
	#[serde(rename = "expiresAtUnixSeconds", skip_serializing_if = "Option::is_none")]
	expires: Option<i64>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
struct Authority {
	#[serde(rename = "profileName")]
	profile: String,
	#[serde(rename = "serverID")]
	server: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
struct Target {
	authority: Authority,
	#[serde(rename = "accountID")]
	account: String,
	#[serde(rename = "expectedRevision")]
	revision: u64,
	descriptor: Descriptor,
}

#[derive(Deserialize, Serialize)]
struct Document {
	schema: String,
	attempts: Vec<Attempt>,
}

struct Lock {
	file: Option<File>,
	key: PathBuf,
}
impl Lock {
	fn acquire(path: &Path, wait: bool) -> Result<Self, Error> {
		let directory = parent(path)?;

		ensure_dir(directory)?;

		let name = path.file_name().ok_or_else(denied)?;
		let key = fs::canonicalize(directory)?.join(name);
		let lock_path = directory.join(format!(".{}.lock", name.to_string_lossy()));

		if !KEYS.get_or_init(Mutex::default).lock().map_err(|_| denied())?.insert(key.clone()) {
			return Err(denied());
		}

		let lock = Self { file: None, key };
		let (file, created) = match OpenOptions::new()
			.read(true)
			.write(true)
			.create_new(true)
			.mode(0o600)
			.custom_flags(O_NOFOLLOW)
			.open(&lock_path)
		{
			Ok(file) => (file, true),
			Err(e) if e.kind() == ErrorKind::AlreadyExists => (
				OpenOptions::new()
					.read(true)
					.write(true)
					.custom_flags(O_NOFOLLOW)
					.open(&lock_path)?,
				false,
			),
			Err(e) => return Err(e),
		};

		if created {
			file.set_permissions(Permissions::from_mode(0o600))?;
		}

		let opened = file.metadata()?;
		let named = fs::symlink_metadata(lock_path)?;

		if !private_file(&opened) || !private_file(&named) || !same(&opened, &named) {
			return Err(denied());
		}

		set_lock(&file, F_WRLCK, if wait { F_SETLKW } else { F_SETLK })?;

		let mut lock = lock;

		lock.file = Some(file);

		Ok(lock)
	}
}

impl Drop for Lock {
	fn drop(&mut self) {
		if let Some(file) = self.file.take() {
			let _ = set_lock(&file, F_UNLCK, F_SETLK);
		}
		if let Ok(mut keys) = KEYS.get_or_init(Mutex::default).lock() {
			keys.remove(&self.key);
		}
	}
}

/// Inspect recoverable intents. A blocked journal permits status reads only.
pub fn load(path: &Path) -> Loaded {
	let bytes = match read(path) {
		Ok(Some(bytes)) => bytes,
		Ok(None) => return Loaded { blocked: false, attempts: vec![] },
		Err(_) => return Loaded::blocked(),
	};
	let Ok(document) = serde_json::from_slice::<Document>(&bytes) else {
		return Loaded::blocked();
	};
	let mut seen = HashSet::new();
	let recovered: Vec<_> = document
		.attempts
		.iter()
		.filter(|a| {
			a.valid()
				&& seen.insert(a.key.clone())
				&& document.attempts.iter().filter(|b| b.valid() && a.key == b.key).all(|b| a == &b)
		})
		.take(LIMIT)
		.cloned()
		.collect();
	let unique_targets = document
		.attempts
		.iter()
		.enumerate()
		.all(|(i, a)| !document.attempts[..i].iter().any(|b| a.same_target(b)));

	Loaded {
		blocked: document.schema != SCHEMA || recovered != document.attempts || !unique_targets,
		attempts: recovered,
	}
}

fn is_canonical_uuid(value: &str) -> bool {
	value.len() == 36
		&& value.bytes().enumerate().all(|(index, byte)| match index {
			8 | 13 | 18 | 23 => byte == b'-',
			_ => byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'),
		})
}

fn insert(path: &Path, mut current: Vec<Attempt>, attempt: &Attempt) -> Option<Vec<Attempt>> {
	if !attempt.valid() {
		return None;
	}

	if let Some(existing) = current.iter().find(|item| item.key == attempt.key) {
		return (existing == attempt).then_some(current);
	}

	if current.len() >= LIMIT || current.iter().any(|item| item.same_target(attempt)) {
		return None;
	}

	current.push(attempt.clone());

	persist(path, &current).ok()?;

	Some(current)
}

fn writable(path: &Path) -> Option<Vec<Attempt>> {
	let loaded = load(path);

	(!loaded.blocked).then_some(loaded.attempts)
}

fn remove(path: &Path, mut current: Vec<Attempt>, attempt: &Attempt) -> Option<Vec<Attempt>> {
	if let Some(existing) = current.iter().find(|item| item.key == attempt.key) {
		if existing != attempt {
			return None;
		}

		current.retain(|item| item.key != attempt.key);

		persist(path, &current).ok()?;
	}

	Some(current)
}

fn denied() -> Error {
	Error::from(ErrorKind::PermissionDenied)
}

fn parent(path: &Path) -> Result<&Path, Error> {
	path.parent().filter(|p| !p.as_os_str().is_empty()).ok_or_else(denied)
}

fn private_file(m: &Metadata) -> bool {
	m.is_file()
		&& m.mode() & 0o7777 == 0o600
		&& m.uid() == unsafe { libc::geteuid() }
		&& m.nlink() == 1
}

fn private_dir(m: &Metadata) -> bool {
	m.is_dir() && m.mode() & 0o7777 == 0o700 && m.uid() == unsafe { libc::geteuid() }
}

fn same(a: &Metadata, b: &Metadata) -> bool {
	a.dev() == b.dev() && a.ino() == b.ino()
}

fn open_dir(path: &Path) -> Result<File, Error> {
	let before = fs::symlink_metadata(path)?;

	if !private_dir(&before) {
		return Err(denied());
	}

	let file = OpenOptions::new().read(true).custom_flags(O_DIRECTORY | O_NOFOLLOW).open(path)?;
	let after = file.metadata()?;

	if !private_dir(&after) || !same(&before, &after) {
		return Err(denied());
	}

	Ok(file)
}

fn ensure_dir(path: &Path) -> Result<(), Error> {
	match fs::symlink_metadata(path) {
		Err(e) if e.kind() == ErrorKind::NotFound => {
			DirBuilder::new().recursive(true).mode(0o700).create(path)?;

			// Creation mode can be restricted by umask; never change an existing directory.
			let directory =
				OpenOptions::new().read(true).custom_flags(O_DIRECTORY | O_NOFOLLOW).open(path)?;

			directory.set_permissions(Permissions::from_mode(0o700))?;
		},
		Err(e) => return Err(e),
		Ok(_) => {},
	}

	open_dir(path).map(|_| ())
}

fn read(path: &Path) -> Result<Option<Vec<u8>>, Error> {
	match open_dir(parent(path)?) {
		Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
		Err(e) => return Err(e),
		Ok(_) => {},
	}

	let before = match fs::symlink_metadata(path) {
		Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
		other => other?,
	};

	if !private_file(&before) || before.len() > BYTES {
		return Err(denied());
	}

	let mut file = OpenOptions::new().read(true).custom_flags(O_NOFOLLOW).open(path)?;
	let opened = file.metadata()?;

	if !private_file(&opened) || opened.len() > BYTES || !same(&before, &opened) {
		return Err(denied());
	}

	let mut bytes = Vec::with_capacity(opened.len() as usize);

	Read::by_ref(&mut file).take(BYTES + 1).read_to_end(&mut bytes)?;

	let after = file.metadata()?;

	if !private_file(&after)
		|| !same(&opened, &after)
		|| after.len() != opened.len()
		|| bytes.len() as u64 != opened.len()
	{
		return Err(denied());
	}

	Ok(Some(bytes))
}

fn persist(path: &Path, attempts: &[Attempt]) -> Result<(), Error> {
	let bytes =
		serde_json::to_vec(&Document { schema: SCHEMA.into(), attempts: attempts.to_vec() })?;

	if bytes.len() as u64 > BYTES {
		return Err(denied());
	}

	let directory = parent(path)?;

	ensure_dir(directory)?;

	let name = path.file_name().ok_or_else(denied)?.to_string_lossy();
	let temporary = directory.join(format!(
		".{name}.{}-{}.tmp",
		process::id(),
		NEXT.fetch_add(1, Ordering::Relaxed)
	));
	let mut file = OpenOptions::new()
		.write(true)
		.create_new(true)
		.mode(0o600)
		.custom_flags(O_NOFOLLOW)
		.open(&temporary)?;
	let result = (|| {
		file.set_permissions(Permissions::from_mode(0o600))?;

		if !private_file(&file.metadata()?) {
			return Err(denied());
		}

		file.write_all(&bytes)?;

		// macOS full synchronization retains the previous native journal durability.
		if unsafe { libc::fcntl(file.as_raw_fd(), F_FULLFSYNC) } != 0 {
			file.sync_all()?;
		}

		drop(file);

		fs::rename(&temporary, path)?;

		open_dir(directory)?.sync_all()?;

		if read(path)? != Some(bytes) {
			return Err(denied());
		}

		Ok(())
	})();

	if result.is_err() {
		let _ = fs::remove_file(&temporary);
	}

	result
}

fn set_lock(file: &File, kind: i16, command: i32) -> Result<(), Error> {
	let mut lock: flock = unsafe { mem::zeroed() };

	lock.l_type = kind;
	lock.l_whence = SEEK_SET as _;

	loop {
		if unsafe { libc::fcntl(file.as_raw_fd(), command, &lock) } == 0 {
			return Ok(());
		}

		let error = Error::last_os_error();

		if error.kind() != ErrorKind::Interrupted {
			return Err(error);
		}
	}
}

#[cfg(test)]
mod tests {
	use std::{
		env,
		fs::{self, DirBuilder, Permissions},
		os::unix::fs::{DirBuilderExt as _, MetadataExt as _, PermissionsExt as _},
		path::{Path, PathBuf},
		process::{self, Command},
		sync::atomic::Ordering,
	};

	use serde_json::Value;

	use crate::accounts::journal::{Lock, NEXT, SCHEMA};
	struct Fixture(PathBuf);
	impl Fixture {
		fn new() -> Self {
			let path = env::temp_dir().join(format!(
				"decodex-journal-test-{}-{}",
				process::id(),
				NEXT.fetch_add(1, Ordering::Relaxed)
			));

			DirBuilder::new().mode(0o700).create(&path).unwrap();

			Self(path)
		}

		fn path(&self) -> PathBuf {
			self.0.join("pending.json")
		}
	}
	impl Drop for Fixture {
		fn drop(&mut self) {
			fs::remove_dir_all(&self.0).unwrap();
		}
	}

	fn attempt() -> Value {
		serde_json::json!({"target":{"authority":{"profileName":"local","serverID":"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa"},
            "accountID":"11111111-1111-4111-8111-111111111111","expectedRevision":7,
            "descriptor":{"grantedAtUnixSeconds":100}},"idempotencyKey":"22222222-2222-4222-8222-222222222222"})
	}
	#[test]
	fn saved_intent_preserves_identity_and_conflicting_entries_block_writes() {
		let fixture = Fixture::new();
		let path = fixture.path();
		let original = attempt();
		let mut conflict = original.clone();

		conflict["target"]["expectedRevision"] = 8.into();

		let bytes = serde_json::to_vec(
			&serde_json::json!({"schema":SCHEMA,"attempts":[original,conflict]}),
		)
		.unwrap();

		fs::write(&path, &bytes).unwrap();
		fs::set_permissions(&path, Permissions::from_mode(0o600)).unwrap();

		let loaded = super::load(&path);

		assert!(loaded.blocked);
		assert!(loaded.attempts.is_empty());

		let saved: super::Attempt = serde_json::from_value(attempt()).unwrap();

		assert!(saved.retire(&path).is_none());
		assert_eq!(fs::read(&path).unwrap(), bytes);

		// This is the old Swift format, including a missing optional expiry field.
		fs::write(
			&path,
			serde_json::to_vec(&serde_json::json!({"schema":SCHEMA,"attempts":[attempt()]}))
				.unwrap(),
		)
		.unwrap();

		let loaded = super::load(&path);

		assert!(!loaded.blocked);
		assert_eq!(loaded.attempts, vec![saved]);
	}

	#[test]
	fn dispatch_lease_blocks_other_owners_and_retains_unknown_results() {
		let fixture = Fixture::new();
		let path = fixture.path();
		let saved: super::Attempt = serde_json::from_value(attempt()).unwrap();
		let lease = super::Dispatch::record(&path, saved.clone()).unwrap();

		assert!(saved.retire(&path).is_none());

		let child = Command::new(env::current_exe().unwrap())
			.args([
				"--exact",
				"accounts::journal::tests::other_process_cannot_acquire_dispatch_lock",
				"--nocapture",
			])
			.env("DECODEX_JOURNAL_LOCK_TEST", &path)
			.status()
			.unwrap();

		assert!(child.success());

		drop(lease);

		assert_eq!(super::load(&path).attempts, vec![saved]);
	}

	#[test]
	fn a_damaged_document_preserves_valid_intents_for_status_reads_only() {
		let fixture = Fixture::new();
		let path = fixture.path();
		let first = attempt();
		let mut damaged = attempt();

		damaged["idempotencyKey"] = "invalid".into();

		let bytes =
			serde_json::to_vec(&serde_json::json!({"schema":SCHEMA,"attempts":[first,damaged]}))
				.unwrap();

		fs::write(&path, &bytes).unwrap();
		fs::set_permissions(&path, Permissions::from_mode(0o600)).unwrap();

		let loaded = super::load(&path);

		assert!(loaded.blocked);
		assert_eq!(loaded.attempts.len(), 1);

		let saved = &loaded.attempts[0];

		assert_eq!(saved.key().as_str(), "22222222-2222-4222-8222-222222222222");
		assert!(saved.retire(&path).is_none());
		assert!(super::Dispatch::record(&path, saved.clone()).is_none());
		assert_eq!(fs::read(&path).unwrap(), bytes);
	}

	#[test]
	fn rust_dispatch_is_exclusive_and_recovery_reads_the_legacy_intent() {
		let fixture = Fixture::new();
		let path = fixture.path();
		let first: super::Attempt = serde_json::from_value(attempt()).unwrap();
		let mut second = first.clone();

		second.key = "33333333-3333-4333-8333-333333333333".into();

		let dispatch = super::Dispatch::record(&path, first.clone()).unwrap();

		assert_eq!(super::load(&path).attempts, vec![first.clone()]);
		assert!(first.retire(&path).is_none());
		assert!(super::Dispatch::record(&path, second.clone()).is_none());

		drop(dispatch);

		assert!(super::Dispatch::record(&path, second.clone()).is_none());

		// A restart reads the original key, and retirement is scoped to its exact intent.
		let saved = super::load(&path).attempts.pop().unwrap();

		assert_eq!(saved.key().as_str(), first.key);

		saved.retire(&path).unwrap();

		let new_dispatch = super::Dispatch::record(&path, second).unwrap();

		new_dispatch.retire().unwrap();

		assert!(super::load(&path).attempts.is_empty());
	}

	#[test]
	fn dispatch_completion_preserves_a_journal_that_becomes_unwritable() {
		for corrupt in [false, true] {
			let fixture = Fixture::new();
			let path = fixture.path();
			let saved = serde_json::from_value(attempt()).unwrap();
			let lease = super::Dispatch::record(&path, saved).unwrap();

			if corrupt {
				fs::write(&path, b"damaged journal").unwrap();
			} else {
				fs::set_permissions(&path, Permissions::from_mode(0o644)).unwrap();
			}

			let before = fs::read(&path).unwrap();
			let mode = fs::metadata(&path).unwrap().mode();

			assert!(lease.retire().is_none());
			assert_eq!(fs::read(&path).unwrap(), before);
			assert_eq!(fs::metadata(&path).unwrap().mode(), mode);
			assert!(Lock::acquire(&path, false).is_ok(), "completion must release its lease");
		}
	}

	#[test]
	fn other_process_cannot_acquire_dispatch_lock() {
		let Some(path) = env::var_os("DECODEX_JOURNAL_LOCK_TEST") else {
			return;
		};

		assert!(Lock::acquire(Path::new(&path), false).is_err());
	}
}
