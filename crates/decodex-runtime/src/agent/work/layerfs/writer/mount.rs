//! Mount identity, immutable capture and compare-and-swap publication.
use super::{
	Draft, File, Files, Result, ResultSource, SqliteStore, Value, WorkCommand, WorkResult, commit,
	directory, fs, json, paused, reject, text, unavailable,
};
use sha2::{Digest as _, Sha256};

impl Draft {
	pub(super) async fn mount(&mut self, files: &Files) -> Result<()> {
		self.save(files, true)?;
		let fork = files
			.call(
				&["branch", "fork", &self.project, &self.branch, "input", "--at", &self.base],
				false,
			)
			.await?;
		if commit(&fork)? != self.base {
			return Err(paused());
		}
		directory(self.path.parent().ok_or_else(paused)?)?;
		fs::create_dir(&self.path).map_err(|_| paused())?;
		let receipt = files
			.call(
				&[
					"workspace",
					"mount",
					&self.project,
					&self.branch,
					"--host",
					"--name",
					&self.branch,
					"--path",
					text(&self.path)?,
				],
				false,
			)
			.await?;
		if receipt["workspace"] != self.handle()
			|| receipt["branch"] != self.branch
			|| receipt["path"] != json!(self.path)
			|| commit(&receipt)? != self.base
		{
			return Err(paused());
		}
		self.mount =
			Some(receipt["id"].as_str().filter(|s| !s.is_empty()).ok_or_else(paused)?.into());
		self.save(files, false)?;
		self.verify(files).await
	}

	async fn mounted(&self, files: &Files) -> Result<bool> {
		let list = files
			.call(&["workspace", "list", "--project", &self.project, "--limit", "1000"], false)
			.await?;
		if !list["next_cursor"].is_null()
			|| list["not_listed"].as_array().is_some_and(|a| !a.is_empty())
		{
			return Err(paused());
		}
		let handle = self.handle();
		let Some(row) =
			list["items"].as_array().ok_or_else(paused)?.iter().find(|v| v["workspace"] == handle)
		else {
			return Ok(false);
		};
		if row["id"] != self.mount.as_deref().ok_or_else(paused)?
			|| row["project"] != self.project
			|| row["branch"] != self.branch
			|| row["path"] != json!(self.path)
			|| row["caller"] != "decodex"
			|| self.path.canonicalize().map_err(|_| paused())? != self.path
		{
			return Err(paused());
		}
		Ok(true)
	}

	pub(super) async fn verify(&self, files: &Files) -> Result<()> {
		if !self.mounted(files).await? {
			return Err(paused());
		}
		let handle = self.handle();
		let health = files.call(&["workspace", "doctor", &handle], false).await?;
		let state = files.call(&["workspace", "status", &handle], false).await?;
		if health["status"] != "ok"
			|| health["project"] != self.project
			|| health["branch"] != self.branch
			|| state["state"] != "ready"
			|| state["activity"] != "idle"
			|| state["branch_moved"] != false
			|| state["branch"] != self.branch
			|| state["branch_head"] != self.base
			|| commit(&state)? != self.base
			|| (self.turn.is_none() && state["changes"] != json!([]))
		{
			return Err(paused());
		}
		Ok(())
	}

	/// Resolve a lost commit response only on the reserved branch with this exact parent.
	async fn capture(&mut self, files: &Files) -> Result<()> {
		let handle = self.handle();
		if self.revision.is_none() {
			let head = files.call(&["branch", "get", &self.project, &self.branch], false).await?;
			let revision = if commit(&head)? == self.base {
				self.verify(files).await?;
				let saved = files
					.call(&["workspace", "commit", &handle, "--expected", &self.base], false)
					.await?;
				commit(&saved)?.to_owned()
			} else {
				if !self.mounted(files).await? {
					return Err(paused());
				}
				let saved =
					files.call(&["commit", "get", &self.project, commit(&head)?], false).await?;
				if saved["parent"] != self.base || saved["branch"] != self.branch {
					return Err(paused());
				}
				commit(&saved)?.to_owned()
			};
			self.revision = Some(revision);
			self.save(files, false)?;
		}
		if self.mounted(files).await? {
			let state = files.call(&["workspace", "status", &handle], false).await?;
			if state["changes"] != json!([])
				|| commit(&state)? != self.revision.as_deref().ok_or_else(paused)?
			{
				return Err(paused());
			}
			files.call(&["workspace", "unmount", &handle], false).await.map_err(|_| {
				super::AgentError::Rejected("The draft version is saved, but the workspace could not be released. Close any process using the folder and check the draft again. Do not start another copy.".into())
			})?;
		}
		let _ = fs::remove_dir(&self.path);
		self.closed = true;
		self.save(files, false)
	}

