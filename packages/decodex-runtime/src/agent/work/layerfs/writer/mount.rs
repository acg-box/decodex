//! Mount identity, immutable capture and compare-and-swap publication.
use std::{
	collections::BTreeSet,
	io::{Error, Read as _},
};

use sha2::{Digest as _, Sha256};
use tokio::task;

use crate::agent::work::layerfs::{
	self, Result,
	writer::{
		self, AgentError, Draft, File, Files, ResultSource, SqliteStore, Value, WorkResult, fs,
	},
};

impl Draft {
	pub(super) async fn mount(&mut self, files: &Files) -> Result<()> {
		self.save(files, true)?;

		let fork = files
			.call(
				&["branch", "fork", &self.project, &self.branch, "input", "--at", &self.base],
				false,
			)
			.await?;

		if layerfs::commit(&fork)? != self.base {
			return Err(writer::paused());
		}

		layerfs::directory(
			self.path.parent().ok_or_else(crate::agent::work::layerfs::writer::paused)?,
		)?;
		fs::create_dir(&self.path).map_err(|_| writer::paused())?;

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
					layerfs::text(&self.path)?,
				],
				false,
			)
			.await?;

		if receipt["workspace"] != self.handle()
			|| receipt["branch"] != self.branch
			|| receipt["path"] != writer::json!(self.path)
			|| layerfs::commit(&receipt)? != self.base
		{
			return Err(writer::paused());
		}

		self.mount = Some(
			receipt["id"]
				.as_str()
				.filter(|s| !s.is_empty())
				.ok_or_else(crate::agent::work::layerfs::writer::paused)?
				.into(),
		);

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
			return Err(writer::paused());
		}

		let handle = self.handle();
		let Some(row) = list["items"]
			.as_array()
			.ok_or_else(crate::agent::work::layerfs::writer::paused)?
			.iter()
			.find(|v| v["workspace"] == handle)
		else {
			return Ok(false);
		};

		if row["id"]
			!= self.mount.as_deref().ok_or_else(crate::agent::work::layerfs::writer::paused)?
			|| row["project"] != self.project
			|| row["branch"] != self.branch
			|| row["path"] != writer::json!(self.path)
			|| row["caller"] != "decodex"
			|| self.path.canonicalize().map_err(|_| writer::paused())? != self.path
		{
			return Err(writer::paused());
		}

		Ok(true)
	}

	pub(super) async fn verify(&self, files: &Files) -> Result<()> {
		if !self.mounted(files).await? {
			return Err(writer::paused());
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
			|| layerfs::commit(&state)? != self.base
			|| (self.turn.is_none() && state["changes"] != writer::json!([]))
		{
			return Err(writer::paused());
		}

		Ok(())
	}

	/// Resolve a lost commit response only on the reserved branch with this exact parent.
	async fn capture(&mut self, files: &Files) -> Result<()> {
		let handle = self.handle();

		if self.revision.is_none() {
			let head = files.call(&["branch", "get", &self.project, &self.branch], false).await?;
			let revision = if layerfs::commit(&head)? == self.base {
				self.verify(files).await?;

				let saved = files
					.call(&["workspace", "commit", &handle, "--expected", &self.base], false)
					.await?;

				layerfs::commit(&saved)?.to_owned()
			} else {
				if !self.mounted(files).await? {
					return Err(writer::paused());
				}

				let saved = files
					.call(&["commit", "get", &self.project, layerfs::commit(&head)?], false)
					.await?;

				if saved["parent"] != self.base || saved["branch"] != self.branch {
					return Err(writer::paused());
				}

				layerfs::commit(&saved)?.to_owned()
			};

			self.revision = Some(revision);

			self.save(files, false)?;
		}
		if self.mounted(files).await? {
			let state = files.call(&["workspace", "status", &handle], false).await?;

			if state["changes"] != writer::json!([])
				|| layerfs::commit(&state)?
					!= self
						.revision
						.as_deref()
						.ok_or_else(crate::agent::work::layerfs::writer::paused)?
			{
				return Err(writer::paused());
			}

			files.call(&["workspace", "unmount", &handle], false).await.map_err(|_| {
				AgentError::Rejected("The draft version is saved, but the workspace could not be released. Close any process using the folder and check the draft again. Do not start another copy.".into())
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
		if !self.completed || !self.results.is_empty() {
			return Ok(self.status());
		}

		let revision =
			self.revision.as_deref().ok_or_else(crate::agent::work::layerfs::writer::paused)?;
		let diff = files
			.call(
				&[
					"commit",
					"diff",
					&self.project,
					revision,
					"--from",
					&self.base,
					"--limit",
					"1000",
				],
				false,
			)
			.await?;

		if diff["from"] != self.base
			|| diff["to"] != revision
			|| !matches_outputs(&self.spec.files, &diff)
		{
			return Err(AgentError::Rejected("The saved changes do not match the requested files. Review the draft before trying again.".into()));
		}

		let mut results = Vec::with_capacity(self.spec.files.len());

		for (index, name) in self.spec.files.iter().enumerate() {
			results.push(self.export(files, revision, index, name).await?);
		}

		store
			.record_draft_files(
				self.caller.clone(),
				self.caller_turn.clone(),
				self.actor.clone(),
				results.clone(),
			)
			.await?;

		self.results = results;

		self.save(files, false)?;

		Ok(self.status())
	}

	async fn export(
		&self,
		files: &Files,
		revision: &str,
		index: usize,
		name: &str,
	) -> Result<WorkResult> {
		let output = format!("/{name}");
		let stage = tempfile::tempdir_in(&files.root).map_err(|_| layerfs::unavailable())?;
		let target = stage.path().join("output");
		let receipt = files
			.call(
				&[
					"project",
					"export",
					&self.project,
					layerfs::text(&target)?,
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

		if layerfs::commit(&receipt)? != revision
			|| !target.symlink_metadata().is_ok_and(|m| m.is_file())
		{
			return Err(writer::paused());
		}

		let sha256 = task::spawn_blocking(move || {
			let mut hash = Sha256::new();
			let mut file = File::open(target)?;
			let mut buffer = [0_u8; 65_536];

			loop {
				let n = file.read(&mut buffer)?;

				if n == 0 {
					break;
				}

				hash.update(&buffer[..n]);
			}

			Ok::<_, Error>(hash.finalize().iter().map(|b| format!("{b:02x}")).collect::<String>())
		})
		.await
		.map_err(|_| layerfs::unavailable())?
		.map_err(|_| layerfs::unavailable())?;
		let path = files
			.root
			.join("exports")
			.join(Files::project(&self.work))
			.join(&self.branch)
			.join(revision)
			.join(name);

		files.read(&self.work, &path, &sha256).await?;

		let mut id = format!("draft-{}", self.branch);

		if index > 0 {
			id.push_str(&format!("-{index}"));
		}

		Ok(WorkResult {
			id,
			work_id: self.work.clone(),
			requirements_id: self.requirements.clone(),
			agent_id: self.actor.clone(),
			instruction_id: self.instruction.clone(),
			native_contribution_id: None,
			summary: if self.spec.files.len() == 1 {
				self.spec.title.clone()
			} else {
				format!("{} ({name})", self.spec.title)
			},
			limits: String::new(),
			source: ResultSource::Artifact { path: layerfs::text(&path)?.to_owned(), sha256 },
		})
	}

	pub(super) async fn publish(&mut self, files: &Files) -> Result<Value> {
		if self.publication.is_some() {
			return Ok(self.status());
		}

		let revision =
			self.revision.as_deref().ok_or_else(crate::agent::work::layerfs::writer::paused)?;
		let head = files.call(&["branch", "get", &self.project, "main"], false).await?;
		let saved = if layerfs::commit(&head)? == self.expected {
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
			files.call(&["commit", "get", &self.project, layerfs::commit(&head)?], false).await?
		};

		if saved["source_commit"] != revision
			|| saved.get("parent").is_some_and(|v| v != &self.expected)
		{
			return Err(AgentError::Rejected("Another version was published. Compare it with the accepted draft before making a new selection.".into()));
		}

		self.publication = Some(layerfs::commit(&saved)?.into());

		self.save(files, false)?;

		Ok(self.status())
	}
}

fn matches_outputs(paths: &[String], diff: &Value) -> bool {
	let Some(items) = diff["items"].as_array() else { return false };
	let mut wanted = paths.iter().map(String::as_str).collect::<BTreeSet<_>>();

	for item in items {
		let Some(name) = item["path"].as_str().and_then(|path| path.strip_prefix('/')) else {
			return false;
		};

		match (item["type"].as_str(), item["change"].as_str()) {
			(Some("file"), Some("added" | "modified")) if wanted.remove(name) => (),
			(Some("dir"), Some("added" | "mtime"))
				if paths.iter().any(|path| {
					path.strip_prefix(name).is_some_and(|suffix| suffix.starts_with('/'))
				}) =>
				(),
			_ => return false,
		}
	}

	wanted.is_empty() && diff["next_cursor"].is_null()
}

#[test]
fn a_directory_delivery_requires_every_declared_file_and_nothing_else() {
	let files = ["guide/a.md".to_owned(), "guide/b.md".to_owned()];
	let mut diff = writer::json!({"items":[{"path":"/guide","type":"dir","change":"added"},{"path":"/guide/a.md","type":"file","change":"added"}]});

	assert!(!matches_outputs(&files, &diff));

	diff["items"]
		.as_array_mut()
		.unwrap()
		.push(writer::json!({"path":"/guide/b.md","type":"file","change":"modified"}));

	assert!(matches_outputs(&files, &diff));

	for extra in [
		writer::json!({"path":"/outside","type":"dir","change":"added"}),
		writer::json!({"path":"/guide/c","type":"file","change":"added"}),
		writer::json!({"path":"/guide/link","type":"symlink","change":"added"}),
	] {
		diff["items"].as_array_mut().unwrap().push(extra);

		assert!(!matches_outputs(&files, &diff));

		diff["items"].as_array_mut().unwrap().pop();
	}
}
