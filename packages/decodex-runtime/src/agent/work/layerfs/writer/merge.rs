//! Compose verified output revisions in LayerFS without editing either source.
use std::collections::BTreeSet;

use crate::agent::work::layerfs::{
	self, Result,
	writer::{
		self, AgentCoordinator, AgentError, AgentWorkItem, Draft, Files, Spec, Value, WorkState,
		agent,
	},
};

impl AgentCoordinator {
	pub(super) async fn verify_draft_results(&self, draft: &Draft) -> Result<()> {
		if draft.results.len() != draft.spec.files.len() || !draft.completed || !draft.closed {
			return Err(writer::reject());
		}

		for result in &draft.results {
			if result.work_id != draft.work
				|| result.requirements_id != draft.requirements
				|| result.agent_id != draft.actor
				|| result != &self.store.work_result(draft.work.clone(), result.id.clone()).await?
			{
				return Err(writer::reject());
			}

			self.verify_work_result(&draft.actor, result).await?;
		}

		Ok(())
	}

	pub(crate) async fn merge_drafts(&self, actor: &AgentWorkItem, args: &Value) -> Result<Value> {
		let work = agent::exact(args, "/command/work_id")?;
		let requirements = agent::exact(args, "/command/requirements_id")?;
		let title = agent::exact(args, "/command/title")?;
		let key = agent::exact(args, "/commandId")?;
		let ids = args["command"]["result_ids"]
			.as_array()
			.ok_or_else(crate::agent::work::layerfs::writer::reject)?;

		if !(2..=64).contains(&ids.len()) || title.len() > 256 {
			return Err(writer::reject());
		}

		let p = self.store.agent_work_portfolio(actor.id.clone(), Some(work.clone())).await?;
		let w = p.works.first().ok_or_else(crate::agent::work::layerfs::writer::reject)?;

		if w.owner_agent_id != actor.id
			|| w.state != WorkState::Open
			|| w.user_hold
			|| w.requirements.id != requirements
		{
			return Err(writer::reject());
		}

		let files = Files::new(&self.store)?;
		let branch = format!("b{}", writer::digest(&writer::json!([actor.id, work, key, "merge"])));
		let request = writer::digest(&args["command"]);

		if files.receipts(&work).join(format!("{branch}.json")).exists() {
			let mut prior = files.draft(&work, &branch)?;

			if prior.request != request || prior.actor != actor.id || prior.sources.is_empty() {
				return Err(writer::reject());
			}

			return prior.finish(&files, &self.store).await;
		}

		let mut inputs: Vec<Draft> = vec![];
		let mut names = BTreeSet::new();
		let mut sources = vec![];

		for id in ids {
			let id = id.as_str().ok_or_else(crate::agent::work::layerfs::writer::reject)?;
			let source = writer::branch_id(id)?;
			let draft = files.draft(&work, source)?;

			if draft.requirements != requirements || !draft.results.iter().any(|r| r.id == id) {
				return Err(writer::reject());
			}
			if inputs.iter().any(|old| old.branch == source) {
				continue;
			}
			if inputs.first().is_some_and(|first| {
				first.project != draft.project
					|| first.base != draft.base
					|| first.expected != draft.expected
			}) {
				return Err(AgentError::Rejected("These drafts have different starting files or publication targets. Prepare them from the same version before merging.".into()));
			}

			self.verify_draft_results(&draft).await?;
			sources.push(draft.results[0].id.clone());
			names.extend(draft.spec.files.iter().cloned());
			inputs.push(draft);
		}

		if !(2..=8).contains(&inputs.len()) {
			return Err(writer::reject());
		}

		let paths = names.into_iter().collect::<Vec<_>>();

		writer::check_paths(&paths)?;

		let first = &inputs[0];
		let head = files.merge_branches(&inputs, &branch).await?;
		let mut draft = Draft {
			work,
			requirements,
			actor: actor.id.clone(),
			project_id: w.project_id.clone(),
			instruction: None,
			materials: first.materials.clone(),
			account: first.account.clone(),
			generation: first.generation.clone(),
			caller: actor
				.codex_thread_id
				.clone()
				.ok_or_else(crate::agent::work::layerfs::writer::reject)?,
			caller_turn: actor
				.active_turn_id
				.clone()
				.ok_or_else(crate::agent::work::layerfs::writer::reject)?,
			spec: Spec { title, instruction: String::new(), files: paths },
			request,
			project: first.project.clone(),
			path: files.root.join("mounts").join(&branch),
			branch,
			base: first.base.clone(),
			expected: first.expected.clone(),
			submitted: false,
			mount: None,
			thread: None,
			turn: None,
			closed: true,
			completed: true,
			revision: Some(head),
			sources,
			results: vec![],
			publication: None,
		};

		draft.save(&files, true)?;

		draft.finish(&files, &self.store).await
	}
}

impl Files {
	async fn merge_branches(&self, inputs: &[Draft], branch: &str) -> Result<String> {
		let first = &inputs[0];
		let mut left = self.pin_branch(first).await?;
		let mut head =
			first.revision.clone().ok_or_else(crate::agent::work::layerfs::writer::paused)?;

		for (i, next) in inputs.iter().enumerate().skip(1) {
			let right = self.pin_branch(next).await?;
			let target =
				if i + 1 == inputs.len() { branch.to_owned() } else { format!("{branch}-{i}") };
			let incoming =
				next.revision.as_deref().ok_or_else(crate::agent::work::layerfs::writer::paused)?;

			head = self.merge(&first.project, &left, &head, &right, incoming, &target).await?;
			left = target;
		}

		Ok(head)
	}

	// LayerFS merges branch names. Pin both heads, then verify both parents on the saved commit.
	async fn pin_branch(&self, d: &Draft) -> Result<String> {
		let at = d.revision.as_deref().ok_or_else(crate::agent::work::layerfs::writer::paused)?;
		let pin = format!("p{}", writer::digest(&writer::json!([d.branch, at])));

		self.call(&["branch", "fork", &d.project, &pin, &d.branch, "--at", at], true).await?;

		if layerfs::commit(&self.call(&["branch", "get", &d.project, &pin], false).await?)? != at {
			return Err(writer::paused());
		}

		Ok(pin)
	}

	async fn merge(
		&self,
		project: &str,
		left: &str,
		expected: &str,
		right: &str,
		incoming: &str,
		target: &str,
	) -> Result<String> {
		let answer = self
			.call(
				&[
					"branch",
					"merge",
					project,
					left,
					right,
					"--into",
					target,
					"--expected",
					expected,
				],
				true,
			)
			.await?;
		let head = self.call(&["branch", "get", project, target], false).await?;
		let revision = layerfs::commit(&head)?;

		if answer["error"] != "Exists"
			&& (layerfs::commit(&answer)? != revision
				|| answer["parent"] != expected
				|| answer["second_parent"] != incoming)
		{
			return Err(writer::paused());
		}

		let info = self.call(&["commit", "get", project, revision], false).await?;

		if revision != expected
			&& revision != incoming
			&& (info["via"] != "merge"
				|| info["branch"] != target
				|| info["parent"] != expected
				|| info["second_parent"] != incoming)
		{
			return Err(writer::paused());
		}
		if info["overwritten"].as_array().is_some_and(|list| !list.is_empty())
			|| info["overwritten_count"].as_u64().unwrap_or(0) > 0
		{
			return Err(AgentError::Rejected(
				"The merge would overwrite a contribution. Compare both sources before continuing."
					.into(),
			));
		}

		Ok(revision.into())
	}
}
