//! Show the daemon's exact saved action before accepting a Guardian denial.
use super::{
	Client, control, copy, heading, note,
	recovery::{Source, selected},
	row, surface,
};
use decodex_protocol::{
	AgentActionDto, AgentClient, AgentGuardianDetailResult as Detail,
	AgentGuardianReviewDto as Review, AgentGuardianReviewsResult as Reviews,
	AgentGuardianStatus as Status, AgentGuardianSubmission as Submission, WireText,
};
use nsh_core::prelude::{
	Element, IntoElement, ParentElement, Signal, Styled, View, computed, dynamic, effect, px,
	resource, set_timeout, signal, view, when,
};
use std::{collections::HashSet, rc::Rc, time::Duration};

type Attempt = (i64, String, Option<String>);

#[derive(Clone, Copy)]
struct Panel {
	client: Client,
	expanded: Signal<bool>,
	cursor: Signal<Option<i64>>,
	inspecting: Signal<Option<(i64, String)>>,
	pending: Signal<HashSet<Attempt>>,
	stale: Signal<bool>,
}

pub(super) fn panel(client: Client) -> impl IntoElement {
	let source = computed(move || selected(client));
	dynamic(move || {
		let source = source.get()?;
		Some(page(
			Panel {
				client,
				expanded: signal(false),
				cursor: signal(None),
				inspecting: signal(None),
				pending: signal(HashSet::new()),
				stale: signal(true),
			},
			source,
		))
	})
}

fn page(panel: Panel, source: Source) -> impl IntoElement {
	let client = panel.client;
	let owner = source.work.clone();
	let list = resource(
		move || {
			if client.busy.get() {
				return None;
			}
			Some((client.profile.get()?, owner.clone(), panel.cursor.get()))
		},
		|(profile, id, before), _| async move {
			crate::background(async move {
				let result = AgentClient::new(profile)
					.guardian_reviews(id, before)
					.await
					.unwrap_or(Reviews::Unavailable);
				(before, result)
			})
			.await
		},
	);
	effect(move || {
		let stale = client.busy.get() || list.loading() || list.error().is_some();
		panel.stale.set(stale);
		if stale {
			return;
		}
		let updating = list.with(|r| {
			let Some((_, Reviews::Available { reviews, .. })) = r else { return false };
			reviews.iter().any(|v| {
				(v.status == Status::InProgress && v.current_process)
					|| v.submission == Some(Submission::Pending)
			})
		});
		if updating {
			set_timeout(Duration::from_secs(2), move || list.refetch());
		}
	});
	dynamic(move || {
		let (before, result) = if list.error().is_some() {
			(panel.cursor.get(), Reviews::Unavailable)
		} else {
			list.get()?
		};
		if before != panel.cursor.get() {
			return Some(surface(note("Loading action reviews…")));
		}
		let Reviews::Available { reviews, next_before } = result else {
			return Some(surface(
				row()
					.child(note("Could not load saved reviews."))
					.child(control("Refresh reviews", move || list.refetch())),
			));
		};
		if reviews.is_empty() && before.is_none() {
			return None;
		}
		let denied = reviews
			.iter()
			.filter(|v| v.status == Status::Denied && v.submission != Some(Submission::Submitted))
			.count();
		let label = if denied > 0 {
			format!("Action reviews ({denied} denied)")
		} else {
			"Action reviews".into()
		};
		let source = source.clone();
		Some(surface(
			view()
				.gap(px(6.))
				.child(
					row().child(control(label, move || {
						panel.expanded.update(|open| *open = !*open)
					})),
				)
				.child(when(panel.expanded, move || {
					let mut list_view = view().gap(px(10.));
					for review in &reviews {
						list_view =
							list_view.child(card(panel, source.clone(), Rc::new(review.clone())));
					}
					let mut navigation =
						row().child(control("Refresh reviews", move || list.refetch()));
					if before.is_some() {
						navigation =
							navigation.child(control("Latest reviews", move || panel.latest(None)));
					}
					if let Some(next) = next_before {
						navigation = navigation
							.child(control("Older reviews", move || panel.latest(Some(next))));
					}
					list_view.child(navigation)
				})),
		))
	})
}

