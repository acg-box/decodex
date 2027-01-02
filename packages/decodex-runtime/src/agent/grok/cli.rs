//! Use the signed Grok Build installation and its own sign-in. The process never
//! inherits the project's directory, Codex environment, or an API key.
use std::{
	env,
	path::{Path, PathBuf},
	process::Stdio,
	time::Duration,
};

use serde_json::Value;
use tempfile::TempDir;
use tokio::{fs, process::Command, time};

pub(super) const MODEL: &str = "grok-4.7";

const INSTALL: &str = "Install the signed Grok Build CLI and sign in with grok login.";
const QUOTA: &str = "Grok could not confirm available Ultra usage. Check grok usage.";

pub(super) struct Cli {
	binary: PathBuf,
	home: PathBuf,
	scratch: TempDir,
	pub cwd: PathBuf,
}
impl Cli {
	pub async fn open() -> Result<Self, &'static str> {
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

		let scratch = tempfile::tempdir().map_err(|_| "Cannot create a private Grok folder.")?;
		let cwd = scratch.path().join("search");

		fs::create_dir(&cwd).await.map_err(|_| "Cannot create a private Grok folder.")?;

		let cwd = cwd.canonicalize().map_err(|_| "Cannot open the private Grok folder.")?;
		let cli = Self { binary, home, scratch, cwd };
		let profile = cli.json(&["inspect", "--json"]).await.ok_or(INSTALL)?;

		if !isolated(&profile, &cli.cwd) {
			return Err(
				"Check Grok Build for custom sign-in, tools, hooks or instructions. Nothing was sent.",
			);
		}

		Ok(cli)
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

	async fn json(&self, args: &[&str]) -> Option<Value> {
		let out = time::timeout(Duration::from_secs(15), self.command().args(args).output())
			.await
			.ok()?
			.ok()?;

		if !out.status.success() {
			return None;
		}

		serde_json::from_slice(&out.stdout).ok()
	}

	pub async fn check_usage(&self) -> Result<(), &'static str> {
		let usage = self.json(&["usage", "--json"]).await.ok_or(QUOTA)?;

		if !included(&usage) {
			return Err(QUOTA);
		}

		Ok(())
	}

	pub fn agent(&self) -> Command {
		let mut cmd = self.command();

		cmd.args([
			"--tools",
			"search_tool,x_search",
			"--no-memory",
			"--no-subagents",
			"agent",
			"--no-leader",
			"--model",
			MODEL,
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

fn included(report: &Value) -> bool {
	report["status"] == "ok"
		&& report["plan"] == "Ultra"
		&& report["period"] == "weekly"
		&& report["partialFailure"].is_null()
		&& report["usedPercent"].as_f64().is_some_and(|v| (0.0..100.0).contains(&v))
}

#[cfg(test)]
mod tests {
	use crate::agent::grok::cli::{self, Value};

	#[test]
	fn require_a_known_unexhausted_weekly_subscription() {
		let report =
			serde_json::json!({"status":"ok","plan":"Ultra","period":"weekly","usedPercent":0.1});

		assert!(cli::included(&report));

		for (field, value) in [
			("usedPercent", Value::Null),
			("usedPercent", 100.into()),
			("plan", "Team".into()),
			("period", "monthly".into()),
			("partialFailure", true.into()),
		] {
			let mut invalid = report.clone();

			invalid[field] = value;

			assert!(!cli::included(&invalid));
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
}
