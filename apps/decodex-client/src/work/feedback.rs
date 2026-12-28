//! User-requested follow-up on accepted evidence. No tool, network or scheduling side effect.
mod editor;
mod methods;

use super::{action, actions, body, group, heading, note};
use crate::Client;
use decodex_protocol::{
	AgentActionDto, EntityId,
	work::{
		Comparison, FeedbackKind, ReviewPoint, SavedReviewPoint, Work, WorkAcceptance, WorkCommand,
		WorkFeedback, WorkPortfolio, WorkTurnLink,
	},
};
use nsh_core::prelude::{
	Element, FluentBuilder, ParentElement, Signal, Styled, View, px, signal, view, when,
};

pub(crate) fn turn_links(client: Client, links: &[WorkTurnLink]) -> Vec<View> {
	links.iter().enumerate().filter_map(|(i, l)| turn_link(client, links, i, l.clone())).collect()
}

fn turn_link(
	client: Client,
	links: &[WorkTurnLink],
	index: usize,
	link: WorkTurnLink,
) -> Option<View> {
	let row = |title: String, button: nsh_core::prelude::View| {
		view()
			.flex_row()
			.items_center()
			.gap(px(8.))
			.py(px(4.))
			.child(button)
			.child(note(title).number_of_lines(1).flex_1().min_w_0())
	};
	Some(match link {
		WorkTurnLink::Review { work_id, requirements_id, .. } =>
			return super::delivery::on_reply(client, links, index, work_id, requirements_id),
		WorkTurnLink::Delivery { work_id, draft: None, feedback_saved: false, .. }
			if links
				.iter()
				.any(|l| matches!(l,WorkTurnLink::Review{work_id:id,..} if id==&work_id)) =>
			return None,
		WorkTurnLink::Delivery { work_id, title, draft, feedback_saved } => {
			let label = if feedback_saved {
				"View saved feedback"
			} else if draft.is_some() {
				"Review feedback"
			} else {
				"View result"
			};
			row(
				title,
				view().child(action(label, move || {
					client.feedback_draft.set(draft.as_deref().cloned());
					super::open_work(client, work_id.clone());
				})),
			)
		},
		WorkTurnLink::Plan { plan_id, title, saved } =>
			if saved {
				row(
					title,
					view().child(action("View plan", move || {
						super::overview::plans::visit(client, plan_id.clone())
					})),
				)
			} else {
				row(
					title,
					view().child(super::primary("Review plan", move || {
						super::overview::plans::open_notification(client, plan_id.clone())
					})),
				)
			},
	})
}

#[derive(Clone)]
struct Target {
	owner: EntityId,
	work_id: String,
	revision: String,
	result: String,
}
impl Target {
	fn draft(&self, review: Option<String>) -> super::drafts::Draft {
		super::drafts::Draft::new(
			&self.work_id,
			&self.revision,
			super::drafts::Form::Feedback { result: self.result.clone(), review },
		)
	}

	fn submit(&self, client: Client, command: WorkCommand) {
		client.action(AgentActionDto::ManageWork { agent_id: self.owner.clone(), command });
	}
}

fn verdict(value: Comparison) -> &'static str {
	match value {
		Comparison::Met => "Met expectation",
		Comparison::Missed => "Missed expectation",
		Comparison::Unknown => "Missing evidence",
		Comparison::Incomparable => "Not comparable",
	}
}

fn preference(client: Client, value: String) -> View {
	crate::timeline::copy_action(client, "Copy preference", move || value.clone())
}

pub(super) fn outcome(
	client: Client,
	entry: &WorkFeedback,
	original: Option<&ReviewPoint>,
) -> View {
	let label = match entry.feedback {
		FeedbackKind::Outcome { comparison, .. } => verdict(comparison),
		FeedbackKind::Methods { result, .. } => methods::verdict(result),
		FeedbackKind::Correction => "Factual correction",
		FeedbackKind::Observation => "Observed outcome",
		FeedbackKind::Preference => "Saved preference",
	};
	view()
		.gap(px(6.))
		.child(
			actions()
				.child(heading(label))
				.child(note(&entry.observed_on))
				.when(entry.feedback == FeedbackKind::Preference, |v| {
					v.child(preference(client, entry.finding.clone()))
				}),
		)
		.child(body(&entry.finding).text_size(px(13.5)).line_height(px(20.)).selectable(true))
		.children(methods::conclusion(&entry.feedback))
		.when_some(original, |v, p| {
			if let Some(m) = p.methods.clone() {
				let expected = p.expected.clone();
				return v.child(note(format!("Tested on {}", m.case_name))).child(
					super::disclosure("Comparison details", false, move || {
						methods::summary(&m, &expected)
					}),
				);
			}
			v.child(note(format!("Review planned for {}", p.review_on)))
				.child(note(format!("Expected: {}", p.expected)).selectable(true))
		})
		.when_some(entry.source.as_deref(), |v, s| {
			v.child(note(format!("Source: {s}")).selectable(true))
		})
}

