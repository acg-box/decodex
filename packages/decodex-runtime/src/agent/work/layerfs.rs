//! Pin only a file the caller selected. The store never imports a chat folder.
//! The published path embeds the immutable project and full Commit. Its leaf is a
//! read-only export for the native file viewer. Acceptance reads the Commit again.
mod writer;

pub(crate) use writer::Drafts;

use std::{
	env,
	fs::{self, DirBuilder, File},
	io::{self, ErrorKind},
	os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _},
	path::{Path, PathBuf},
	process::Stdio,
	time::Duration,
};

use serde_json::Value;
use tokio::{process::Command, task, time};

use crate::agent::work::{AgentCoordinator, AgentError, Evidence};
use decodex_core::{
	BlobHash,
	work::{ResultSource, WorkCommand, WorkPortfolio, WorkResult},
};
use decodex_database::SqliteStore;

type Result<T> = std::result::Result<T, AgentError>;

struct Files {
	root: PathBuf,
	tool: PathBuf,
}
impl Files {
	fn new(store: &SqliteStore) -> Result<Self> {
		let root = store.path().parent().ok_or_else(unavailable)?.join("layerfs");
		let tool = binary()?;

		if !tool.is_absolute() || !tool.is_file() {
			return Err(unavailable());
		}

		Ok(Self { root, tool })
	}

	async fn call(&self, args: &[&str], exists_ok: bool) -> Result<Value> {
		let mut cmd = Command::new(&self.tool);

		cmd.env_clear();
		#[cfg(test)]
		cmd.env("LAYERFS_TEST_HOST_IDLE_MS", "1000");
		cmd.env("HOME", &self.root)
			.env("LAYERFS_ROOT", self.root.join("store"))
			.env("LAYERFS_CALLER", "decodex")
			.env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
			.current_dir(&self.root)
			.stdin(Stdio::null())
			.args(args)
			.arg("--json")
			.arg("--detail")
			.kill_on_drop(true);

		let output = time::timeout(Duration::from_secs(30), cmd.output())
			.await
			.map_err(|_| unavailable())?
			.map_err(|_| unavailable())?;
		let reply: Value = serde_json::from_slice(if output.stdout.is_empty() {
			&output.stderr
		} else {
			&output.stdout
		})
		.map_err(|_| unavailable())?;

		if (output.status.success() && reply.get("error").is_none())
			|| (exists_ok && reply["error"] == "Exists")
		{
			Ok(reply)
		} else if args.starts_with(&["branch", "merge"]) && reply["error"] == "Conflict" {
			let paths = reply["conflicts"]
				.as_array()
				.into_iter()
				.flatten()
				.filter_map(Value::as_str)
				.take(6)
				.collect::<Vec<_>>()
				.join(", ");

			Err(AgentError::Rejected(if paths.is_empty() {
				"The branch changed. Compare the saved versions again. Neither source was modified."
					.into()
			} else {
				format!(
					"Merge conflict in {paths}. Both versions are saved. Ask which version to keep or prepare a revision."
				)
			}))
		} else {
			Err(unavailable())
		}
	}

	fn project(work: &str) -> String {
		format!("local/w{}", &BlobHash::digest(work.as_bytes()).to_hex()[..40])
	}

	async fn pin(
		&self,
		work: &str,
		identity: &str,
		cwd: &Path,
		source: &Path,
		hash: &str,
	) -> Result<String> {
		directory(&self.root)?;

		if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
			return Err(invalid());
		}

		let stage = tempfile::tempdir_in(&self.root).map_err(|_| unavailable())?;
		let file = stage.path().join("selected");
		let leaf = source
			.file_name()
			.and_then(|s| s.to_str())
			.filter(|n| !n.starts_with('.') && !n.chars().any(char::is_control))
			.ok_or_else(invalid)?;

		validate_leaf(leaf)?;

		let (root, src, dest, sha) =
			(cwd.to_owned(), source.to_owned(), file.clone(), hash.to_owned());

		task::spawn_blocking(move || stage_input(&root, &src, &dest, &sha))
			.await
			.map_err(|_| unavailable())??;

		self.call(&["home", "init"], false).await?;
		self.call(&["store", "create", "local"], true).await?;

		let empty = stage.path().join("empty");