impl Panel {
	fn latest(self, cursor: Option<i64>) {
		self.inspecting.set(None);
		self.cursor.set(cursor);
	}
}

fn card(panel: Panel, source: Source, review: Rc<Review>) -> View {
	let state = match review.status {
		Status::InProgress if review.current_process => "In progress",
		Status::InProgress => "Current outcome unknown",
		Status::Denied => "Denied",
		Status::Approved => "Approved",
		Status::Aborted => "Aborted",
		Status::TimedOut => "Timed out",
	};
	let mut stack = view().gap(px(4.)).child(heading(format!("{} ({state})", review.action_label)));
	if let Some(level) = &review.risk_level {
		stack = stack.child(note(format!("Risk: {level}")))
	}
	if let Some(value) = &review.user_authorization {
		stack = stack.child(note(format!("Authorization assessed by Codex: {value}")))
	}
	if let Some(submission) = review.submission {
		stack = stack.child(note(match submission {
			Submission::Submitted => "Approval submitted. The action’s outcome is unknown.",
			Submission::Pending => "Approval is unconfirmed. Decodex will not retry.",
			Submission::Rejected => "Approval rejected.",
		}));
	}
	let id = (review.row_id, review.digest.clone());
	stack.child(dynamic(move || {
		let id = id.clone();
		if panel.inspecting.get().as_ref() != Some(&id) {
			return row().child(control("Review action and findings", move || {
				panel.inspecting.set(Some(id.clone()))
			}));
		}
		let mut result = view().gap(px(6.));
		for detail in [
			&review.rationale,
			&review.action_json,
			&review.details_unavailable,
			&review.approval_unavailable,
		]
		.into_iter()
		.flatten()
		{
			result = result.child(copy(detail).selectable(true));
		}
		if review.details_paged {
			result.child(details(panel, source.clone(), review.clone()))
		} else {
			result.child(approval(panel, source.clone(), review.clone(), false))
		}
	}))
}

#[derive(Clone, Default, PartialEq)]
struct Pages {
	prior: Vec<usize>,
	start: usize,
	total: Option<usize>,
}
impl Pages {
	fn read<'a>(&self, review: &Review, page: &'a Detail) -> Option<(&'a str, Option<usize>)> {
		if !page.matches_request(review.row_id, &review.digest, self.start) {
			return None;
		}
		let Detail::Available { total_bytes, text, next_offset, .. } = page else { return None };
		if self.total.is_some_and(|n| n != *total_bytes) {
			return None;
		}
		Some((text.as_str(), *next_offset))
	}

	fn next(&mut self, next: usize, total: usize) {
		self.total = Some(total);
		self.prior.push(self.start);
		self.start = next;
	}
}

fn details(panel: Panel, source: Source, review: Rc<Review>) -> impl IntoElement {
	let position = signal(Pages::default());
	let work = source.work.clone();
	let row_id = review.row_id;
	let digest = WireText::new(&review.digest).ok();
	let page = resource(
		move || {
			Some((panel.client.profile.get()?, work.clone(), digest.clone()?, position.get().start))
		},
		move |(profile, work, digest, offset), _| async move {
			crate::background(async move {
				AgentClient::new(profile)
					.guardian_detail(work, row_id, digest, offset)
					.await
					.unwrap_or(Detail::Unavailable)
			})
			.await
		},
	);
	dynamic(move || {
		let current = position.get();
		if page.loading() {
			return view().child(note("Loading action details…"));
		}
		let result = page.get().filter(|_| page.error().is_none()).unwrap_or(Detail::Unavailable);
		let Some((text, next)) = current.read(&review, &result) else {
			return row().child(note(
				"The saved action is incomplete or changed. Refresh reviews to try again.",
			));
		};
		let mut nav = row();
		if !current.prior.is_empty() {
			nav = nav.child(control("Previous details", move || {
				position.update(|p| {
					if let Some(start) = p.prior.pop() {
						p.start = start
					}
				})
			}));
		}
		if let Some(index) = next
			&& let Detail::Available { total_bytes, .. } = result
		{
			nav = nav.child(control("Next details", move || {
				position.update(|p| p.next(index, total_bytes))
			}));
		}
		let mut body = view()
			.gap(px(6.))
			.child(note(format!("Action details (page {})", current.prior.len() + 1)))
			.child(copy(text).selectable(true))
			.child(nav);
		if next.is_none() {
			body = body.child(approval(panel, source.clone(), review.clone(), true))
		}
		body
	})
}

