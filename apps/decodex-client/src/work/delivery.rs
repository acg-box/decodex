//! Keep the exact files beside the answer. Reading never changes the decision.
use std::path::Path;

use nsh_core::prelude::{self, ParentElement as _, Styled as _, View};

use crate::{
	Client, timeline,
	work::{self, evidence, files},
};
use decodex_protocol::work::{FileDraft, ResultSource, WorkPortfolio, WorkState, WorkTurnLink};

#[derive(Clone, Debug, PartialEq)]
struct File {
	name: String,
	path: String,
	hash: String,
	author: Option<String>,
}
impl File {
	fn show(&self, client: Client) -> View {
		files::attachment(client, &self.path, &self.hash, &self.name, self.author.as_deref())
	}
}

// Read the exact task only once for all versions delivered on one reply.
pub(super) fn on_reply(
	client: Client,
	links: &[WorkTurnLink],
	index: usize,
	task: String,
	revision: String,
) -> Option<View> {
	let mut ids = Vec::new();

	for (i, link) in links.iter().enumerate() {
		if let WorkTurnLink::Review { work_id, requirements_id, result_id, file_version } = link
			&& *work_id == task
			&& *requirements_id == revision
		{
			if i < index {
				return None;
			}

			ids.push((result_id.clone(), *file_version));
		}
	}

	let selected = prelude::signal(Some(task.clone()));

	Some(prelude::view().min_w_0().child(evidence::observe(client, selected, move |data| {
		inline(client, data, &task, &revision, &ids)
	})))
}

fn linked_draft<'a>(p: &'a WorkPortfolio, anchor: &str) -> Option<&'a FileDraft> {
	p.file_drafts
		.iter()
		.chain(&p.previous_file_drafts)
		.find(|d| d.result_ids.first().is_some_and(|id| id == anchor))
}

fn version(
	p: &WorkPortfolio,
	task: &str,
	revision: &str,
	anchor: &str,
	grouped: bool,
) -> Option<Vec<File>> {
	let get = |id: &str, name: Option<&str>| {
		let result = p
			.results
			.iter()
			.find(|r| r.id == id && r.work_id == task && r.requirements_id == revision)?;
		let ResultSource::Artifact { path, sha256 } = &result.source else { return None };

		Some(File {
			name: name
				.map(str::to_owned)
				.or_else(|| Some(Path::new(path).file_name()?.to_string_lossy().into_owned()))?,
			path: path.clone(),
			hash: sha256.clone(),
			author: None,
		})
	};

	if !grouped {
		return Some(vec![get(anchor, None)?]);
	}

	let d = linked_draft(p, anchor)?;

	if d.writing || d.stopped || d.files.len() != d.result_ids.len() {
		return None;
	}

	d.result_ids.iter().zip(&d.files).map(|(id, name)| get(id, Some(name))).collect()
}

// A matching name alone does not prove that the merged text came from this writer.
fn attribute(files: &mut [File], inputs: Vec<File>, writer: &str, originals: &mut Vec<File>) {
	for mut input in inputs {
		if let Some(output) =
			files.iter_mut().find(|f| f.name == input.name && f.hash == input.hash)
		{
			let name = output.author.get_or_insert_with(String::new);

			if !name.is_empty() {
				name.push_str(", ");
			}

			name.push_str(writer);
		} else {
			input.name = format!("{} — {writer}", input.name);

			originals.push(input);
		}
	}
}

fn attachments(client: Client, items: Vec<File>) -> View {
	let many = items.len() > 6;

	prelude::view()
		.min_w_0()
		.gap(prelude::px(if many { 2. } else { 12. }))
		.pt(prelude::px(4.))
		.children(items.into_iter().map(|item| {
			if many {
				work::disclosure(item.name.clone(), false, move || item.show(client))
			} else {
				item.show(client)
			}
		}))
}

