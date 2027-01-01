//! Verified official Codex packages for the desktop and release builds.

pub mod ragflow;

mod archify;
mod install;
mod pin;
mod plugins;

pub use self::{
	archify::{archify_installation, install_archify},
	install::{ComponentStore, InstallProgress, InstalledRuntime},
	pin::{Channel, pin_release},
	plugins::{NativePlugins, PluginAction, PluginComponent, PluginInstallation},
};

use std::{
	collections::BTreeMap,
	fs,
	io::Write,
	path::{Path, PathBuf},
};

use semver::Version;
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

/// Result of component acquisition or validation, with a user-readable failure.
pub type Result<T> = std::result::Result<T, String>;

/// The exact upstream revision and protocol required by a Decodex build.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RuntimeLock {
	/// Exact reported CLI version.
	pub version: String,
	/// Published OpenAI tag and its exact Git commit.
	pub tag: String,
	/// The package revision, including release-only changes.
	pub upstream_commit: String,
	/// The last upstream main commit included in the release.
	pub source_commit: String,
	/// Daily package against which a separate formal release was qualified.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub preserves_upstream_commit: Option<String>,
	/// Platform-specific package and protocol evidence.
	pub targets: BTreeMap<String, RuntimeTarget>,
}
impl RuntimeLock {
	/// Read the requirement embedded at build time. Both app and helper use this input.
	pub fn embedded() -> Result<Self> {
		Self::parse(include_bytes!(concat!(env!("OUT_DIR"), "/codex-runtime.lock.json")))
	}

	/// Read a checked-in requirement or an installed package receipt.
	pub fn read(path: &Path) -> Result<Self> {
		Self::parse(&fs::read(path).map_err(|e| e.to_string())?)
	}

	/// Atomically write a validated requirement or artifact receipt.
	pub fn write(&self, path: &Path) -> Result<()> {
		self.validate()?;

		let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));

		fs::create_dir_all(parent).map_err(|e| e.to_string())?;

		let mut output = NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;

		serde_json::to_writer_pretty(&mut output, self).map_err(|e| e.to_string())?;
		Write::write_all(&mut output, b"\n").map_err(|e| e.to_string())?;

		output.as_file().sync_all().map_err(|e| e.to_string())?;
		output.persist(path).map_err(|e| e.to_string())?;

		Ok(())
	}

	/// Parse and validate all identities before using any supplied URL or path.
	pub fn parse(bytes: &[u8]) -> Result<Self> {
		let lock: Self = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;

		lock.validate()?;

		Ok(lock)
	}

	/// Reject mutable upstream inputs and incomplete official release evidence.
	pub fn validate(&self) -> Result<()> {
		let version = Version::parse(&self.version).map_err(|e| e.to_string())?;

		if !pin::supported(&version) || self.tag != format!("rust-v{version}") {
			return Err("Select an official Codex stable or alpha release.".into());
		}
		if !hex(&self.upstream_commit, 40)
			|| !hex(&self.source_commit, 40)
			|| self.targets.is_empty()
		{
			return Err(
				"The Codex package needs both source and release revisions and a platform.".into(),
			);
		}
		if self.preserves_upstream_commit.as_ref().is_some_and(|commit| !hex(commit, 40)) {
			return Err("The release coverage baseline is invalid.".into());
		}

		for (platform, target) in &self.targets {
			if !matches!(platform.as_str(), "aarch64-apple-darwin" | "x86_64-apple-darwin")
				|| !hex(&target.schema_sha256, 64)
			{
				return Err("Unsupported Codex platform or invalid protocol fingerprint.".into());
			}

			let url = pin::asset_url(&self.tag, platform);

			if target.url != url || !hex(&target.sha256, 64) || !hex(&target.executable_sha256, 64)
			{
				return Err("The official archive or its pinned hashes are invalid.".into());
			}
		}

		Ok(())
	}

	/// Ship a separately qualified stable release or the exact verified daily package.
	pub fn validate_release(&self, baseline: &Self) -> Result<()> {
		self.validate()?;
		baseline.validate()?;

		if self == baseline {
			return Ok(());
		}

		let version = Version::parse(&self.version).map_err(|e| e.to_string())?;

		if !version.pre.is_empty()
			|| version < Version::parse(&baseline.version).map_err(|e| e.to_string())?
			|| self.preserves_upstream_commit.as_deref() != Some(&baseline.upstream_commit)
		{
			return Err(
				"Select a stable Codex release verified against the current daily package.".into(),
			);
		}

		Ok(())
	}

	/// Select the package for the current supported macOS architecture.
	pub fn target(&self) -> Result<(&'static str, &RuntimeTarget)> {
		let platform = platform();

		self.targets.get(platform).map(|target| (platform, target)).ok_or_else(|| {
			"This Decodex build has no Codex component for this architecture.".into()
		})
	}

	/// Content-addressed directory. A new artifact never overwrites another version.
	pub fn directory(&self, root: &Path) -> Result<PathBuf> {
		let (platform, target) = self.target()?;

		self.validate()?;

		Ok(root
			.join("codex")
			.join(platform)
			.join(format!("{}-{}", self.upstream_commit, target.sha256)))
	}
}

