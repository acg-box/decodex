//! Use the signed Grok Build installation and its own sign-in. The process never
//! inherits the project's directory, Codex environment, or an API key.
use std::{
	env,
	path::{Path, PathBuf},
	process::Stdio,
	time::Duration,
};

use serde_json::Value;
use tempfile::{Builder, TempDir};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use tokio::{fs, process::Command};

use crate::agent::grok::evidence;
use decodex_database::{GrokBinding, GrokKind};
use decodex_protocol::GrokQuota;

pub(super) const LOGIN: &str = "Sign in to Grok Build in Settings → Accounts.";

const FOLDER_PREFIX: &str = "decodex-grok-";
const FOLDER_ERROR: &str = "Grok could not open an empty, private folder for this request.";
const INSTALL: &str = "Install the signed Grok Build CLI, then sign in under Settings → Accounts.";
const READ_TIMEOUT: &str = "The Grok Build status check timed out. Try again.";
const USAGE_UNAVAILABLE: &str = "Could not read Grok Ultra usage. Try again.";
const EXHAUSTED: &str =
	"No weekly Grok Ultra usage remains. Check the reset in Settings → Accounts.";

pub(super) struct Cli {
	binary: PathBuf,
	home: PathBuf,
	scratch: TempDir,
	pub cwd: PathBuf,
}
impl Cli {
	pub async fn open() -> Result<Self, &'static str> {
		Self::for_session(None).await
	}

	pub async fn for_session(previous: Option<&GrokBinding>) -> Result<Self, &'static str> {
		let home = PathBuf::from(env::var_os("HOME").ok_or(INSTALL)?).join(".grok");
		let binary = [
			PathBuf::from("/opt/homebrew/bin/grok"),
			PathBuf::from("/usr/local/bin/grok"),
			home.join("bin/grok"),
		]
		.into_iter()
		.find_map(|path| path.canonicalize().ok())
		.ok_or(INSTALL)?;
		let verified = Command::new("/usr/bin/codesign")
			.env_clear()
			.args([
				"--verify",
				"--strict",
				r#"-R=anchor apple generic and certificate leaf[subject.OU] = "5Y6N3AJ54S""#,
			])
			.arg(&binary)
			.kill_on_drop(true)
			.output()
			.await
			.map_err(|_| INSTALL)?;

		if !verified.status.success() || !home.is_absolute() {
			return Err(INSTALL);
		}

		let scratch = private_folder(previous.map(|prior| prior.scratch_id.as_str()))?;
		let cwd = scratch.path().join("request");

		fs::create_dir(&cwd).await.map_err(|_| "Cannot create a private Grok folder.")?;

		let cwd = cwd.canonicalize().map_err(|_| "Cannot open the private Grok folder.")?;
		let cli = Self { binary, home, scratch, cwd };
		let profile = cli.json(&["inspect", "--json"], INSTALL).await?;

		if !isolated(&profile, &cli.cwd) {
			return Err(
				"Check Grok Build for custom sign-in, tools, hooks or instructions. Nothing was sent.",
			);
		}

		Ok(cli)
	}

	pub fn scratch_id(&self) -> Result<String, &'static str> {
		self.scratch
			.path()
			.file_name()
			.and_then(|name| name.to_str())
			.map(str::to_owned)
			.ok_or(FOLDER_ERROR)
	}

	fn command(&self) -> Command {
		let mut cmd = Command::new(&self.binary);

		// Keep the inspected installation stable during this headless request.
		cmd.args(["--no-auto-update", "--sandbox", "strict"])
			.env_clear()
			.env("HOME", self.scratch.path())
			.env("CFFIXED_USER_HOME", self.scratch.path())
			.env("GROK_HOME", &self.home)
			.env("TMPDIR", self.scratch.path())
			.env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
			.env("LANG", "en_US.UTF-8")
			.env("TERM", "dumb")
			.current_dir(&self.cwd)
			.stdin(Stdio::null())
			.stderr(Stdio::null())
			.kill_on_drop(true);

		cmd
	}

	async fn json(&self, args: &[&str], unavailable: &'static str) -> Result<Value, &'static str> {
		let out = tokio::time::timeout(Duration::from_secs(15), self.command().args(args).output())
			.await
			.map_err(|_| READ_TIMEOUT)?
			.map_err(|_| unavailable)?;

		if !out.status.success() {
			return Err(unavailable);
		}

		serde_json::from_slice(&out.stdout).map_err(|_| unavailable)
	}

	pub async fn account(&self) -> Result<String, &'static str> {
		self.identity().await?.ok_or(LOGIN)
	}

	pub async fn identity(&self) -> Result<Option<String>, &'static str> {
		let user = self.json(&["whoami", "--format", "json"], LOGIN).await?;

		if user["status"] == "unauthenticated" && user["isAuthenticated"] == false {
			return Ok(None);
		}

		let id = user["userInfo"]["userId"].as_u64().filter(|id| *id > 0).ok_or(LOGIN)?;

		if user["isAuthenticated"] != true || user["status"] != "authenticated" {
			return Err(LOGIN);
		}

		Ok(Some(evidence::digest("grok-account", &id.to_string())))
	}

	pub async fn sign_in(&self) -> Result<(), &'static str> {
		// Only the signed program owns the browser callback and the credential.
		let mut cmd = self.command();

		cmd.args(["login", "--oauth"]).stdout(Stdio::null());

		let status = tokio::time::timeout(Duration::from_secs(15 * 60), cmd.status())
			.await
			.map_err(|_| LOGIN)?
			.map_err(|_| LOGIN)?;

		if !status.success() {
			return Err(LOGIN);
		}

		self.account().await.map(|_| ())
	}

	pub async fn quota(&self) -> Result<GrokQuota, &'static str> {
		read_quota(|| self.json(&["usage", "--json"], USAGE_UNAVAILABLE)).await
	}

	pub async fn check_usage(&self) -> Result<(), &'static str> {
		if self.quota().await?.used_basis_points >= 10_000 {
			return Err(EXHAUSTED);
		}

		Ok(())
	}

	pub fn agent(&self, kind: GrokKind) -> Command {
		let mut cmd = self.command();
		let tools = match kind {
			GrokKind::XSearch => "x_search",
			GrokKind::Research => "web_search",
			GrokKind::Analysis => "search_tool",
		};

		if kind == GrokKind::Analysis {
			cmd.args(["--disable-web-search", "--disallowed-tools", "use_tool"]);
		} else {
			// Built-in search has its own discovery. Exclude the generic connector
			// and page fetch. Neither operation is part of search consent.
			cmd.args(["--disallowed-tools", "web_fetch,use_tool"]);
		}

		cmd.args([
			"--tools",
			tools,
			"--no-memory",
			"--no-subagents",
			"agent",
			"--no-leader",
			"stdio",
		])
		.stdin(Stdio::piped())
		.stdout(Stdio::piped());

		cmd
	}
}