fn inline(
	client: Client,
	p: &WorkPortfolio,
	task: &str,
	revision: &str,
	anchors: &[(String, bool)],
) -> View {
	if p.works.first().is_none_or(|w| w.id != task) {
		return prelude::view();
	}

	let mut panel = prelude::view().min_w_0().gap(prelude::px(4.));
	// Hide inputs only behind a complete merge on this very reply. A later
	// merge, revision or decision must never rewrite an earlier answer.
	let drafts = anchors
		.iter()
		.filter_map(|(id, grouped)| {
			let files = version(p, task, revision, id, *grouped)?;
			let d = linked_draft(p, id);

			Some((id, d, files))
		})
		.collect::<Vec<_>>();
	let versions = drafts
		.iter()
		.filter(|(id, _, _)| {
			!drafts.iter().any(|(_, d, _)| d.is_some_and(|d| d.sources.contains(id)))
		})
		.collect::<Vec<_>>();
	let alternatives = versions.len() > 1;

	for (anchor, draft, items) in versions {
		let mut items = items.clone();
		let mut originals = Vec::new();

		if let Some(d) = draft {
			for source in &d.sources {
				let Some(original) = linked_draft(p, source) else {
					continue;
				};
				let Some(inputs) = version(p, task, revision, source, true) else { continue };

				attribute(&mut items, inputs, &original.title, &mut originals);
			}
		}

		let owner = &p.works[0];
		let current = owner.requirements.id == revision;
		let name = match (draft, items.as_slice()) {
			(Some(d), _) if alternatives => Some(&d.title),
			(_, [one]) => Some(&one.name),
			_ => None,
		};
		let label = match name {
			Some(name) if !current => format!("{name} (earlier version)"),
			Some(name) => name.clone(),
			None if !current => format!("Earlier files ({})", items.len()),
			_ => format!("Files ({})", items.len()),
		};
		let confirmed = owner.state == WorkState::Completed
			&& current
			&& owner.assessment.as_ref().is_some_and(|a| {
				a.requirements_id == revision
					&& a.result_ids.contains(anchor)
					&& draft.is_none_or(|d| d.result_ids.iter().all(|id| a.result_ids.contains(id)))
			});

		panel = panel.child(timeline::file_section(anchor, &label, confirmed, move || {
			let mut list = attachments(client, items.clone());

			if !originals.is_empty() {
				let other = originals.clone();

				list = list.child(work::disclosure(
					format!("Originals ({})", other.len()),
					false,
					move || attachments(client, other.clone()),
				));
			}

			list
		}));
	}

	if drafts.len() < anchors.len() && p.has_more {
		panel = panel.child(work::note("Some files are unavailable in this reply."));
	}

	panel
}

#[cfg(test)]
mod tests {
	use std::mem;

	use nsh_core::{
		ApproxTextEngine, Core, MountItem,
		element::Root,
		prelude::{self, AccessibilityRole, IntoElement, ParentElement as _, component},
	};

	use crate::work::delivery::{self, Client, ResultSource, WorkPortfolio, WorkState};
	use decodex_protocol::work::{
		FileDraft, Work, WorkAssessment, WorkNext, WorkRequirements, WorkResult,
	};

	fn guide() -> WorkPortfolio {
		let work = Work {
			id: "walk".into(),
			title: "Route".into(),
			owner_agent_id: "organizer".into(),
			requirements: WorkRequirements {
				id: "r1".into(),
				goal: "Guide".into(),
				criteria: "Both entrances".into(),
				source: "user".into(),
			},
			state: WorkState::Open,
			user_hold: false,
			assessment: None,
			project_id: None,
			reason: None,
			resume_condition: None,
		};
		let mut p =
			WorkPortfolio { works: vec![work], next: Some(WorkNext::Review), ..Default::default() };

		for (title, ids, inputs) in [
			("East", vec!["e"], vec![]),
			("West", vec!["w"], vec![]),
			("Guide", vec!["one", "two"], vec!["e", "w"]),
		] {
			let mut d = FileDraft {
				title: title.into(),
				agent_id: "organizer".into(),
				files: vec![],
				writing: false,
				stopped: false,
				result_ids: vec![],
				publication: None,
				revision: Some(title.into()),
				sources: inputs.into_iter().map(String::from).collect(),
			};

			for id in ids {
				d.result_ids.push(id.into());
				d.files.push(format!(
					"{}.md",
					match id {
						"e" => "one",
						"w" => "two",
						_ => id,
					}
				));
				p.results.push(WorkResult {
					id: id.into(),
					work_id: "walk".into(),
					agent_id: "organizer".into(),
					requirements_id: "r1".into(),
					instruction_id: None,
					native_contribution_id: None,
					summary: title.into(),
					limits: String::new(),
					source: ResultSource::Artifact {
						path: format!("/test/{id}.md"),
						sha256: "a".repeat(64),
					},
				});
			}

			p.file_drafts.push(d);
		}

		p
	}

