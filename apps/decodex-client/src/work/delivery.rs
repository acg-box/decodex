//! Show a delivery on the reply that returned it. A reply link is never an approval.
use super::{actions, assessment, body, disclosure, evidence, files, heading, note, primary};
use crate::Client;
use decodex_protocol::{
	AgentActionDto, EntityId,
	work::{
		FileDraft, ResultSource, Work, WorkAssessment, WorkCommand, WorkNext, WorkPortfolio,
		WorkResult, WorkState, WorkTurnLink,
	},
};
use nsh_core::prelude::{Element, ParentElement, Styled, View, px, signal, view};
use std::sync::Arc;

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
	let selected = signal(Some(task.clone()));
	Some(view().min_w_0().child(evidence::observe(client, selected, move |data| {
		inline(client, data, &task, &revision, &ids)
	})))
}

struct Version<'a> {
	title: &'a str,
	files: Option<&'a FileDraft>,
	results: Vec<&'a WorkResult>,
}

fn version<'a>(
	p: &'a WorkPortfolio,
	w: &'a Work,
	anchor: &str,
	file_version: bool,
) -> Option<Version<'a>> {
	let find = |id: &str| {
		p.results
			.iter()
			.find(|r| r.id == id && r.work_id == w.id && r.requirements_id == w.requirements.id)
	};
	let first = find(anchor)?;
	if let Some(d) =
		p.file_drafts.iter().find(|d| d.result_ids.first().is_some_and(|id| id == anchor))
	{
		if d.writing || d.stopped || d.files.len() != d.result_ids.len() {
			return None;
		}
		let results = d.result_ids.iter().map(|id| find(id)).collect::<Option<Vec<_>>>()?;
		return Some(Version { title: &d.title, files: Some(d), results });
	}
	// A saved file receipt may still be catching up with the SQLite transaction.
	if file_version {
		return None;
	}
	Some(Version { title: &w.title, files: None, results: vec![first] })
}

// A merge replaces its inputs in the main row. Their original files stay one disclosure away.
fn source(p: &WorkPortfolio, id: &str) -> bool {
	p.file_drafts.iter().any(|d| !d.result_ids.is_empty() && d.sources.iter().any(|s| s == id))
}

fn quick_accept(w: &Work, p: &WorkPortfolio, v: &Version<'_>) -> Option<WorkAssessment> {
	if p.next != Some(WorkNext::Review)
		|| w.state != WorkState::Open
		|| w.user_hold
		|| p.has_more
		|| p.file_drafts.iter().any(|d| d.writing || d.result_ids.is_empty())
		|| v.results.is_empty()
		|| v.results.iter().any(|r| source(p, &r.id))
	{
		return None;
	}
	let ids = v.results.iter().map(|r| r.id.clone()).collect::<Vec<_>>();
	// Do not pick among alternatives, or include a new version in an earlier reply.
	if p.results.iter().filter(|r| assessment::applies(w, p, r)).any(|r| {
		!ids.contains(&r.id)
			&& !p.file_drafts.iter().any(|d| {
				d.result_ids.contains(&r.id) && d.result_ids.first().is_some_and(|id| source(p, id))
			})
	}) {
		return None;
	}
	let limits = v
		.results
		.iter()
		.map(|r| r.limits.trim())
		.filter(|s| !s.is_empty())
		.collect::<Vec<_>>()
		.join("\n");
	let summary = if v.files.is_some() { v.title } else { &v.results[0].summary };
	if summary.trim().is_empty() || summary.len() > 16_384 || limits.len() > 16_384 {
		return None;
	}
	Some(WorkAssessment {
		requirements_id: w.requirements.id.clone(),
		result_ids: ids,
		summary: summary.into(),
		limits,
		input_check_ids: assessment::checks(w, p).ok()?,
	})
}

