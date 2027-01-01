//! Show the daemon's exact saved action before accepting a Guardian denial.
use std::{collections::HashSet, rc::Rc, time::Duration};

use nsh_core::prelude::{
	self, Element as _, IntoElement, ParentElement as _, Signal, Styled as _, View,
};

use crate::requests::{
	self, Client,
	recovery::{self, Source},
};
use decodex_protocol::{
	AgentActionDto, AgentClient, AgentGuardianDetailResult, AgentGuardianReviewDto,
	AgentGuardianReviewsResult, AgentGuardianStatus, AgentGuardianSubmission, WireText,
};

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
impl Panel {
	fn latest(self, cursor: Option<i64>) {
		self.inspecting.set(None);
		self.cursor.set(cursor);
	}
}

#[derive(Clone, Default, PartialEq)]
struct Pages {
	prior: Vec<usize>,
	start: usize,
	total: Option<usize>,
}
impl Pages {
	fn read<'a>(
		&self,
		review: &AgentGuardianReviewDto,
		page: &'a AgentGuardianDetailResult,
	) -> Option<(&'a str, Option<usize>)> {
		if !page.matches_request(review.row_id, &review.digest, self.start) {
			return None;
		}

		let AgentGuardianDetailResult::Available { total_bytes, text, next_offset, .. } = page
		else {
			return None;
		};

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

pub(super) fn panel(client: Client) -> impl IntoElement {
	let source = prelude::computed(move || recovery::selected(client));

	prelude::dynamic(move || {
		let source = source.get()?;

		Some(page(
			Panel {
				client,
				expanded: prelude::signal(false),
				cursor: prelude::signal(None),
				inspecting: prelude::signal(None),
				pending: prelude::signal(HashSet::new()),
				stale: prelude::signal(true),
			},
			source,
		))
	})
}

fn page(panel: Panel, source: Source) -> impl IntoElement {
	let client = panel.client;
	let owner = source.work.clone();
	let list = prelude::resource(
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
					.unwrap_or(AgentGuardianReviewsResult::Unavailable);

				(before, result)
			})
			.await
		},
	);

	prelude::effect(move || {
		let stale = client.busy.get() || list.loading() || list.error().is_some();

		panel.stale.set(stale);

		if stale {
			return;
		}

		let updating = list.with(|r| {
			let Some((_, AgentGuardianReviewsResult::Available { reviews, .. })) = r else {
				return false;
			};

			reviews.iter().any(|v| {
				(v.status == AgentGuardianStatus::InProgress && v.current_process)
					|| v.submission == Some(AgentGuardianSubmission::Pending)
			})
		});

		if updating {
			prelude::set_timeout(Duration::from_secs(2), move || list.refetch());
		}
	});

	prelude::dynamic(move || {
		let (before, result) = if list.error().is_some() {
			(panel.cursor.get(), AgentGuardianReviewsResult::Unavailable)
		} else {
			list.get()?
		};

		if before != panel.cursor.get() {
			return Some(requests::surface(requests::note("Loading action reviews…")));
		}

		let AgentGuardianReviewsResult::Available { reviews, next_before } = result else {
			return Some(requests::surface(
				requests::row()
					.child(requests::note("Could not load saved reviews."))
					.child(requests::control("Refresh reviews", move || list.refetch())),
			));
		};

		if reviews.is_empty() && before.is_none() {
			return None;
		}

		let denied = reviews
			.iter()
			.filter(|v| {
				v.status == AgentGuardianStatus::Denied
					&& v.submission != Some(AgentGuardianSubmission::Submitted)
			})
			.count();
		let label = if denied > 0 {
			format!("Action reviews ({denied} denied)")
		} else {
			"Action reviews".into()
		};
		let source = source.clone();

		Some(requests::surface(
			prelude::view()
				.gap(prelude::px(6.))
				.child(requests::row().child(requests::control(label, move || {
					panel.expanded.update(|open| *open = !*open)
				})))
				.child(prelude::when(panel.expanded, move || {
					let mut list_view = prelude::view().gap(prelude::px(10.));

					for review in &reviews {
						list_view =
							list_view.child(card(panel, source.clone(), Rc::new(review.clone())));
					}

					let mut navigation = requests::row()
						.child(requests::control("Refresh reviews", move || list.refetch()));

					if before.is_some() {
						navigation = navigation
							.child(requests::control("Latest reviews", move || panel.latest(None)));
					}

					if let Some(next) = next_before {
						navigation = navigation
							.child(requests::control("Older reviews", move || {
								panel.latest(Some(next))
							}));
					}

					list_view.child(navigation)
				})),
		))
	})
}