fn saved(client: Client, owner: &EntityId, p: &WorkPortfolio, f: &WorkFeedback) -> View {
	let original = p.review_points.iter().find(|r| r.feedback_id.as_ref() == Some(&f.id));
	let mut panel = outcome(client, f, original.map(|r| &r.point));
	if f.feedback == FeedbackKind::Preference
		&& let Some(work) = p.works.iter().find(|w| w.id == f.work_id)
	{
		let owner = work.owner_agent_id.clone();
		let project = work.project_id.clone();
		let value = f.finding.clone();
		panel = panel.child(
			actions().pt(px(3.)).child(super::primary("Use in new task…", move || {
				super::keep::from_preference(client, &owner, project.as_deref(), &value)
			})),
		);
	} else if let Some(m) = p.retained_methods.iter().find(|m| m.feedback_id == f.id).cloned() {
		panel = panel.child(actions().child(super::primary("Use in new task…", move || {
			super::keep::from_method(client, m.clone())
		})));
	}
	if !matches!(f.feedback, FeedbackKind::Methods { .. } | FeedbackKind::Preference) {
		panel = panel.child(methods::offer(client, owner.clone(), f, p));
	}
	panel
}

pub(super) fn delivery(
	client: Client,
	w: &Work,
	p: &std::sync::Arc<WorkPortfolio>,
	accepted: &WorkAcceptance,
) -> Option<View> {
	let owner = EntityId::new(&w.owner_agent_id).ok()?;
	let revision = &accepted.requirements.id;
	let mut panel = view().gap(px(10.));
	let results = accepted
		.assessment
		.result_ids
		.iter()
		.filter_map(|id| {
			let result = p.results.iter().find(|r| r.id == *id && r.work_id == w.id)?;
			let subject = match &result.source {
				decodex_protocol::work::ResultSource::Artifact { path, .. } =>
					std::path::Path::new(path)
						.file_name()
						.and_then(|name| name.to_str())
						.unwrap_or(path)
						.to_owned(),
				_ => result.summary.clone(),
			};
			Some((
				Target {
					owner: owner.clone(),
					work_id: w.id.clone(),
					revision: revision.clone(),
					result: id.clone(),
				},
				subject,
			))
		})
		.collect::<Vec<_>>();

	let drafts = p
		.feedback_drafts
		.iter()
		.filter(|entry| {
			entry.work_id == w.id
				&& &entry.requirements_id == revision
				&& results.iter().any(|(t, _)| t.result == entry.result_id)
		})
		.collect::<Vec<_>>();
	let selected = client.feedback_draft.get().filter(|entry| {
		entry.work_id == w.id
			&& &entry.requirements_id == revision
			&& !p.feedback.iter().any(|f| f.id == entry.id)
	});
	let active =
		selected.as_ref().or(if let [only] = drafts.as_slice() { Some(*only) } else { None });
	if let Some(entry) = active
		&& let Some((target, summary)) = results.iter().find(|(t, _)| t.result == entry.result_id)
	{
		panel = panel.child(
			group()
				.when(
					results.len() > 1 && summary.trim() != accepted.assessment.summary.trim(),
					|v| v.child(note(summary).number_of_lines(2).selectable(true)),
				)
				.child(editor::observation(
					client,
					target.clone(),
					None,
					Some(entry.clone()),
					move || client.feedback_draft.set(None),
				)),
		);
	}
	for entry in drafts.iter().filter(|f| active.is_none_or(|a| a.id != f.id)) {
		let draft = (*entry).clone();
		panel = panel.child(
			actions()
				.child(action("Review feedback", move || {
					client.feedback_draft.set(Some(draft.clone()))
				}))
				.child(note(&entry.finding).number_of_lines(2).flex_1().min_w_0()),
		);
	}
	let mut history =
		p.feedback.iter().filter(|f| f.work_id == w.id && &f.requirements_id == revision);
	let latest = history.next();
	if let Some(latest) = latest {
		panel = panel.child(group().child(saved(client, &owner, p, latest)));
		let count = history.count();
		if count > 0 {
			let data = p.clone();
			let work = w.id.clone();
			let rev = revision.clone();
			let who = owner.clone();
			panel = panel.child(super::disclosure(
				format!("Earlier feedback ({count})"),
				false,
				move || {
					view().gap(px(10.)).children(
						data.feedback
							.iter()
							.filter(|f| f.work_id == work && f.requirements_id == rev)
							.skip(1)
							.map(|f| saved(client, &who, &data, f)),
					)
				},
			));
		}
	}
	for item in p
		.review_points
		.iter()
		.filter(|r| &r.point.requirements_id == revision && r.cancelled_at_micros.is_some())
	{
		panel = panel.child(
			note(format!("Cancelled review ({}): {}", item.point.review_on, item.point.expected))
				.selectable(true),
		);
	}

	if !results.is_empty() {
		panel = panel.child(if drafts.is_empty() && active.is_none() && latest.is_none() {
			editor::start(client, results)
		} else {
			super::disclosure("Other feedback options", false, move || {
				editor::start(client, results.clone())
			})
		})
	}
	Some(panel)
}

