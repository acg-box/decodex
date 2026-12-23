//! Keep the selected slot through service readback. A saved layout never grants eligibility.
use super::{Card, Controller, Details, Inventory, Operation, Receipt, ResetCardOutcome};
use decodex_protocol::{AccountDto, AccountQuotaWindowDto, IdempotencyKey};
use nsh_core::prelude::{computed, effect, spawn, timer};
use std::time::{Duration, Instant};

const HOLD: Duration = Duration::from_millis(1200);

#[derive(Clone, PartialEq)]
pub(crate) struct Submission {
	key: IdempotencyKey,
	pub(super) card: Card,
	pub(super) dates: Vec<Card>,
	before: [AccountQuotaWindowDto; 2],
	state: State,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum State {
	Using,
	Waiting,
	Used(Instant),
	Feedback(Instant),
}

impl Submission {
	fn until(&self) -> Option<Instant> {
		match self.state {
			State::Used(at) => Some(at + HOLD),
			State::Feedback(at) => Some(at + Duration::from_secs(5)),
			_ => None,
		}
	}

	pub(super) fn phase(&self, card: Card) -> Option<super::Phase> {
		if card != self.card {
			return None;
		}
		Some(match self.state {
			State::Using => super::Phase::Using,
			State::Waiting => super::Phase::Waiting,
			State::Used(_) => super::Phase::Used,
			State::Feedback(_) => return None,
		})
	}

	pub(in crate::accounts) fn fill(&self, minutes: u32) -> Option<(Instant, u8)> {
		let State::Used(at) = self.state else { return None };
		let prior = self.before.iter().find(|q| q.duration_minutes == minutes)?;
		let decodex_protocol::AccountQuotaStateDto::Current { used_percent, .. } = prior.result
		else {
			return None;
		};
		Some((at, 100u8.saturating_sub(used_percent)))
	}
}

impl Details {
	pub(in crate::accounts) fn submit(
		&mut self,
		row: &AccountDto,
		card: Card,
		key: IdempotencyKey,
	) {
		self.submission = Some(Submission {
			key,
			card,
			dates: self.dates(row).unwrap_or_default(),
			before: super::super::activity::windows(row, Some(self)),
			state: State::Using,
		});
		self.receipt = Receipt::Unchecked;
	}

	pub(in crate::accounts) fn checking_reset(&self) -> bool {
		self.submission.as_ref().is_some_and(|p| matches!(p.state, State::Using | State::Waiting))
	}

	pub(super) fn showing_progress(&self) -> bool {
		self.submission.as_ref().is_some_and(|p| !matches!(p.state, State::Feedback(_)))
	}

	pub(super) fn blocked(&self, card: Card) -> bool {
		self.refused == Some(card) || self.checking_reset()
	}

	pub(in crate::accounts) fn reconcile(
		&mut self,
		previous: Option<&Self>,
		key: Option<&IdempotencyKey>,
		now: Instant,
	) {
		let Some(previous) = previous else { return };
		if !matches!(self.cards, Some(Inventory::Available { details_complete: true, .. })) {
			self.refused = previous.refused;
		}
		let Some(prior) = &previous.submission else { return };
		if let Some(until) = prior.until() {
			if now < until
				&& (matches!(prior.state, State::Used(_))
					|| (self.receipt == previous.receipt
						&& key == Some(&prior.key)
						&& self.refused == previous.refused))
			{
				self.submission = Some(prior.clone());
			}
			return;
		}
		let Receipt::Known(card, result) = self.receipt else { return };
		if key != Some(&prior.key) || card != prior.card {
			return;
		}
		let state = match result {
			Operation::Prepared => State::Waiting,
			Operation::Completed { outcome: ResetCardOutcome::Reset } => State::Used(now),
			Operation::Completed { outcome: ResetCardOutcome::NoCredit } => {
				self.refused = Some(card);
				State::Feedback(now)
			},
			Operation::Completed { .. } | Operation::FailedBeforeEffect { .. } =>
				State::Feedback(now),
			_ => return,
		};
		self.submission = Some(Submission { state, ..prior.clone() });
	}
}

impl Controller {
	pub(super) fn expire_receipts(self) {
		let next = computed(move || {
			self.state
				.with(|s| s.details.values().filter_map(|d| d.submission.as_ref()?.until()).min())
		});
		effect(move || {
			let Some(end) = next.get() else { return };
			spawn(async move {
				timer(end.saturating_duration_since(Instant::now())).await;
				self.state.update(|s| {
					for detail in s.details.values_mut() {
						if detail
							.submission
							.as_ref()
							.and_then(Submission::until)
							.is_some_and(|until| until <= end)
						{
							detail.submission = None;
						}
					}
				});
			});
		});
	}
}