fn inline(
	client: Client,
	p: &Arc<WorkPortfolio>,
	task: &str,
	revision: &str,
	anchors: &[(String, bool)],
) -> View {
	let Some(w) = p.works.first().filter(|w| w.id == task) else { return view() };
	let fallback = |label: &'static str| {
		let id = w.id.clone();
		actions().child(super::action(label, move || super::overview::inspect(client, &id)))
	};
	if w.requirements.id != revision || w.state == WorkState::Cancelled {
		return fallback("View earlier delivery");
	}
	let accepted = w
		.assessment
		.as_ref()
		.filter(|a| w.state == WorkState::Completed && a.requirements_id == revision);
	let versions = anchors
		.iter()
		.filter(|(id, _)| !source(p, id) || accepted.is_some_and(|a| a.result_ids.contains(id)))
		.filter_map(|(id, file)| version(p, w, id, *file))
		.collect::<Vec<_>>();
	if versions.is_empty() || p.has_more {
		return fallback("View delivery");
	}
	let mut panel = view().min_w_0().max_w(px(560.)).gap(px(6.)).py(px(6.));
	let mut direct = false;
	for v in &versions {
		let chosen =
			accepted.is_some_and(|a| v.results.iter().all(|r| a.result_ids.contains(&r.id)));
		if accepted.is_some() && !chosen {
			continue;
		}
		let mut header = view()
			.flex_row()
			.min_w_0()
			.items_center()
			.gap(px(8.))
			.child(heading(v.title).flex_1().min_w_0().number_of_lines(2));
		if chosen {
			let user = p
				.acceptances
				.iter()
				.any(|a| a.work_id == w.id && a.requirements.id == revision && a.by_user);
			header =
				header.child(
					actions()
						.child(crate::icon("confirm", 14., super::accent))
						.child(body(if user { "Accepted" } else { "Completed" })),
				);
			direct = true;
		} else if versions.len() == 1
			&& let Some(assessment) = quick_accept(w, p, v)
			&& let Ok(agent_id) = EntityId::new(&w.owner_agent_id)
		{
			let command = WorkCommand::Complete {
				work_id: w.id.clone(),
				expected_requirements: revision.into(),
				assessment,
			};
			header = header.child(
				primary("Accept delivery", move || {
					if client.connected.get_untracked() && !client.busy.get_untracked() {
						client.action(AgentActionDto::ManageWork {
							agent_id: agent_id.clone(),
							command: command.clone(),
						});
					}
				})
				.disabled(move || client.busy.get() || !client.connected.get()),
			);
			direct = true;
		}
		panel = panel.child(header).child(documents(client, p, v));
		if let Some(d) = v.files.filter(|d| !d.sources.is_empty()) {
			let authors = d
				.sources
				.iter()
				.filter_map(|id| version(p, w, id, true).map(|v| v.title))
				.collect::<Vec<_>>();
			let label =
				if authors.len() == d.sources.len() && authors.join(", ").chars().count() < 45 {
					format!("From {}", authors.join(", "))
				} else {
					format!("Sources ({})", d.sources.len())
				};
			let originals = d.sources.clone();
			let data = p.clone();
			panel = panel.child(disclosure(label, false, move || {
				view().min_w_0().gap(px(6.)).children(originals.iter().map(|id| {
					match version(&data, &data.works[0], id, true) {
						Some(input) => view()
							.gap(px(3.))
							.child(note(input.title))
							.child(documents(client, &data, &input)),
						None => view().child(note("This source is unavailable.")),
					}
				}))
			}));
		}
	}
	if direct {
		return panel;
	}
	if accepted.is_some() {
		return fallback("View accepted delivery");
	}
	if p.next == Some(WorkNext::Review)
		&& let Some(review) = assessment::review(client, w, p)
	{
		return panel.child(review);
	}
	panel.child(fallback("View task"))
}

fn documents(client: Client, p: &Arc<WorkPortfolio>, v: &Version<'_>) -> View {
	if v.results.len() <= 6 {
		return document_row(client, v);
	}
	let data = p.clone();
	let anchor = v.results[0].id.clone();
	disclosure(format!("Files ({})", v.results.len()), false, move || {
		version(&data, &data.works[0], &anchor, true)
			.map_or_else(view, |all| document_row(client, &all))
	})
}