fn card(panel: Panel, source: Source, review: Rc<AgentGuardianReviewDto>) -> View {
	let state = match review.status {
		AgentGuardianStatus::InProgress if review.current_process => "In progress",
		AgentGuardianStatus::InProgress => "Current outcome unknown",
		AgentGuardianStatus::Denied => "Denied",
		AgentGuardianStatus::Approved => "Approved",
		AgentGuardianStatus::Aborted => "Aborted",
		AgentGuardianStatus::TimedOut => "Timed out",
	};
	let mut stack = prelude::view()
		.gap(prelude::px(4.))
		.child(requests::heading(format!("{} ({state})", review.action_label)));

	if let Some(level) = &review.risk_level {
		stack = stack.child(requests::note(format!("Risk: {level}")))
	}
	if let Some(value) = &review.user_authorization {
		stack = stack.child(requests::note(format!("Authorization assessed by Codex: {value}")))
	}
	if let Some(submission) = review.submission {
		stack = stack.child(requests::note(match submission {
			AgentGuardianSubmission::Submitted =>
				"Approval submitted. The action’s outcome is unknown.",
			AgentGuardianSubmission::Pending => "Approval is unconfirmed. Decodex will not retry.",
			AgentGuardianSubmission::Rejected => "Approval rejected.",
		}));
	}

	let id = (review.row_id, review.digest.clone());

	stack.child(prelude::dynamic(move || {
		let id = id.clone();

		if panel.inspecting.get().as_ref() != Some(&id) {
			return requests::row()
				.child(requests::control("Review action and findings", move || {
					panel.inspecting.set(Some(id.clone()))
				}));
		}

		let mut result = prelude::view().gap(prelude::px(6.));

		for detail in [
			&review.rationale,
			&review.action_json,
			&review.details_unavailable,
			&review.approval_unavailable,
		]
		.into_iter()
		.flatten()
		{
			result = result.child(requests::copy(detail).selectable(true));
		}

		if review.details_paged {
			result.child(details(panel, source.clone(), review.clone()))
		} else {
			result.child(approval(panel, source.clone(), review.clone(), false))
		}
	}))
}

fn details(panel: Panel, source: Source, review: Rc<AgentGuardianReviewDto>) -> impl IntoElement {
	let position = prelude::signal(Pages::default());
	let work = source.work.clone();
	let row_id = review.row_id;
	let digest = WireText::new(&review.digest).ok();
	let page = prelude::resource(
		move || {
			Some((panel.client.profile.get()?, work.clone(), digest.clone()?, position.get().start))
		},
		move |(profile, work, digest, offset), _| async move {
			crate::background(async move {
				AgentClient::new(profile)
					.guardian_detail(work, row_id, digest, offset)
					.await
					.unwrap_or(AgentGuardianDetailResult::Unavailable)
			})
			.await
		},
	);

	prelude::dynamic(move || {
		let current = position.get();

		if page.loading() {
			return prelude::view().child(requests::note("Loading action details…"));
		}

		let result = page
			.get()
			.filter(|_| page.error().is_none())
			.unwrap_or(AgentGuardianDetailResult::Unavailable);
		let Some((text, next)) = current.read(&review, &result) else {
			return requests::row().child(requests::note(
				"The saved action is incomplete or changed. Refresh reviews to try again.",
			));
		};
		let mut nav = requests::row();

		if !current.prior.is_empty() {
			nav = nav.child(requests::control("Previous details", move || {
				position.update(|p| {
					if let Some(start) = p.prior.pop() {
						p.start = start
					}
				})
			}));
		}

		if let Some(index) = next
			&& let AgentGuardianDetailResult::Available { total_bytes, .. } = result
		{
			nav = nav.child(requests::control("Next details", move || {
				position.update(|p| p.next(index, total_bytes))
			}));
		}

		let mut body = prelude::view()
			.gap(prelude::px(6.))
			.child(requests::note(format!("Action details (page {})", current.prior.len() + 1)))
			.child(requests::copy(text).selectable(true))
			.child(nav);

		if next.is_none() {
			body = body.child(approval(panel, source.clone(), review.clone(), true))
		}

		body
	})
}