// If a single review is due, the inspector's Compare action can open it
// directly. Do not compete with a pending user decision or pick between cases.
fn inspector_review(p: &WorkPortfolio) -> Option<String> {
	if matches!(p.next, Some(decodex_protocol::work::WorkNext::Decision)) {
		return None;
	}
	let mut due = p.review_points.iter().filter(|r| r.due);
	let only = due.next()?;
	due.next().is_none().then(|| only.point.id.clone())
}

// Put every pending check in reach, even when the original acceptance is older than the detail
// page.
pub(super) fn pending(client: Client, w: &Work, p: &WorkPortfolio, due_only: bool) -> Option<View> {
	let owner = EntityId::new(&w.owner_agent_id).ok()?;
	let mut panel = group();
	let mut visible = false;
	let open = signal(if due_only { inspector_review(p) } else { None });
	let today = editor::today(client);
	for saved in p.review_points.iter().filter(|r| {
		r.feedback_id.is_none() && r.cancelled_at_micros.is_none() && (!due_only || r.due)
	}) {
		visible = true;
		let point = &saved.point;
		let label = if point.review_on == today {
			"Review due today".into()
		} else if saved.due {
			format!("Review due {}", point.review_on)
		} else {
			format!("Review on {}", point.review_on)
		};
		let mut row = view().gap(px(5.)).child(heading(label));
		if point.requirements_id != w.requirements.id {
			row = row.child(note("This review applies to an earlier delivery."));
		}
		let original =
			p.results.iter().find(|r| r.id == point.result_id).map(|r| r.summary.clone());
		if let Some(methods) = point.methods.as_ref() {
			row = row.child(methods::summary(methods, &point.expected));
			let basis =
				p.feedback.iter().find(|f| f.id == methods.feedback_id).map(|f| f.finding.clone());
			row = row.child(background(original, basis));
		} else {
			row = row
				.child(body(&point.expected).selectable(true))
				.child(original_result(original.as_deref()));
		}
		let target = Target {
			owner: owner.clone(),
			work_id: w.id.clone(),
			revision: point.requirements_id.clone(),
			result: point.result_id.clone(),
		};
		panel = panel.child(row.child(check(client, target, saved.clone(), open)));
	}
	visible.then_some(panel)
}

fn original_result(summary: Option<&str>) -> View {
	let Some(summary) = summary else {
		return view().child(note(
			"Open the original delivery before comparing. Its result is outside this page.",
		));
	};
	view().child(note(format!("Original result: {summary}")).selectable(true))
}

fn background(original: Option<String>, basis: Option<String>) -> View {
	let open = signal(false);
	view()
		.gap(px(4.))
		.child(actions().child(action(
			move || if open.get() { "Hide original evidence" } else { "Show original evidence" },
			move || open.update(|v| *v = !*v),
		)))
		.child(when(
			move || open.get(),
			move || {
				original_result(original.as_deref())
					.gap(px(5.))
					.when_some(basis.as_deref(), |v, s| {
						v.child(note(format!("Earlier finding: {s}")).selectable(true))
					})
			},
		))
}