/// Exact evidence for the official macOS package.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RuntimeTarget {
	/// Canonical official release asset URL.
	pub url: String,
	/// Archive SHA-256 from the GitHub release.
	pub sha256: String,
	/// Signed native executable SHA-256, filled during artifact preparation.
	pub executable_sha256: String,
	/// Fingerprint of schemas generated from this executable.
	pub schema_sha256: String,
}

/// Complete Google EGM plugin. Native Codex owns acquisition and future updates.
pub fn egm_component() -> PluginComponent {
	PluginComponent {
		name: "egm".into(),
		marketplace: "egm".into(),
		source: "https://github.com/google/elephant-goldfish-model.git".into(),
	}
}

pub(crate) fn platform() -> &'static str {
	if cfg!(target_arch = "aarch64") { "aarch64-apple-darwin" } else { "x86_64-apple-darwin" }
}

fn hex(value: &str, length: usize) -> bool {
	value.len() == length && value.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[cfg(test)]
mod tests {
	use crate::{BTreeMap, Path, RuntimeLock, RuntimeTarget, pin};

	pub(super) fn release() -> RuntimeLock {
		RuntimeLock {
			version: "0.162.1".into(),
			tag: "rust-v0.162.1".into(),
			upstream_commit: "a".repeat(40),
			source_commit: "b".repeat(40),
			preserves_upstream_commit: None,
			targets: BTreeMap::from([(
				crate::platform().into(),
				RuntimeTarget {
					url: format!(
						"https://github.com/openai/codex/releases/download/rust-v0.162.1/codex-provisioned-package-{}.tar.gz",
						crate::platform()
					),
					sha256: "b".repeat(64),
					executable_sha256: "c".repeat(64),
					schema_sha256: "d".repeat(64),
				},
			)]),
		}
	}

	#[test]
	fn only_exact_official_sources_are_accepted() {
		let good = release();

		assert!(good.validate().is_ok());

		for url in [
			"https://codeload.github.com/openai/codex/tar.gz/main",
			"https://example.org/codex.tar.gz",
		] {
			let mut bad = good.clone();

			bad.targets.values_mut().next().expect("target").url = url.into();

			assert!(bad.validate().is_err());
		}

		let mut bad = good;

		bad.tag = "latest".into();

		assert!(bad.validate().is_err());

		let mut invalid = release();

		invalid.source_commit = "main".into();

		assert!(invalid.validate().is_err());

		let mut malformed = serde_json::to_value(release()).unwrap();

		malformed["source"] = serde_json::json!({"url":"file:///tmp/unverified"});

		assert!(RuntimeLock::parse(&serde_json::to_vec(&malformed).unwrap()).is_err());
	}

	#[test]
	fn a_fresh_worktree_can_stage_a_candidate_outside_the_cargo_build_directory() {
		let root = tempfile::tempdir().unwrap();
		let path = root.path().join("target/codex-runtime.daily.lock.json");
		let candidate = release();

		candidate.write(&path).unwrap();

		assert_eq!(RuntimeLock::read(&path).unwrap(), candidate);
	}

	#[test]
	fn only_the_exact_daily_package_or_a_qualified_stable_can_ship() {
		let mut daily = release();
		let set_version = |lock: &mut RuntimeLock, version: &str| {
			lock.version = version.into();
			lock.tag = format!("rust-v{version}");
			lock.targets.values_mut().next().unwrap().url =
				pin::asset_url(&lock.tag, crate::platform());
		};

		set_version(&mut daily, "0.181.0-alpha.23");

		assert!(daily.validate_release(&daily).is_ok());

		let mut formal = daily.clone();

		formal.preserves_upstream_commit = Some(daily.upstream_commit.clone());

		for version in ["0.180.0", "0.181.0-alpha.24", "0.181.0+local.123"] {
			set_version(&mut formal, version);

			assert!(formal.validate_release(&daily).is_err());
		}

		set_version(&mut formal, "0.181.0");

		assert!(formal.validate_release(&daily).is_ok());

		formal.preserves_upstream_commit = None;

		assert!(formal.validate_release(&daily).is_err());
	}

	#[test]
	fn official_packages_require_bound_release_evidence_and_distinct_paths() {
		let first = release();
		let mut second = first.clone();

		second.targets.values_mut().next().unwrap().sha256 = "e".repeat(64);

		assert_ne!(first.directory(Path::new("/cache")), second.directory(Path::new("/cache")));
		assert!(first.validate_release(&first).is_ok());
		assert!(second.validate_release(&first).is_err());

		second.preserves_upstream_commit = Some(first.upstream_commit.clone());

		assert!(second.validate_release(&first).is_ok());

		second.preserves_upstream_commit = Some("c".repeat(40));

		assert!(second.validate_release(&first).is_err());
	}
}
