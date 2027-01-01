//! A confirmation belongs to one visible card, account revision and surface.
mod receipt;
mod strip;

pub(crate) use receipt::Submission;

pub(super) use strip::strip;

use std::time::{Duration, Instant};

use nsh_core::prelude::{
	self, AccessibilityRole, Accessible, Interactive, ParentElement, Signal, Styled, View,
};
use time::OffsetDateTime;

use crate::{
	accounts::{
		self, activity,
		activity::Receipt,
		login, muted,
		service::{Controller, Details, State, Surface},
	},
	feedback::{Feedback, Tone},
	motion, overlay, settings,
};
use decodex_protocol::{
	AccountDto, EntityId, EntityRevision, ResetCardDescriptorDto, ResetCardError,
	ResetCardInventoryResult, ResetCardOperationResult, ResetCardOutcome,
};

const WINDOW: Duration = Duration::from_secs(5);
const WARMUP: Duration = Duration::from_secs(20);

impl Details {
	pub(super) fn observe(&mut self, previous: Option<&Self>, now: Instant) {
		let cold = matches!(
			self.cards,
			None | Some(ResetCardInventoryResult::Unavailable {
				error: ResetCardError::ProviderUnavailable
			})
		);

		if self.receipt != Receipt::Unchecked && (self.receipt == Receipt::Unavailable || cold) {
			self.waiting_since = Some(previous.and_then(|d| d.waiting_since).unwrap_or(now));
		} else {
			self.waiting_since = None;
		}
	}

	pub(super) fn warming(&self, now: Instant) -> bool {
		self.waiting_since.is_some_and(|t| now.saturating_duration_since(t) < WARMUP)
	}

	fn dates(&self, row: &AccountDto) -> Option<Vec<ResetCardDescriptorDto>> {
		if let Some(p) = &self.submission
			&& self.showing_progress()
		{
			return Some(p.dates.clone());
		}

		let ResetCardInventoryResult::Available {
			account_id,
			account_revision,
			details_complete: true,
			cards,
			reported_available_count,
			..
		} = self.cards.as_ref()?
		else {
			return None;
		};

		if *account_id != row.account_id || *account_revision != row.account_revision {
			return None;
		}

		let dates = cards
			.iter()
			.map(|c| c.descriptor)
			.filter(|card| !self.receipt.spent(*card))
			.collect::<Vec<_>>();

		(!dates.is_empty() || *reported_available_count == Some(0)).then_some(dates)
	}

	fn loading(&self, now: Instant) -> bool {
		self.receipt == Receipt::Unchecked
			|| (self.warming(now)
				&& matches!(self.receipt, Receipt::Idle | Receipt::Unavailable)
				&& !matches!(self.cards, Some(ResetCardInventoryResult::Available { .. })))
	}

	fn card_phase(&self, card: ResetCardDescriptorDto) -> Option<Phase> {
		self.submission
			.as_ref()
			.and_then(|s| s.phase(card))
			.or_else(|| (self.refused == Some(card)).then_some(Phase::Refused))
	}

	fn notice(&self, opening: bool, now: Instant) -> Option<Feedback> {
		let warn = |message: &'static str| Some(Feedback::new(Tone::Warning, message));

		if self.showing_progress() {
			return None;
		}

		match self.receipt {
			Receipt::Unchecked => return None,
			Receipt::Unconfirmed =>
				return warn(
					"Could not verify the previous reset. Check the account before using another card.",
				),
			Receipt::Known(card, status)
				if !activity::terminal(status) || self.submission.is_some() =>
				return Some(operation_feedback(card, status)),
			_ => {},
		}

		if opening || self.warming(now) {
			return None;
		}
		if self.receipt == Receipt::Unavailable {
			return warn("Could not check the last reset. Check again before using another card.");
		}

		match self.cards {
			Some(ResetCardInventoryResult::Available { details_complete: true, .. }) => None,
			Some(
				ResetCardInventoryResult::Available { .. }
				| ResetCardInventoryResult::ObservationFailed {
					error: ResetCardError::InventoryIncomplete,
					..
				}
				| ResetCardInventoryResult::Unavailable {
					error: ResetCardError::InventoryIncomplete,
				},
			) => warn("The provider returned incomplete card details."),
			_ => warn("Could not load reset cards for this account."),
		}
	}
}

impl Controller {
	pub(super) fn observe_cards(self) {
		self.expire_receipts();

		prelude::effect(move || {
			let Some(armed) = self.armed.get() else { return };
			let valid = self.state.with(|s| {
				s.accounts.iter().any(|r| {
					armed.matches(r, armed.card, armed.surface)
						&& available(s, r, armed.card, now())
				})
			});

			if !valid {
				self.armed.set(None);
			}
		});
	}