#[cfg(test)]
impl Cli {
	pub(super) async fn remove_test_session(&self, id: &str) {
		let removed = self
			.command()
			.args(["sessions", "delete", id])
			.output()
			.await
			.expect("delete the owned Grok test session");

		assert!(
			removed.status.success()
				&& String::from_utf8_lossy(&removed.stdout).to_lowercase().contains("deleted")
		);
	}
}

// session/load can replay a missing working directory, but the next prompt
// requires the original path. Recreate an empty directory exclusively. Never
// reuse files from a previous run or accept a path from the Assistant.
fn private_folder(previous: Option<&str>) -> Result<TempDir, &'static str> {
	let mut builder = Builder::new();

	match previous {
		None => builder.prefix(FOLDER_PREFIX).rand_bytes(20),
		Some(name)
			if name
				.strip_prefix(FOLDER_PREFIX)
				.is_some_and(|s| s.len() == 20 && s.bytes().all(|b| b.is_ascii_alphanumeric())) =>
			builder.prefix(name).rand_bytes(0),
		Some(_) => return Err(FOLDER_ERROR),
	};

	builder.tempdir().map_err(|_| FOLDER_ERROR)
}

fn isolated(profile: &Value, cwd: &Path) -> bool {
	profile["cwd"].as_str() == cwd.to_str()
		&& profile["loginPolicy"]["authProviderCommand"].is_null()
		&& ["hooks", "plugins", "projectInstructions", "mcpServers", "lspServers"]
			.iter()
			.all(|field| profile[*field].as_array().is_some_and(Vec::is_empty))
		&& ["agents", "skills"].iter().all(|field| {
			profile[*field].as_array().is_some_and(|items| {
				items.iter().all(|item| {
					matches!(item["source"]["type"].as_str(), Some("builtin" | "bundled"))
				})
			})
		})
}

