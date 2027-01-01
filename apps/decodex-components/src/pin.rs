//! Select official packages at maintenance time. The desktop reads only the resulting lock.

use std::{collections::BTreeMap, process::Command};

use semver::Version;
use serde_json::Value;

use crate::{InstallProgress, Result, RuntimeLock, RuntimeTarget, install};

/// The daily channel follows reviewed alphas. Formal builds first try the latest stable release.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Channel {
	/// Select a reviewed alpha for the daily app.
	Daily,
	/// Prefer a compatible stable version for distribution.
	Release,
}

pub(crate) fn supported(version: &Version) -> bool {
	version.build.is_empty()
		&& (version.pre.is_empty()
			|| version.pre.as_str().strip_prefix("alpha.").is_some_and(|suffix| {
				suffix.split('.').all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
			}))
}

pub(crate) fn asset_url(tag: &str, platform: &str) -> String {
	format!(
		"https://github.com/openai/codex/releases/download/{tag}/codex-provisioned-package-{platform}.tar.gz"
	)
}

/// Freeze an official candidate for separate qualification. An unchanged lock is a normal result.
pub fn pin_release(
	channel: Channel,
	explicit: Option<&str>,
	baseline: &RuntimeLock,
	reviewed: &str,
	mut progress: impl FnMut(InstallProgress),
) -> Result<RuntimeLock> {
	baseline.validate()?;

	if !cfg!(target_os = "macos") || !crate::hex(reviewed, 40) {
		return Err("Pin Codex on macOS with the full reviewed upstream revision.".into());
	}

	let current = Version::parse(&baseline.version).map_err(|e| e.to_string())?;

	if let Some(version) = explicit {
		let requested = Version::parse(version).map_err(|e| e.to_string())?;

		if !supported(&requested) || requested <= current {
			return Err("Select a newer official Codex version.".into());
		}
	}

	// Release tags have independent version commits. Bound their shared main history
	// by the installed source and the reviewed cursor, without moving either one.
	let main = github("git/ref/heads/main")?["object"]["sha"]
		.as_str()
		.filter(|sha| crate::hex(sha, 40))
		.ok_or("Cannot resolve upstream main.")?
		.to_owned();

	for page in 1.. {
		let (releases, last) = if let Some(version) = explicit {
			(vec![github(&format!("releases/tags/rust-v{version}"))?], true)
		} else if channel == Channel::Release {
			(vec![github("releases/latest")?], true)
		} else {
			let response = github(&format!("releases?per_page=12&page={page}"))?;
			let Value::Array(rows) = response else {
				return Err("Invalid Codex release list.".into());
			};
			let last = rows.len() < 12 || rows.iter().any(|r| r["tag_name"] == baseline.tag);

			(rows, last)
		};
		let mut candidates = releases
			.iter()
			.filter_map(|r| candidate_version(r, channel, &current).map(|v| (v, r)))
			.collect::<Vec<_>>();

		candidates.sort_by(|a, b| b.0.cmp(&a.0));

		for (version, release) in candidates {
			if explicit.is_some_and(|wanted| wanted != version.to_string()) {
				return Err("The release does not match the requested version.".into());
			}

			let tag = format!("rust-v{version}");
			let platform = crate::platform();
			let url = asset_url(&tag, platform);
			let Some(sha256) = asset_digest(release, &url) else { continue };
			let commit = release_commit(&tag)?;
			let comparison = github(&format!("compare/{commit}...{main}?per_page=1"))?;
			let source = comparison["merge_base_commit"]["sha"]
				.as_str()
				.filter(|sha| crate::hex(sha, 40))
				.ok_or("Cannot resolve the release source revision.")?;

			if !in_reviewed_range(&baseline.source_commit, source, reviewed, contains)? {
				continue;
			}

			let target = RuntimeTarget {
				url,
				sha256: sha256.to_owned(),
				executable_sha256: String::new(),
				schema_sha256: String::new(),
			};
			let mut lock = RuntimeLock {
				version: version.to_string(),
				tag,
				upstream_commit: commit,
				source_commit: source.to_owned(),
				preserves_upstream_commit: (channel == Channel::Release)
					.then(|| baseline.upstream_commit.clone()),
				targets: BTreeMap::from([(platform.to_owned(), target)]),
			};
			let stage = tempfile::tempdir().map_err(|e| e.to_string())?;
			let (image, schema) = install::prepare_package(&lock, stage.path(), &mut progress)?;
			let package = lock.targets.get_mut(platform).ok_or("Missing release platform.")?;

			package.executable_sha256 = image;
			package.schema_sha256 = schema;

			lock.validate()?;

			return Ok(lock);
		}

		if last {
			break;
		}
	}

	if explicit.is_some() {
		return Err("The requested package is unavailable, outside this channel or outside the reviewed source range.".into());
	}

	Ok(baseline.clone())
}