		fs::create_dir(&empty).map_err(|_| unavailable())?;

		let project = Self::project(work);
		let base = self.call(&["project", "init", &project, text(&empty)?], true).await?;
		// Each pin has a fresh staging directory. LayerFS identifies the existing
		// project by name, even when the import path no longer exists.
		let base = if base["error"] == "Exists" {
			let current = self.call(&["project", "get", &project], false).await?;

			if current["state"] != "ready" {
				return Err(unavailable());
			}

			current
		} else {
			base
		};
		let base = commit(&base)?;
		// A retry after a crash finds its own branch. Never advance another attempt
		// or silently replace a partial delivery with current bytes.
		let branch = format!("f{}", &BlobHash::digest(identity.as_bytes()).to_hex()[..40]);
		let fork =
			self.call(&["branch", "fork", &project, &branch, "main", "--at", base], true).await?;
		let head = if fork["error"] == "Exists" {
			self.call(&["branch", "get", &project, &branch], false).await?
		} else {
			fork
		};
		let receipt = if commit(&head)? == base {
			self.call(
				&[
					"file",
					"write",
					&project,
					&branch,
					"/file",
					"--create",
					"--expected",
					base,
					"--from",
					text(&file)?,
				],
				false,
			)
			.await?
		} else {
			head
		};
		let revision = commit(&receipt)?;
		let output =
			self.root.join("exports").join(&project).join(&branch).join(revision).join(leaf);

		self.read(work, &output, hash).await?;

		Ok(text(&output)?.to_owned())
	}

	async fn read(&self, work: &str, output: &Path, hash: &str) -> Result<Evidence> {
		let project = Self::project(work);
		let base = self.root.join("exports").join(&project);

		if output.file_name().is_none_or(|name| name.to_string_lossy().starts_with('.')) {
			return Err(invalid());
		}

		let dest = output.parent().ok_or_else(invalid)?;
		let relative = text(output.strip_prefix(&base).map_err(|_| invalid())?)?;
		let mut parts = relative.splitn(3, '/');
		let branch = parts
			.next()
			.filter(|s| {
				s.len() == 41
					&& matches!(s.as_bytes()[0], b'f' | b'b')
					&& s.bytes().all(|b| b.is_ascii_hexdigit())
			})
			.ok_or_else(invalid)?;
		let revision = parts.next().filter(|s| valid_commit(s)).ok_or_else(invalid)?;
		let name = parts.next().ok_or_else(invalid)?;
		let (project, file) = if branch.starts_with('b') {
			let draft = self.draft(work, branch)?;

			if draft.revision.as_deref() != Some(revision)
				|| !draft.spec.files.iter().any(|p| p == name)
			{
				return Err(invalid());
			}

			(draft.project, format!("/{name}"))
		} else {
			validate_leaf(name)?;

			(project, "/file".to_owned())
		};

		directory(dest)?;

		let stage = tempfile::tempdir_in(dest).map_err(|_| unavailable())?;
		let path = stage.path().join("file");
		let receipt = self
			.call(
				&[
					"project",
					"export",
					&project,
					text(&path)?,
					"--branch",
					branch,
					"--at",
					revision,
					"--path",
					&file,
				],
				false,
			)
			.await?;

		if commit(&receipt)? != revision || receipt["file_count"] != 1 {
			return Err(unavailable());
		}

		let (output, expected) = (output.to_owned(), hash.to_owned());

		task::spawn_blocking(move || {
			let _stage = stage;
			let file = File::open(&path).map_err(|_| unavailable())?;
			let evidence = Evidence::artifact(file, &expected)?;
			let mut permissions = fs::metadata(&path).map_err(|_| unavailable())?.permissions();

			permissions.set_readonly(true);

			fs::set_permissions(&path, permissions).map_err(|_| unavailable())?;

			// Publish without replacing anything a user may have edited.
			match fs::hard_link(&path, &output) {
				Ok(()) => (),
				Err(e) if e.kind() == ErrorKind::AlreadyExists => {
					if !output.symlink_metadata().is_ok_and(|m| m.is_file()) {
						return Err(invalid());
					}

					Evidence::artifact(File::open(&output).map_err(|_| unavailable())?, &expected)?;
				},
				_ => return Err(unavailable()),
			}

			Ok(evidence)
		})
		.await
		.map_err(|_| unavailable())?
	}
}