fn check(
	client: Client,
	target: Target,
	saved: SavedReviewPoint,
	open: Signal<Option<String>>,
) -> View {
	let id = saved.point.id.clone();
	let toggle = id.clone();
	let cancel = id.clone();
	let confirming = signal(false);
	let save = target.clone();
	let draft = target.draft(Some(id.clone()));
	let paired = saved.point.methods.is_some();
	let editing = nsh_core::prelude::computed(move || open.with(|key| key.as_ref() == Some(&id)));
	view()
		.gap(px(4.))
		.child(when(
			move || !editing.get(),
			move || {
				let toggle = toggle.clone();
				let cancel = cancel.clone();
				actions()
					.child(action(
						if draft.has_text() {
							"Resume comparison…"
						} else if paired {
							"Record comparison…"
						} else {
							"Compare outcome…"
						},
						move || {
							confirming.set(false);
							open.set(Some(toggle.clone()));
						},
					))
					.child(action("Cancel review…", move || {
						confirming.set(true);
						open.set(Some(cancel.clone()));
					}))
			},
		))
		.child(when(editing, move || {
			let target = target.clone();
			let save = save.clone();
			let review_id = saved.point.id.clone();
			let close = move || open.set(None);
			let edit = saved.clone();
			view()
				.child(when(
					move || !confirming.get(),
					move || editor::compare(client, target.clone(), edit.clone(), close),
				))
				.child(when(
					move || confirming.get(),
					move || {
						let save = save.clone();
						let review_id = review_id.clone();
						view()
							.gap(px(5.))
							.child(note(
								"This removes the reminder and keeps the original expectation on record.",
							))
							.child(
								actions().child(action("Keep review", close)).child(
									action("Cancel review", move || {
										save.submit(
											client,
											WorkCommand::CancelReview {
												work_id: save.work_id.clone(),
												requirements_id: save.revision.clone(),
												review_id: review_id.clone(),
											},
										)
									})
									.disabled(move || client.busy.get()),
								),
							)
					},
				))
		}))
}

#[cfg(test)]
mod tests {
	use std::{
		sync::Arc,
		time::{Duration, SystemTime},
	};

	use nsh_core::{
		ApproxTextEngine, Core, MountItem,
		clipboard::{ClipboardBackend, MemoryClipboard},
		element::Root,
		prelude::*,
		time::Clock,
	};

	use super::{Client, preference};

	#[test]
	fn copying_a_preference_restores_the_label_without_replacing_the_button() {
		struct Probe;
		impl Component for Probe {
			type Event = NoEvent;
			type Props = ();

			fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
				preference(Client::new(), "Use original units".into())
			}
		}
		let clock = Clock::manual(SystemTime::UNIX_EPOCH);
		let _clock = clock.enter();
		let clipboard = Arc::new(MemoryClipboard::default());
		let mut core = Core::new(ApproxTextEngine, size(px(512.), px(510.)));
		core.set_clipboard(Some(clipboard.clone()));
		core.mount_root(&Root::new::<Probe>(|| ()));
		let button = core
			.commit()
			.unwrap()
			.items
			.into_iter()
			.find_map(|item| match item {
				MountItem::ViewProps { id, props }
					if props.accessibility.label.as_deref() == Some("Copy preference") =>
					Some(id),
				_ => None,
			})
			.unwrap();
		assert!(core.component_event(button, EventKind::Press, &EventPayload::None));
		let change = |core: &mut Core<_>| {
			for _ in 0..3 {
				core.run_component_tasks();
				if let Some(batch) = core.commit() {
					for item in batch.items {
						match item {
							MountItem::AccessibilityLabel { id, label } if id == button =>
								return label,
							MountItem::ViewProps { id, props } if id == button =>
								return props.accessibility.label,
							_ => {},
						}
					}
				}
			}
			None
		};
		assert_eq!(change(&mut core).as_deref(), Some("Copied"));
		assert_eq!(clipboard.text().as_deref(), Some("Use original units"));
		core.run_component_tasks();
		clock.advance_to(clock.now() + Duration::from_secs(2));
		assert_eq!(change(&mut core).as_deref(), Some("Copy preference"));
	}
}