	pub(super) async fn finish(&mut self, files: &Files, store: &SqliteStore) -> Result<Value> {
		if !self.closed {
			self.capture(files).await?;
		}
		if !self.completed || self.result.is_some() {
			return Ok(self.status());
		}
		let revision = self.revision.as_deref().ok_or_else(paused)?;
		let diff = files
			.call(
				&["commit", "diff", &self.project, revision, "--from", &self.base, "--limit", "2"],
				false,
			)
			.await?;
		let output = format!("/{}", self.spec.file);
		let changes = diff["items"].as_array().ok_or_else(paused)?;
		if changes.len() != 1
			|| changes[0]["path"] != output
			|| changes[0]["type"] != "file"
			|| !diff["next_cursor"].is_null()
			|| !matches!(changes[0]["change"].as_str(), Some("modified" | "added"))
		{
			return Err(super::AgentError::Rejected("The writer did not change only the requested file. The draft was saved separately. Check the output before trying again.".into()));
		}
		let stage = tempfile::tempdir_in(&files.root).map_err(|_| unavailable())?;
		let target = stage.path().join("output");
		let receipt = files
			.call(
				&[
					"project",
					"export",
					&self.project,
					text(&target)?,
					"--branch",
					&self.branch,
					"--at",
					revision,
					"--path",
					&output,
				],
				false,
			)
			.await?;
		if commit(&receipt)? != revision || !target.symlink_metadata().is_ok_and(|m| m.is_file()) {
			return Err(paused());
		}
		let sha256 = tokio::task::spawn_blocking(move || {
			let mut hash = Sha256::new();
			use std::io::Read as _;
			let mut file = File::open(target)?;
			let mut buffer = [0u8; 65536];
			loop {
				let n = file.read(&mut buffer)?;
				if n == 0 {
					break;
				}
				hash.update(&buffer[..n]);
			}
			Ok::<_, std::io::Error>(
				hash.finalize().iter().map(|b| format!("{b:02x}")).collect::<String>(),
			)
		})
		.await
		.map_err(|_| unavailable())?
		.map_err(|_| unavailable())?;
		let path = files
			.root
			.join("exports")
			.join(Files::project(&self.work))
			.join(&self.branch)
			.join(revision)
			.join(&self.spec.file);
		files.read(&self.work, &path, &sha256).await?;
		let result = WorkResult {
			id: format!("draft-{}", self.branch),
			work_id: self.work.clone(),
			requirements_id: self.requirements.clone(),
			agent_id: self.actor.clone(),
			instruction_id: self.instruction.clone(),
			native_contribution_id: None,
			summary: self.spec.title.clone(),
			limits: String::new(),
			source: ResultSource::Artifact { path: text(&path)?.to_owned(), sha256 },
		};
		store
			.apply_work_command(
				self.actor.clone(),
				result.id.clone(),
				WorkCommand::RecordResult { result: result.clone() },
				false,
			)
			.await?;
		self.result = Some(result);
		self.save(files, false)?;
		Ok(self.status())
	}

	pub(super) async fn publish(&mut self, files: &Files, result: &WorkResult) -> Result<Value> {
		if self.result.as_ref() != Some(result) {
			return Err(reject());
		}
		if self.publication.is_some() {
			return Ok(self.status());
		}
		let revision = self.revision.as_deref().ok_or_else(paused)?;
		let head = files.call(&["branch", "get", &self.project, "main"], false).await?;
		let saved = if commit(&head)? == self.expected {
			files
				.call(
					&[
						"branch",
						"publish",
						&self.project,
						&self.branch,
						"--at",
						revision,
						"--expected",
						&self.expected,
					],
					false,
				)
				.await?
		} else {
			files.call(&["commit", "get", &self.project, commit(&head)?], false).await?
		};
		if saved["source_commit"] != revision
			|| saved.get("parent").is_some_and(|v| v != &self.expected)
		{
			return Err(super::AgentError::Rejected("Another version was published. Compare it with the accepted draft before making a new selection.".into()));
		}
		self.publication = Some(commit(&saved)?.into());
		self.save(files, false)?;
		Ok(self.status())
	}
}