fn candidate_version(release: &Value, channel: Channel, installed: &Version) -> Option<Version> {
	let version = Version::parse(release["tag_name"].as_str()?.strip_prefix("rust-v")?).ok()?;
	let stable = version.pre.is_empty();

	(release["draft"] == false
		&& release["prerelease"] == !stable
		&& stable == (channel == Channel::Release)
		&& supported(&version)
		&& version > *installed)
		.then_some(version)
}

fn asset_digest<'a>(release: &'a Value, url: &str) -> Option<&'a str> {
	let asset = release["assets"]
		.as_array()?
		.iter()
		.find(|asset| asset["browser_download_url"] == url && asset["state"] == "uploaded")?;

	asset["digest"].as_str()?.strip_prefix("sha256:").filter(|sha| crate::hex(sha, 64))
}

fn release_commit(tag: &str) -> Result<String> {
	let mut reference = github(&format!("git/ref/tags/{tag}"))?["object"].take();

	while reference["type"] == "tag" {
		let sha = reference["sha"].as_str().ok_or("Missing release tag identity.")?;

		reference = github(&format!("git/tags/{sha}"))?["object"].take();
	}

	reference["sha"]
		.as_str()
		.filter(|sha| reference["type"] == "commit" && crate::hex(sha, 40))
		.map(str::to_owned)
		.ok_or("The official release commit is unresolved.".into())
}

fn in_reviewed_range(
	installed: &str,
	source: &str,
	reviewed: &str,
	descends_from: impl Fn(&str, &str) -> Result<bool>,
) -> Result<bool> {
	Ok((source == reviewed || descends_from(source, reviewed)?)
		&& (source == installed || descends_from(installed, source)?))
}

fn contains(base: &str, head: &str) -> Result<bool> {
	let comparison = github(&format!("compare/{base}...{head}?per_page=1"))?;

	match comparison["status"].as_str() {
		Some("ahead" | "identical") => Ok(true),
		Some("behind" | "diverged") => Ok(false),
		_ => Err("Cannot verify Codex source history.".into()),
	}
}

fn github(path: &str) -> Result<Value> {
	let output = Command::new("gh")
		.args(["api", &format!("repos/openai/codex/{path}")])
		.output()
		.map_err(|e| e.to_string())?;

	if !output.status.success() {
		return Err(format!(
			"Cannot read the official Codex release: {}",
			String::from_utf8_lossy(&output.stderr)
		));
	}

	serde_json::from_slice(&output.stdout).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
	use crate::pin::{self, Channel, Version};

	#[test]
	fn channels_ignore_older_unpublished_or_unrelated_releases() {
		let current = Version::parse("0.181.0-alpha.9").unwrap();
		let mut release = serde_json::json!({"draft":false, "prerelease":true,"tag_name":"rust-v0.181.0-alpha.10"});

		assert!(pin::candidate_version(&release, Channel::Daily, &current).is_some());
		assert!(pin::candidate_version(&release, Channel::Release, &current).is_none());

		for invalid in [
			"rust-v0.181.0-alpha.8",
			"rust-v0.181.0-beta.11",
			"rust-v0.181.0-alpha.next",
			"rust-v0.182.0-alpha.2+local",
			"other",
		] {
			release["tag_name"] = invalid.into();

			assert!(pin::candidate_version(&release, Channel::Daily, &current).is_none());
		}

		release["tag_name"] = "rust-v0.181.0".into();
		release["prerelease"] = false.into();

		assert!(pin::candidate_version(&release, Channel::Release, &current).is_some());
		assert!(pin::candidate_version(&release, Channel::Daily, &current).is_none());

		release["draft"] = true.into();

		assert!(pin::candidate_version(&release, Channel::Release, &current).is_none());
	}

	#[test]
	fn successive_release_tags_can_diverge_but_their_main_sources_must_advance_within_review() {
		let descendant = |base: &str, head: &str| Ok(base < head && base != "fork");

		assert!(pin::in_reviewed_range("a", "b", "c", descendant).unwrap());
		assert!(pin::in_reviewed_range("a", "a", "a", descendant).unwrap());
		assert!(!pin::in_reviewed_range("b", "a", "c", descendant).unwrap());
		assert!(!pin::in_reviewed_range("a", "d", "c", descendant).unwrap());
		assert!(!pin::in_reviewed_range("a", "fork", "z", descendant).unwrap());
		assert!(pin::in_reviewed_range("a", "b", "b", |_, _| Err("unavailable".into())).is_err());
	}

	#[test]
	fn missing_assets_and_wrong_urls_are_not_candidates() {
		let url = pin::asset_url("rust-v0.181.0-alpha.23", crate::platform());
		let mut release = serde_json::json!({"assets":[{"browser_download_url":url,"state":"uploaded","digest":format!("sha256:{}", "a".repeat(64))}]});

		assert!(pin::asset_digest(&release, &url).is_some());
		assert!(pin::asset_digest(&release, "https://example.org").is_none());

		release["assets"][0]["state"] = "new".into();

		assert!(pin::asset_digest(&release, &url).is_none());
	}
}