	pub(crate) fn cancel_card(self, surface: Surface) -> bool {
		if self.armed.with_untracked(|s| s.as_ref().is_some_and(|a| a.surface == surface)) {
			self.armed.set(None);

			return true;
		}

		false
	}

	fn tap_card(self, row: &AccountDto, card: ResetCardDescriptorDto, surface: Surface) {
		let valid = self.state.with_untracked(|s| {
			s.accounts.iter().any(|r| {
				r.account_id == row.account_id
					&& r.account_revision == row.account_revision
					&& available(s, r, card, now())
			})
		});

		if !valid {
			self.armed.set(None);

			return;
		}

		let instant = Instant::now();

		if self
			.armed
			.get_untracked()
			.is_some_and(|armed| armed.matches(row, card, surface) && armed.active(instant))
		{
			self.armed.set(None);
			self.redeem(row, card);

			return;
		}

		let arm = Confirmation {
			id: row.account_id.clone(),
			revision: row.account_revision,
			card,
			surface,
			until: instant + WINDOW,
		};

		self.armed.set(Some(arm.clone()));
		self.run(async move {
			prelude::timer(WINDOW).await;

			if self.armed.get_untracked().as_ref() == Some(&arm) {
				self.armed.set(None);
			}
		});
	}
}

#[derive(Clone, PartialEq)]
pub(super) struct Confirmation {
	id: EntityId,
	revision: EntityRevision,
	card: ResetCardDescriptorDto,
	surface: Surface,
	until: Instant,
}
impl Confirmation {
	fn matches(&self, row: &AccountDto, card: ResetCardDescriptorDto, surface: Surface) -> bool {
		self.id == row.account_id
			&& self.revision == row.account_revision
			&& self.card == card
			&& self.surface == surface
	}

	fn active(&self, now: Instant) -> bool {
		now < self.until
	}
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
	Available,
	Unavailable,
	Refused,
	Using,
	Waiting,
	Used,
}
impl Phase {
	fn hint(self) -> &'static str {
		match self {
			Self::Available =>
				"Press twice within five seconds to reset limits. This cannot be undone.",
			Self::Unavailable => "This reset card is unavailable.",
			Self::Refused => "Reset declined. This card was not used.",
			Self::Using => "Using reset card…",
			Self::Waiting => "Checking the reset result. No action is needed.",
			Self::Used => "This reset card was used.",
		}
	}
}

pub(super) fn identify(card: ResetCardDescriptorDto, message: &str) -> String {
	let expiry = card
		.expires_at_unix_seconds()
		.and_then(activity::local_date_time)
		.map_or_else(|| "No expiry".to_string(), |d| format!("Expires {d}"));

	format!("Reset card ({expiry})\n{message}")
}

fn available(s: &State, row: &AccountDto, card: ResetCardDescriptorDto, now: i64) -> bool {
	if s.busy
		|| s.review.is_some()
		|| !s.expanded.contains(&row.account_id)
		|| login::account_needs_login(row)
		|| card.expires_at_unix_seconds().is_some_and(|expiry| expiry <= now)
	{
		return false;
	}

	let Some(detail) = s.details.get(&row.account_id) else { return false };

	!detail.blocked(card)
		&& detail.receipt.permits(card)
		&& matches!(&detail.cards,Some(ResetCardInventoryResult::Available{account_id,account_revision,details_complete:true,cards,..})
			if account_id==&row.account_id && *account_revision==row.account_revision && cards.iter().any(|c| c.descriptor==card))
}

fn now() -> i64 {
	OffsetDateTime::now_utc().unix_timestamp()
}

fn operation_feedback(card: ResetCardDescriptorDto, status: ResetCardOperationResult) -> Feedback {
	let selected = match card.expires_at_unix_seconds() {
		None => "The card with no expiry".to_owned(),
		Some(at) => activity::local_date_time(at)
			.map_or_else(|| "The selected card".into(), |d| format!("The card expiring {d}")),
	};

	match status {
		ResetCardOperationResult::Completed { outcome: ResetCardOutcome::NothingToReset } =>
			Feedback::new(Tone::Info, format!("Nothing to reset. {selected} was not used.")),
		ResetCardOperationResult::Completed { outcome: ResetCardOutcome::AlreadyRedeemed } =>
			Feedback::new(
				Tone::Warning,
				format!("{selected} was already used. No other card was used."),
			),
		ResetCardOperationResult::Completed { outcome: ResetCardOutcome::NoCredit } =>
			Feedback::new(Tone::Warning, format!("{selected} was unavailable. No card was used.")),
		ResetCardOperationResult::FailedBeforeEffect { .. } =>
			Feedback::new(Tone::Warning, format!("The reset failed. {selected} was not used.")),
		ResetCardOperationResult::Prepared =>
			Feedback::new(Tone::Info, "The reset request is pending."),
		ResetCardOperationResult::Completed { outcome: ResetCardOutcome::Reset } =>
			Feedback::new(Tone::Success, "Limits reset. Card used."),
		_ => Feedback::new(
			Tone::Warning,
			"The reset is unconfirmed. Check the account before trying again.",
		),
	}
}

