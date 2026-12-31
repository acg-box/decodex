//! Acquire the official Archify skill after setup consent.

use std::{
	fs::{self, File},
	io::{self, ErrorKind, Read, Seek},
	path::{Component, Path},
};

#[cfg(any(target_os = "linux", target_os = "macos"))] use rustix::fs::{CWD, RenameFlags};
use semver::Version;
use serde::Deserialize;
use tempfile::Builder;
use zip::ZipArchive;

use crate::install::{self};

const SKILL_ID: &str = "archify";
const REPOSITORY: &str = "https://github.com/tt-a1i/archify";
// The release contains the complete primary skill at upstream commit
// 9045d28304f325409b5170198633bb653fc203b9.
const VERSION: &str = "3.3.5";
const ARCHIVE_URL: &str = "https://github.com/tt-a1i/archify/releases/download/v3.3.5/archify.zip";
const ARCHIVE_SHA256: &str = "9bd02384334090925b39bd08475b08853969c123bd8d120e85eefcc11c903277";
const REQUIRED_FILES: &[&str] = &[
	"bin/archify.mjs",
	"assets/template.html",
	"renderers/shared/generated-validators.mjs",
	"references/delivery-contract.md",
];
const PAYLOAD_ERROR: &str = "The official Archify archive has an invalid skill layout.";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SkillRelease {
	schema_version: u32,
	skill_id: String,
	channel: String,
	version: String,
	source: ReleaseSource,
}

#[derive(Deserialize)]
struct ReleaseSource {
	repository: String,
}

/// Return the version of a recognized Archify installation in the selected Codex profile.
pub fn archify_installation(codex_home: &Path) -> Option<String> {
	installed_version(&codex_home.join("skills").join(SKILL_ID))
}

/// Download and install the pinned upstream skill without executing its contents.
pub fn install_archify(codex_home: &Path) -> crate::Result<String> {
	let skills = codex_home.join("skills");
	let destination = skills.join(SKILL_ID);

	if let Some(version) = installed_version(&destination) {
		return Ok(version);
	}

	match fs::symlink_metadata(&destination) {
		Ok(_) => return Err(installation_conflict(&destination)),
		Err(error) if error.kind() == ErrorKind::NotFound => {},
		Err(error) => return Err(format!("Could not inspect the Archify installation. {error}")),
	}

	fs::create_dir_all(skills)
		.map_err(|error| format!("Could not create the Codex skills folder. {error}"))?;

	// Stage outside the directory that Codex scans for skills.
	let staging = Builder::new()
		.prefix(".archify-install-")
		.tempdir_in(codex_home)
		.map_err(|error| format!("Could not prepare the Archify installation. {error}"))?;
	let archive_path = staging.path().join("archify.zip");

	install::download(ARCHIVE_URL, ARCHIVE_SHA256, &archive_path, &mut |_| {})
		.map_err(|error| format!("Could not download the official Archify release. {error}"))?;

	let archive = File::open(archive_path).map_err(|error| error.to_string())?;
	let staged_skill = staging.path().join(SKILL_ID);

	unpack_skill(archive, staging.path())
		.map_err(|error| format!("Could not unpack the official Archify release. {error}"))?;

	if installed_version(&staged_skill).as_deref() != Some(VERSION) {
		return Err(PAYLOAD_ERROR.into());
	}

	publish_skill(&staged_skill, &destination)
}

fn installed_version(path: &Path) -> Option<String> {
	if !fs::symlink_metadata(path).ok()?.is_dir() {
		return None;
	}

	let release: SkillRelease =
		serde_json::from_slice(&read_small_file(&path.join("skill-release.json"), 4_096)?).ok()?;
	let version = Version::parse(&release.version).ok()?;
	let skill = read_small_file(&path.join("SKILL.md"), 4_096)?;
	let skill = String::from_utf8_lossy(&skill);
	let (frontmatter, _) = skill.strip_prefix("---\n")?.split_once("\n---\n")?;

	if release.schema_version != 1
		|| release.skill_id != SKILL_ID
		|| release.channel != "stable"
		|| release.source.repository != REPOSITORY
		|| !version.pre.is_empty()
		|| !frontmatter.lines().any(|line| line == "name: archify")
		|| !REQUIRED_FILES.iter().all(|file| {
			fs::symlink_metadata(path.join(file))
				.is_ok_and(|metadata| metadata.is_file() && metadata.len() > 0)
		}) {
		return None;
	}

	Some(release.version)
}

fn read_small_file(path: &Path, limit: u64) -> Option<Vec<u8>> {
	if !fs::symlink_metadata(path).ok()?.is_file() {
		return None;
	}

	let mut contents = Vec::new();

	File::open(path).ok()?.take(limit).read_to_end(&mut contents).ok()?;

	Some(contents)
}