	#[test]
	fn only_display_the_named_version_and_its_original_files() {
		let mut p = guide();
		let read = |p: &WorkPortfolio| delivery::version(p, "walk", "r1", "one", true);
		let files = read(&p).unwrap();

		assert_eq!(files.len(), 2);
		assert_eq!(files[0].path, "/test/one.md");
		assert!(delivery::version(&p, "walk", "r2", "one", true).is_none());
		assert!(delivery::version(&p, "other", "r1", "one", true).is_none());
		assert!(delivery::version(&p, "walk", "r1", "two", true).is_none());

		p.works[0].requirements.id = "new".into();
		p.previous_file_drafts = mem::take(&mut p.file_drafts);

		assert!(delivery::linked_draft(&p, "e").is_some());
		assert!(delivery::version(&p, "walk", "new", "one", true).is_none());
		assert_eq!(read(&p).unwrap(), files);

		p.results.pop();

		assert!(read(&p).is_none());
	}

	#[test]
	fn combine_identical_sources_but_keep_changed_files_available() {
		let p = guide();
		let read = |id| delivery::version(&p, "walk", "r1", id, true).unwrap();
		let mut output = read("one");
		let mut originals = Vec::new();

		delivery::attribute(&mut output, read("w"), "West", &mut originals);

		assert_eq!(output[1].author.as_deref(), Some("West"));
		assert!(output[0].author.is_none());
		assert!(originals.is_empty());

		output[0].hash = "b".repeat(64);

		delivery::attribute(&mut output, read("e"), "East", &mut originals);

		assert!(output[0].author.is_none());
		assert_eq!(originals[0].path, "/test/e.md");
	}

	#[test]
	fn the_chat_shows_one_file_disclosure_and_no_decision_form() {
		#[component]
		fn Replies() -> impl IntoElement {
			let client = Client::new();
			let mut p = guide();
			let ids = ["e", "w", "one"].map(|id| (id.to_owned(), true));
			let pending = delivery::inline(client, &p, "walk", "r1", &ids);

			p.works[0].state = WorkState::Completed;
			p.works[0].assessment = Some(WorkAssessment {
				requirements_id: "r1".into(),
				result_ids: vec!["one".into(), "two".into()],
				summary: "Guide".into(),
				limits: String::new(),
				input_check_ids: vec![],
			});

			let confirmed = delivery::inline(client, &p, "walk", "r1", &ids);

			p.works[0].requirements.id = "r2".into();
			p.previous_file_drafts = mem::take(&mut p.file_drafts);

			prelude::view()
				.child(pending)
				.child(confirmed)
				.child(delivery::inline(client, &p, "walk", "r1", &ids))
		}

		for width in [320., 880.] {
			let mut core =
				Core::new(ApproxTextEngine, prelude::size(prelude::px(width), prelude::px(620.)));

			core.mount_root(&Root::of::<Replies>());

			let mounted = core.commit().unwrap();
			let labels = mounted
				.items
				.iter()
				.filter_map(|item| match item {
					MountItem::ViewProps { props, .. }
						if props.accessibility.role == AccessibilityRole::Button =>
						props.accessibility.label.as_deref(),
					_ => None,
				})
				.collect::<Vec<_>>();

			assert_eq!(labels, ["Files (2)", "Files (2) (confirmed)", "Earlier files (2)"]);
		}
	}
}