fn eligible(review: &Review, complete: bool) -> bool {
	review.can_approve
		&& review.status == Status::Denied
		&& review.approval_unavailable.is_none()
		&& review.details_unavailable.is_none()
		&& !matches!(review.submission, Some(Submission::Submitted | Submission::Pending))
		&& if review.details_paged {
			complete
		} else {
			review.action_json.as_ref().is_some_and(|s| !s.trim().is_empty())
		}
}

fn approval(panel: Panel, source: Source, review: Rc<Review>, complete: bool) -> View {
	if !eligible(&review, complete) {
		return view();
	}
	let client = panel.client;
	let id = (review.row_id, review.digest.clone());
	let row_id = review.row_id;
	let attempt = (row_id, review.digest.clone(), review.submission_key.clone());
	let lock = attempt.clone();
	let Some(digest) = WireText::new(&review.digest).ok() else { return view() };
	view().gap(px(4.)).child(note("Submitting approval does not rerun this action.")).child(
		row().child(
			control("Approve this action", move || {
				if client.busy.get_untracked()
					|| selected(client).as_ref() != Some(&source)
					|| panel.inspecting.get_untracked().as_ref() != Some(&id)
					|| panel.stale.get_untracked()
					|| panel.pending.with_untracked(|s| s.contains(&attempt))
				{
					return;
				}
				panel.pending.update(|p| {
					p.insert(attempt.clone());
				});
				client.action(AgentActionDto::ApproveGuardianDenial {
					work_id: source.work.clone(),
					review_row: row_id,
					review_digest: digest.clone(),
				});
			})
			.disabled(move || {
				client.busy.get() || panel.stale.get() || panel.pending.with(|s| s.contains(&lock))
			}),
		),
	)
}

#[cfg(test)]
mod tests {
	use super::*;

	fn denial() -> Review {
		Review {
			row_id: 7,
			digest: "current".into(),
			action_label: "Read".into(),
			status: Status::Denied,
			risk_level: None,
			user_authorization: None,
			rationale: None,
			action_json: None,
			details_unavailable: None,
			details_paged: true,
			current_process: true,
			submission: None,
			submission_key: None,
			can_approve: true,
			approval_unavailable: None,
		}
	}

	#[test]
	fn the_same_complete_saved_action_is_required_on_every_page() {
		let first = denial();
		let page = |offset, total_bytes| Detail::Available {
			row_id: 7,
			digest: "current".into(),
			offset,
			total_bytes,
			text: "二".into(),
			next_offset: None,
		};
		let mut pages = Pages::default();
		assert!(pages.read(&first, &page(3, 6)).is_none());
		pages.next(3, 6);
		assert!(pages.read(&first, &page(3, 6)).is_some());
		assert!(pages.read(&first, &page(0, 3)).is_none());
		let changed = Review { digest: "changed".into(), ..first };
		assert!(pages.read(&changed, &page(3, 6)).is_none());
		assert!(pages.read(&changed, &Detail::Unavailable).is_none());
	}

	#[test]
	fn pending_previous_or_incomplete_actions_never_offer_approval() {
		let mut review = denial();
		assert!(!eligible(&review, false));
		assert!(eligible(&review, true));
		review.details_paged = false;
		assert!(!eligible(&review, true));
		review.action_json = Some("{}".into());
		assert!(eligible(&review, false));
		for submission in [Submission::Pending, Submission::Submitted] {
			review.submission = Some(submission);
			assert!(!eligible(&review, true));
		}
		review.submission = None;
		review.status = Status::Approved;
		assert!(!eligible(&review, true));
		review.status = Status::Denied;
		review.can_approve = false;
		assert!(!eligible(&review, true));
	}
}