fn unpack_skill(input: impl Read + Seek, staging: &Path) -> crate::Result<()> {
	let mut archive = ZipArchive::new(input).map_err(|error| error.to_string())?;

	for index in 0..archive.len() {
		let mut entry = archive.by_index(index).map_err(|error| error.to_string())?;
		let path = entry.enclosed_name().ok_or(PAYLOAD_ERROR)?;
		let mut components = path.components();

		if components.next() != Some(Component::Normal(SKILL_ID.as_ref()))
			|| components.any(|component| !matches!(component, Component::Normal(_)))
			|| !entry.name().is_ok_and(|name| name.starts_with("archify/"))
			|| entry.is_symlink()
		{
			return Err(PAYLOAD_ERROR.into());
		}

		let output = staging.join(path);

		if entry.is_dir() {
			fs::create_dir_all(&output).map_err(|error| error.to_string())?;

			continue;
		}

		let parent = output.parent().ok_or(PAYLOAD_ERROR)?;

		fs::create_dir_all(parent).map_err(|error| error.to_string())?;

		let mut file = File::create_new(output).map_err(|error| error.to_string())?;

		io::copy(&mut entry, &mut file).map_err(|error| error.to_string())?;
	}

	Ok(())
}

fn publish_skill(source: &Path, destination: &Path) -> crate::Result<String> {
	match rename_without_replacing(source, destination) {
		Ok(()) => Ok(VERSION.into()),
		Err(error) if error.kind() == ErrorKind::AlreadyExists =>
			installed_version(destination).ok_or_else(|| installation_conflict(destination)),
		Err(error) => Err(format!("Could not install Archify. {error}")),
	}
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn rename_without_replacing(source: &Path, destination: &Path) -> io::Result<()> {
	rustix::fs::renameat_with(CWD, source, CWD, destination, RenameFlags::NOREPLACE)
		.map_err(Into::into)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn rename_without_replacing(_source: &Path, _destination: &Path) -> io::Result<()> {
	Err(io::Error::new(ErrorKind::Unsupported, "Archify setup is unavailable on this platform."))
}

fn installation_conflict(destination: &Path) -> String {
	format!(
		"An unrecognized Archify installation already exists at {}. Move it out of the Codex skills folder and try again.",
		destination.display()
	)
}

#[cfg(test)]
mod tests {
	use std::io::{Cursor, Write as _};

	use zip::{ZipWriter, write::SimpleFileOptions};

	use crate::archify::{self, PAYLOAD_ERROR, REPOSITORY, REQUIRED_FILES, SKILL_ID, VERSION, fs};

	fn fixture_zip() -> Cursor<Vec<u8>> {
		let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
		let release = serde_json::json!({
			"schemaVersion": 1,
			"skillId": SKILL_ID,
			"channel": "stable",
			"version": VERSION,
			"source": {"repository": REPOSITORY},
		});
		let mut entry = |path: &str, data: &str| {
			zip.start_file(format!("archify/{path}"), SimpleFileOptions::default()).unwrap();
			zip.write_all(data.as_bytes()).unwrap();
		};

		entry("SKILL.md", "---\nname: archify\ndescription: Fixture skill.\n---\n");
		entry("skill-release.json", &release.to_string());

		for path in REQUIRED_FILES {
			entry(path, "fixture");
		}

		zip.finish().unwrap()
	}

	#[test]
	fn archify_publishes_complete_skill_and_reuses_it_without_a_download() {
		let home = tempfile::tempdir().unwrap();
		let stage = tempfile::tempdir_in(home.path()).unwrap();
		let staged_skill = stage.path().join(SKILL_ID);
		let skills = home.path().join("skills");
		let installed = skills.join(SKILL_ID);

		fs::create_dir(&skills).unwrap();
		archify::unpack_skill(fixture_zip(), stage.path()).unwrap();

		assert_eq!(archify::installed_version(&staged_skill).as_deref(), Some(VERSION));
		assert_eq!(archify::archify_installation(home.path()), None);

		fs::create_dir(&installed).unwrap();

		assert!(
			archify::publish_skill(&staged_skill, &installed).unwrap_err().contains("Move it out")
		);
		assert_eq!(fs::read_dir(&installed).unwrap().count(), 0);
		assert!(archify::install_archify(home.path()).unwrap_err().contains("Move it out"));

		fs::remove_dir(&installed).unwrap();

		assert_eq!(archify::publish_skill(&staged_skill, &installed).unwrap(), VERSION);
		assert_eq!(archify::archify_installation(home.path()).as_deref(), Some(VERSION));
		assert_eq!(archify::install_archify(home.path()).unwrap(), VERSION);

		fs::remove_file(installed.join("bin/archify.mjs")).unwrap();

		assert_eq!(archify::archify_installation(home.path()), None);
	}

	#[test]
	fn archify_rejects_paths_outside_the_primary_skill_and_symlinks() {
		let stage = tempfile::tempdir().unwrap();

		for path in ["archify/../../outside", "archify-pr/SKILL.md", "archify/assets/link"] {
			let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
			let options = SimpleFileOptions::default();

			if path.ends_with("link") {
				zip.add_symlink(path, "../SKILL.md", options).unwrap();
			} else {
				zip.start_file(path, options).unwrap();
			}

			assert_eq!(
				archify::unpack_skill(zip.finish().unwrap(), stage.path()).unwrap_err(),
				PAYLOAD_ERROR
			);
			assert_eq!(fs::read_dir(stage.path()).unwrap().count(), 0);
		}
	}

	#[test]
	#[ignore = "Downloads the official pinned release into a temporary Codex profile"]
	fn archify_installs_official_release() {
		let home = tempfile::tempdir().unwrap();

		assert_eq!(archify::install_archify(home.path()).unwrap(), VERSION);
		assert_eq!(archify::archify_installation(home.path()).as_deref(), Some(VERSION));
	}
}