fn document_row(client: Client, v: &Version<'_>) -> View {
	let mut row = actions().min_w_0();
	for (i, r) in v.results.iter().enumerate() {
		if v.files.is_none() && r.summary != v.title {
			row = row.child(body(&r.summary).selectable(true))
		}
		if !r.limits.trim().is_empty() {
			row = row.child(note(&r.limits).selectable(true))
		}
		row = row.child(match &r.source {
			ResultSource::Artifact { path, sha256 } => files::document_link(
				client,
				path,
				sha256,
				v.files.map(|d| d.title.as_str()),
				v.files.map(|d| d.files[i].as_str()),
			),
			ResultSource::NativeItem { .. } => evidence::read_source(client, r),
		})
	}
	row
}

#[cfg(test)]
mod tests {
	use super::*;
	use decodex_protocol::work::{WorkAcceptance, WorkRequirements};
	use nsh_core::{ApproxTextEngine, Core, MountItem, element::Root, prelude::*};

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
				d.files.push(format!("{id}.md"));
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

	fn offer(p: &WorkPortfolio, anchor: &str) -> Option<WorkAssessment> {
		let w = &p.works[0];
		quick_accept(w, p, &version(p, w, anchor, true)?)
	}
	#[test]
	fn accept_only_an_exact_complete_version_with_no_competing_results() {
		let mut p = guide();
		assert_eq!(offer(&p, "one").unwrap().result_ids, ["one", "two"]);
		assert!(offer(&p, "e").is_none());
		assert!(offer(&p, "two").is_none());
		p.works[0].user_hold = true;
		assert!(offer(&p, "one").is_none());
		p.works[0].user_hold = false;
		p.has_more = true;
		assert!(offer(&p, "one").is_none());
		p.has_more = false;
		p.file_drafts[2].sources.clear();
		assert!(offer(&p, "one").is_none());
		p.file_drafts[2].sources = vec!["e".into(), "w".into()];
		p.results.pop();
		assert!(offer(&p, "one").is_none());
		p.works[0].requirements.id = "new".into();
		assert!(offer(&p, "w").is_none());
	}

	#[test]
	fn chat_review_keeps_the_files_and_replaces_the_action_with_the_receipt() {
		#[component]
		fn Replies() -> impl IntoElement {
			let client = Client::new();
			client.snapshot.set(Some(crate::client::tests::snapshot(&["organizer"]).into()));
			client.connected.set(true);
			crate::work::files::Reader::install();
			let mut p = guide();
			let ids = ["e", "w", "one"].map(|id| (id.to_owned(), true));
			let pending = inline(client, &Arc::new(p.clone()), "walk", "r1", &ids);
			let assessment = offer(&p, "one").unwrap();
			p.works[0].state = WorkState::Completed;
			p.works[0].assessment = Some(assessment.clone());
			p.acceptances.push(WorkAcceptance {
				work_id: "walk".into(),
				requirements: p.works[0].requirements.clone(),
				assessment,
				by_user: true,
				accepted_at_micros: 1,
			});
			let p = Arc::new(p);
			view()
				.child(pending)
				.child(inline(client, &p, "walk", "r1", &ids))
				.child(inline(client, &p, "walk", "old", &ids))
		}
		for width in [320., 880.] {
			let mut core = Core::new(ApproxTextEngine, size(px(width), px(620.)));
			core.mount_root(&Root::of::<Replies>());
			let mounted = core.commit().unwrap();
			let labels = mounted
				.items
				.iter()
				.filter_map(|item| match item {
					MountItem::ViewProps { props, .. } => props.accessibility.label.as_deref(),
					_ => None,
				})
				.collect::<Vec<_>>();
			assert_eq!(labels.iter().filter(|s| **s == "Accept delivery").count(), 1, "{labels:?}");
			assert_eq!(labels.iter().filter(|s| s.starts_with("Read ")).count(), 4, "{labels:?}");
			assert_eq!(labels.iter().filter(|s| **s == "From East, West").count(), 2, "{labels:?}");
			assert!(!labels.contains(&"Review results…"));
			assert!(
				mounted
					.items
					.iter()
					.any(|i| matches!(i,MountItem::Text{text,..} if text.text=="Accepted"))
			);
		}
	}
}