impl AgentCoordinator {
	/// Recover only missing exports in an already authorized detail response.
	/// A damaged file must not hide the remaining decisions or overwrite edits.
	pub(crate) async fn restore_exports(store: &SqliteStore, portfolio: &WorkPortfolio) {
		let inputs = portfolio.materials.iter().filter_map(|material| {
			Some((&material.work_id, &material.reference, material.sha256.as_ref()?))
		});
		let outputs = portfolio.results.iter().filter_map(|result| match &result.source {
			ResultSource::Artifact { path, sha256 } => Some((&result.work_id, path, sha256)),
			_ => None,
		});
		let Some(root) = store.path().parent() else { return };
		let exports = root.join("layerfs/exports");

		for (work, path, hash) in inputs.chain(outputs) {
			let path = Path::new(path);

			if path.starts_with(&exports) && !path.exists() {
				let Ok(files) = Files::new(store) else { return };
				// The viewer verifies the hash and shows an error if recovery failed.
				let _ = files.read(work, path, hash).await;
			}
		}
	}

	pub(crate) async fn save_managed_file(
		&self,
		actor: &str,
		key: &str,
		command: &WorkCommand,
		user: bool,
	) -> Result<bool> {
		let (work, path, hash) = match command {
			WorkCommand::AddMaterial { material } => {
				let Some(hash) = &material.sha256 else {
					if Path::new(&material.reference).is_absolute()
						|| material.reference.starts_with("file:")
					{
						return Err(invalid());
					}

					return Ok(false);
				};

				(&material.work_id, &material.reference, hash)
			},
			WorkCommand::RecordResult {
				result:
					WorkResult {
						source: ResultSource::Artifact { path, sha256 },
						agent_id,
						work_id,
						..
					},
			} => {
				if agent_id != actor {
					return Err(invalid());
				}

				(work_id, path, sha256)
			},
			_ => return Ok(false),
		};

		self.store.check_file_command(actor.into(), key.into(), command.clone(), user).await?;

		let files = Files::new(&self.store)?;

		if matches!(command, WorkCommand::AddMaterial { .. })
			&& Path::new(path).starts_with(files.root.join("exports"))
		{
			let current = self.store.agent_work_portfolio(actor.into(), Some(work.clone())).await?;
			let accepted=current.results.iter().any(|r| {
                r.work_id==*work && matches!(&r.source, ResultSource::Artifact{path:original,sha256} if original==path && sha256==hash)
                    && current.acceptances.iter().any(|a|a.work_id==*work && a.assessment.result_ids.contains(&r.id))
            });

			if !accepted {
				return Err(invalid());
			}

			files.read(work, Path::new(path), hash).await?;
			self.store
				.apply_file_command(actor.into(), key.into(), command.clone(), user, path.clone())
				.await?;

			return Ok(true);
		}

		let thread = self
			.store
			.get_agent_work_item(actor.to_owned())
			.await?
			.codex_thread_id
			.ok_or_else(invalid)?;
		let directory = self.native_chat_directory(&thread).await?;
		let identity = serde_json::json!([actor, thread, key, command]).to_string();
		let export =
			files.pin(work, &identity, Path::new(&directory), Path::new(path), hash).await?;

		self.store
			.apply_file_command(actor.into(), key.into(), command.clone(), user, export)
			.await?;

		Ok(true)
	}

	pub(super) async fn committed_file(
		&self,
		result: &WorkResult,
		path: &str,
		hash: &str,
	) -> Result<Evidence> {
		Files::new(&self.store)?.read(&result.work_id, Path::new(path), hash).await
	}
}

fn unavailable() -> AgentError {
	AgentError::Rejected("LayerFS could not verify the file. Check the installation and available space, then retry.".into())
}

fn invalid() -> AgentError {
	AgentError::Rejected(
		"Select a regular file in this conversation’s folder and check its SHA-256.".into(),
	)
}

fn text(path: &Path) -> Result<&str> {
	path.to_str().ok_or_else(invalid)
}

fn commit(receipt: &Value) -> Result<&str> {
	receipt["commit"].as_str().filter(|s| valid_commit(s)).ok_or_else(unavailable)
}