fn quota(report: &Value) -> Option<GrokQuota> {
	let used = report["usedPercent"].as_f64()?;

	if !(report["status"] == "ok"
		&& report["plan"] == "Ultra"
		&& report["period"] == "weekly"
		&& report["partialFailure"].is_null()
		&& (0.0..=100.0).contains(&used))
	{
		return None;
	}

	let resets_at = report["resetsAt"]
		.as_str()
		.and_then(|s| OffsetDateTime::parse(s, &Rfc3339).ok().map(|t| t.unix_timestamp()));

	Some(GrokQuota { used_basis_points: (used * 100.).floor() as u16, resets_at })
}

// The native usage command can time out while the background service starts.
// Repeat a failed read once. A plan report is final, including when quota is exhausted.
async fn read_quota<F>(mut read: impl FnMut() -> F) -> Result<GrokQuota, &'static str>
where
	F: Future<Output = Result<Value, &'static str>>,
{
	let report = match read().await {
		Ok(report) => report,
		Err(_) => read().await?,
	};

	quota(&report).ok_or("Could not verify the weekly Ultra plan. Check Grok Build.")
}

#[cfg(test)]
mod tests {
	use std::future;

	use crate::agent::grok::cli::{self, Value};

	#[test]
	fn restore_the_directory_name_but_never_use_an_occupied_folder() {
		let first = cli::private_folder(None).unwrap();
		let path = first.path().to_owned();
		let name = path.file_name().unwrap().to_str().unwrap();

		assert!(cli::private_folder(Some(name)).is_err());
		assert!(cli::private_folder(Some("../private")).is_err());

		drop(first);

		let restored = cli::private_folder(Some(name)).unwrap();

		assert_eq!(restored.path(), path);
	}

	#[test]
	fn require_a_known_unexhausted_weekly_subscription() {
		let report =
			serde_json::json!({"status":"ok","plan":"Ultra","period":"weekly","usedPercent":0.1});

		assert_eq!(cli::quota(&report).unwrap().used_basis_points, 10);

		for (field, value) in [
			("usedPercent", Value::Null),
			("usedPercent", 100.into()),
			("plan", "Team".into()),
			("period", "monthly".into()),
			("partialFailure", true.into()),
		] {
			let mut invalid = report.clone();

			invalid[field] = value;

			assert!(cli::quota(&invalid).is_none_or(|q| q.used_basis_points >= 10_000));
		}
	}

	#[test]
	fn do_not_use_custom_sign_in_or_share_an_existing_project() {
		let cwd = std::path::Path::new("/empty");
		let profile = serde_json::json!({"cwd":cwd,"loginPolicy":{"authProviderCommand":null},
            "agents":[],"plugins":[],"hooks":[],"skills":[],"projectInstructions":[],"mcpServers":[],"lspServers":[]});

		assert!(cli::isolated(&profile, cwd));
		assert!(!cli::isolated(&profile, std::path::Path::new("/elsewhere")));

		for field in [
			"agents",
			"plugins",
			"hooks",
			"skills",
			"projectInstructions",
			"mcpServers",
			"lspServers",
		] {
			let mut changed = profile.clone();

			changed[field] = serde_json::json!([{"source":{"type":"user"}}]);

			assert!(!cli::isolated(&changed, cwd));
		}

		let mut changed = profile;

		changed["loginPolicy"]["authProviderCommand"] = serde_json::json!("custom");

		assert!(!cli::isolated(&changed, cwd));
	}

	#[tokio::test]
	async fn retry_only_a_failed_usage_read_and_keep_timeout_distinct_from_exhaustion() {
		let report =
			serde_json::json!({"status":"ok","plan":"Ultra","period":"weekly","usedPercent":100});
		let mut reads = [
			Err(cli::READ_TIMEOUT),
			Ok(report),
			Err(cli::READ_TIMEOUT),
			Err(cli::READ_TIMEOUT),
			Ok(serde_json::json!({"plan":"unknown"})),
		]
		.into_iter();
		let mut read = || future::ready(reads.next().unwrap());

		assert_eq!(cli::read_quota(&mut read).await.unwrap().used_basis_points, 10_000);
		assert_eq!(cli::read_quota(&mut read).await, Err(cli::READ_TIMEOUT));
		assert!(cli::read_quota(read).await.is_err());
		assert!(reads.next().is_none());
	}
}