fn chip(
	c: Controller,
	row: &AccountDto,
	card: ResetCardDescriptorDto,
	surface: Surface,
	phase: Phase,
	reveal: impl Fn() -> bool + Copy + 'static,
) -> View {
	let enabled = phase == Phase::Available;
	let busy = matches!(phase, Phase::Using | Phase::Waiting | Phase::Used);
	let (date, expiry) = card_expiry(card);
	let seconds = confirmation_seconds(c, row, card, surface);
	let armed = move || seconds.get() > 0;
	let title = format!("Reset card for {} ({expiry})", row.alias.as_str());
	let help = move || {
		if armed() { "Press again to reset limits. Press Esc to cancel." } else { phase.hint() }
	};
	let caption = format!("Confirm reset for {} ({expiry})", row.alias.as_str());
	let tip = move || format!("{expiry}. {}", help());
	let compact = surface == Surface::Menu;
	let row = row.clone();
	let button = prelude::view()
		.flex_none()
		.h(move || prelude::px(settings::control_size(if compact { 20. } else { 24. })))
		.px(prelude::px(if compact { 5. } else { 8. }))
		.min_w(prelude::px(87.))
		.rounded(prelude::px(6.))
		.role(AccessibilityRole::Button)
		.label(move || {
			if armed() {
				caption.clone()
			} else if busy || phase == Phase::Refused {
				format!("{title}. {}", phase.hint())
			} else {
				title.clone()
			}
		})
		.accessibility_description(help)
		.focusable(enabled)
		.disabled(!enabled)
		.cursor_pointer()
		.border_1()
		.border_color(move || {
			if armed() {
				prelude::rgba((accounts::warning() << 8) | 0xb0)
			} else {
				prelude::rgba(accounts::tint())
			}
		})
		.bg(move || {
			if armed() {
				prelude::rgba((accounts::warning() << 8) | 0x1c)
			} else {
				prelude::rgba(0)
			}
		})
		.opacity(if enabled || busy { 1_f32 } else { 0.52 })
		.hover(|v| v.bg(prelude::rgba(accounts::tint())))
		.focus_visible(|v| v.border_color(prelude::rgb(accounts::accent())))
		.justify_center()
		.items_center()
		.child(
			accounts::note(date)
				.text_size(prelude::px(11.))
				.number_of_lines(1)
				.opacity(move || if armed() || busy { 0. } else { 1_f32 }),
		)
		.child({
			let overlay = prelude::view()
				.absolute()
				.inset_0()
				.flex_row()
				.gap(prelude::px(4.))
				.items_center()
				.justify_center();
			let overlay = match phase {
				Phase::Using | Phase::Waiting => overlay.child(
					motion::loading(phase.hint(), accounts::accent()).size(prelude::px(11.)),
				),
				Phase::Used => overlay.child(
					prelude::text("✓")
						.text_size(prelude::px(11.))
						.text_color(prelude::rgb(accounts::accent()))
						.w(prelude::px(11.)),
				),
				_ => overlay,
			};

			overlay.child(
				prelude::text(move || {
					if phase == Phase::Used {
						"Used".into()
					} else if phase == Phase::Using {
						"Using…".into()
					} else if phase == Phase::Waiting {
						"Wait…".into()
					} else if armed() {
						format!("Confirm ({}s)", seconds.get())
					} else {
						String::new()
					}
				})
				.number_of_lines(1)
				.text_color(prelude::rgb(if busy {
					accounts::accent()
				} else {
					accounts::warning()
				}))
				.text_size(prelude::px(11.)),
			)
		})
		.on_focus(move || {
			reveal();
		})
		.on_press(move || {
			if !reveal() {
				c.tap_card(&row, card, surface)
			}
		});

	prelude::view().flex_none().tooltip(overlay::hint(tip)).child(button)
}

fn card_expiry(card: ResetCardDescriptorDto) -> (String, String) {
	let date = card.expires_at_unix_seconds().map_or_else(
		|| "No expiry".into(),
		|t| activity::local_date_time(t).unwrap_or_else(|| "Unknown expiry".into()),
	);
	let expiry = if card.expires_at_unix_seconds().is_some() {
		format!("Expires {date}")
	} else {
		date.clone()
	};

	(date, expiry)
}