fn valid_commit(s: &str) -> bool {
	s.len() == 66 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn binary() -> Result<PathBuf> {
	#[cfg(test)]
	if let Some(path) = env::var_os("DECODEX_TEST_LAYERFS_BINARY") {
		return Ok(path.into());
	}

	let exe = env::current_exe().map_err(|_| unavailable())?;

	Ok(exe.parent().ok_or_else(unavailable)?.join("layerfs/layerfs"))
}

fn validate_leaf(leaf: &str) -> Result<()> {
	if leaf.is_empty()
		|| leaf.len() > 240
		|| leaf.starts_with('.')
		|| leaf.contains('/')
		|| leaf.chars().any(char::is_control)
	{
		return Err(invalid());
	}

	let lower = leaf.to_ascii_lowercase();

	if matches!(
		lower.as_str(),
		"auth.json"
			| "credentials"
			| "credentials.json"
			| "id_ed25519"
			| "id_rsa"
			| "agents.md"
			| "agents.override.md"
	) || lower.ends_with(".pem")
		|| lower.ends_with(".key")
	{
		return Err(invalid());
	}

	Ok(())
}

fn directory(path: &Path) -> Result<()> {
	let parent = path.ancestors().find(|s| s.exists()).ok_or_else(unavailable)?;

	if parent.canonicalize().map_err(|_| unavailable())? != parent {
		return Err(unavailable());
	}

	let mut builder = DirBuilder::new();

	#[cfg(unix)]
	{
		builder.mode(0o700);
	}
	builder.recursive(true).create(path).map_err(|_| unavailable())?;

	if path.canonicalize().map_err(|_| unavailable())? != path {
		return Err(unavailable());
	}

	Ok(())
}

fn stage_input(root: &Path, source: &Path, dest: &Path, hash: &str) -> Result<()> {
	let root = root.canonicalize().map_err(|_| invalid())?;
	let path = source.canonicalize().map_err(|_| invalid())?;
	let relative = path.strip_prefix(&root).map_err(|_| invalid())?;

	if !source.is_absolute()
		|| !source.symlink_metadata().map_err(|_| invalid())?.is_file()
		|| relative.components().any(|part| part.as_os_str().to_string_lossy().starts_with('.'))
	{
		return Err(invalid());
	}

	let mut options = File::options();

	options.read(true);
	#[cfg(unix)]
	{
		options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
	}

	let mut input = options.open(&path).map_err(|_| invalid())?;

	if !input.metadata().is_ok_and(|m| m.is_file()) {
		return Err(invalid());
	}

	let mut output = File::create_new(dest).map_err(|_| unavailable())?;

	io::copy(&mut input, &mut output).map_err(|_| unavailable())?;
	Evidence::artifact(File::open(dest).map_err(|_| unavailable())?, hash)?;

	Ok(())
}

#[cfg(test)]
mod tests {
	use sha2::{Digest as _, Sha256};

	use crate::agent::work::layerfs::{self, fs};

	#[test]
	fn layerfs_stages_only_the_selected_revision_inside_the_conversation() {
		let parent = tempfile::tempdir().unwrap();
		let root = parent.path().join("conversation");
		let dest = parent.path().join("private-copy");

		fs::create_dir_all(root.join(".hidden")).unwrap();

		let hash: String = Sha256::digest(b"report").iter().map(|b| format!("{b:02x}")).collect();
		let selected = root.join("report.txt");

		for file in [parent.path().join("outside"), root.join(".hidden/auth")] {
			fs::write(&file, b"report").unwrap();

			assert!(layerfs::stage_input(&root, &file, &dest, &hash).is_err());
			assert!(!dest.exists());
		}

		fs::write(&selected, b"report").unwrap();

		#[cfg(unix)]
		{
			let link = root.join("alias");

			std::os::unix::fs::symlink(&selected, &link).unwrap();

			assert!(layerfs::stage_input(&root, &link, &dest, &hash).is_err());
			assert!(!dest.exists());
		}

		layerfs::stage_input(&root, &selected, &dest, &hash).unwrap();
		fs::write(&selected, b"changed").unwrap();

		assert!(
			layerfs::stage_input(&root, &selected, &parent.path().join("retry"), &hash).is_err()
		);
		assert_eq!(fs::read(dest).unwrap(), b"report");
	}
}