fn eligible(review: &AgentGuardianReviewDto, complete: bool) -> bool {
	review.can_approve
		&& review.status == AgentGuardianStatus::Denied
		&& review.approval_unavailable.is_none()
		&& review.details_unavailable.is_none()
		&& !matches!(
			review.submission,
			Some(AgentGuardianSubmission::Submitted | AgentGuardianSubmission::Pending)
		)
		&& if review.details_paged {
			complete
		} else {
			review.action_json.as_ref().is_some_and(|s| !s.trim().is_empty())
		}
}

fn approval(
	panel: Panel,
	source: Source,
	review: Rc<AgentGuardianReviewDto>,
	complete: bool,
) -> View {
	if !eligible(&review, complete) {
		return prelude::view();
	}

	let client = panel.client;
	let id = (review.row_id, review.digest.clone());
	let row_id = review.row_id;
	let attempt = (row_id, review.digest.clone(), review.submission_key.clone());
	let lock = attempt.clone();
	let Some(digest) = WireText::new(&review.digest).ok() else { return prelude::view() };

	prelude::view()
		.gap(prelude::px(4.))
		.child(requests::note("Submitting approval does not rerun this action."))
		.child(
			requests::row().child(
				requests::control("Approve this action", move || {
					if client.busy.get_untracked()
						|| recovery::selected(client).as_ref() != Some(&source)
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
					client.busy.get()
						|| panel.stale.get()
						|| panel.pending.with(|s| s.contains(&lock))
				}),
			),
		)
}

#[cfg(test)]
mod tests {
	use crate::requests::reviews::{
		self, AgentGuardianDetailResult, AgentGuardianReviewDto, AgentGuardianStatus,
		AgentGuardianSubmission, Pages,
	};

	fn denial() -> AgentGuardianReviewDto {
		AgentGuardianReviewDto {
			row_id: 7,
			digest: "current".into(),
			action_label: "Read".into(),
			status: AgentGuardianStatus::Denied,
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
		let page = |offset, total_bytes| AgentGuardianDetailResult::Available {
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

		let changed = AgentGuardianReviewDto { digest: "changed".into(), ..first };

		assert!(pages.read(&changed, &page(3, 6)).is_none());
		assert!(pages.read(&changed, &AgentGuardianDetailResult::Unavailable).is_none());
	}

	#[test]
	fn pending_previous_or_incomplete_actions_never_offer_approval() {
		let mut review = denial();

		assert!(!reviews::eligible(&review, false));
		assert!(reviews::eligible(&review, true));

		review.details_paged = false;

		assert!(!reviews::eligible(&review, true));

		review.action_json = Some("{}".into());

		assert!(reviews::eligible(&review, false));

		for submission in [AgentGuardianSubmission::Pending, AgentGuardianSubmission::Submitted] {
			review.submission = Some(submission);

			assert!(!reviews::eligible(&review, true));
		}

		review.submission = None;
		review.status = AgentGuardianStatus::Approved;

		assert!(!reviews::eligible(&review, true));

		review.status = AgentGuardianStatus::Denied;
		review.can_approve = false;

		assert!(!reviews::eligible(&review, true));
	}
}