fn confirmation_seconds(
	c: Controller,
	row: &AccountDto,
	card: ResetCardDescriptorDto,
	surface: Surface,
) -> Signal<u64> {
	let selected = row.clone();
	let deadline = prelude::computed(move || {
		c.armed
			.with(|p| p.as_ref().filter(|a| a.matches(&selected, card, surface)).map(|a| a.until))
	});
	let seconds = prelude::signal(0_u64);

	prelude::effect(move || {
		let Some(until) = deadline.get() else {
			seconds.set(0);

			return;
		};
		let remaining = until.saturating_duration_since(Instant::now());

		seconds.set(remaining.as_secs_f32().ceil() as u64);

		prelude::spawn(async move {
			while deadline.get_untracked() == Some(until) {
				let left = until.saturating_duration_since(Instant::now());
				let ticks = left.as_secs_f32().ceil() as u64;

				seconds.set(ticks);

				if ticks == 0 {
					break;
				}

				prelude::timer(left - Duration::from_secs(ticks - 1)).await;
			}
		});
	});

	seconds
}

#[cfg(test)] pub(super) mod checks;

#[cfg(test)]
mod tests {
	use crate::accounts::cards::{
		Confirmation, Details, Duration, EntityId, EntityRevision, Instant, Receipt,
		ResetCardDescriptorDto, ResetCardError, ResetCardInventoryResult, Surface, WARMUP, WINDOW,
	};
	use decodex_protocol::{ResetCardOperationResult, ResetCardOutcome};

	#[test]
	fn cold_inventory_retries_until_the_original_deadline_and_hides_stale_menu_warnings() {
		let start = Instant::now();
		let mut first = Details {
			cards: Some(ResetCardInventoryResult::Unavailable {
				error: ResetCardError::ProviderUnavailable,
			}),
			receipt: Receipt::Idle,
			..Default::default()
		};

		first.observe(None, start);

		assert!(first.loading(start));

		let mut next = first.clone();

		next.observe(Some(&first), start + Duration::from_secs(18));

		assert!(next.notice(false, start + Duration::from_secs(19)).is_none());
		assert!(!next.loading(start + WARMUP));
		assert!(next.notice(false, start + WARMUP).is_some());
		assert!(next.notice(true, start + WARMUP).is_none());

		next.receipt = Receipt::Unconfirmed;

		assert!(!next.loading(start));
		assert!(next.notice(true, start).is_some());

		next.cards = Some(ResetCardInventoryResult::Unavailable {
			error: ResetCardError::InventoryIncomplete,
		});
		next.receipt = Receipt::Idle;

		next.observe(Some(&first), start + Duration::from_secs(3));

		assert!(!next.warming(start + Duration::from_secs(3)));
		assert!(
			next.notice(false, start + Duration::from_secs(3)).unwrap().text.contains("incomplete")
		);
	}

	#[test]
	fn unknown_status_blocks_every_card_and_stale_inventory_cannot_reuse_a_spent_card() {
		let card = ResetCardDescriptorDto::new(10, 20).unwrap();
		let other = ResetCardDescriptorDto::new(11, 20).unwrap();

		for state in [
			Receipt::Unchecked,
			Receipt::Unavailable,
			Receipt::Unconfirmed,
			Receipt::Known(card, ResetCardOperationResult::EffectAmbiguous),
			Receipt::Known(card, ResetCardOperationResult::Prepared),
		] {
			assert!(!state.permits(card));
			assert!(!state.permits(other));
		}
		for outcome in [ResetCardOutcome::Reset, ResetCardOutcome::AlreadyRedeemed] {
			let receipt = Receipt::Known(card, ResetCardOperationResult::Completed { outcome });

			assert!(receipt.spent(card));
			assert!(!receipt.spent(other));
			assert!(!receipt.permits(card));
			assert!(receipt.permits(other));
		}

		assert!(Receipt::Idle.permits(card));
	}

	#[test]
	fn confirmation_expires_at_five_seconds_even_before_the_next_frame() {
		let start = Instant::now();
		let selected = Confirmation {
			id: EntityId::new("test").unwrap(),
			revision: EntityRevision(1),
			card: ResetCardDescriptorDto::new(10, 20).unwrap(),
			surface: Surface::Settings,
			until: start + WINDOW,
		};

		assert!(selected.active(start + Duration::from_millis(4_999)));
		assert!(!selected.active(start + Duration::from_secs(5)));
	}
}
