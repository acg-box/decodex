//! A confirmation belongs to one visible card, account revision and surface.
mod receipt;
mod strip;
use super::{
	accent,
	activity::{Receipt, local_date_time, terminal},
	login::account_needs_login,
	muted, note,
	service::{Controller, Details, State, Surface},
	tint, warning,
};
use crate::feedback::{Feedback, Tone};
use decodex_protocol::{
	AccountDto, EntityId, EntityRevision, ResetCardDescriptorDto as Card, ResetCardError,
	ResetCardInventoryResult as Inventory, ResetCardOperationResult as Operation, ResetCardOutcome,
};
use nsh_core::prelude::{
	AccessibilityRole, Accessible, Interactive, ParentElement, Styled, View, computed, effect, px,
	rgb, rgba, signal, spawn, text, timer, view,
};
pub(crate) use receipt::Submission;
use std::time::{Duration, Instant};
pub(super) use strip::strip;

const WINDOW: Duration = Duration::from_secs(5);
const WARMUP: Duration = Duration::from_secs(20);
impl Details {
	pub(super) fn observe(&mut self, previous: Option<&Self>, now: Instant) {
		let cold = matches!(
			self.cards,
			None | Some(Inventory::Unavailable { error: ResetCardError::ProviderUnavailable })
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

	fn dates(&self, row: &AccountDto) -> Option<Vec<Card>> {
		if let Some(p) = &self.submission
			&& self.showing_progress()
		{
			return Some(p.dates.clone());
		}
		let Inventory::Available {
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
				&& !matches!(self.cards, Some(Inventory::Available { .. })))
	}

	fn card_phase(&self, card: Card) -> Option<Phase> {
		self.submission
			.as_ref()
			.and_then(|s| s.phase(card))
			.or_else(|| (self.refused == Some(card)).then_some(Phase::Refused))
	}

	fn notice(&self, opening: bool, now: Instant) -> Option<Feedback> {
		let warning = |message: &'static str| Some(Feedback::new(Tone::Warning, message));
		if self.showing_progress() {
			return None;
		}
		match self.receipt {
			Receipt::Unchecked => return None,
			Receipt::Unconfirmed =>
				return warning(
					"Could not verify the previous reset. Check the account before using another card.",
				),
			Receipt::Known(card, status) if !terminal(status) || self.submission.is_some() =>
				return Some(operation_feedback(card, status)),
			_ => {},
		}
		if opening || self.warming(now) {
			return None;
		}
		if self.receipt == Receipt::Unavailable {
			return warning(
				"Could not check the last reset. Check again before using another card.",
			);
		}
		match self.cards {
			Some(Inventory::Available { details_complete: true, .. }) => None,
			Some(
				Inventory::Available { .. }
				| Inventory::ObservationFailed { error: ResetCardError::InventoryIncomplete, .. }
				| Inventory::Unavailable { error: ResetCardError::InventoryIncomplete },
			) => warning("The provider returned incomplete card details."),
			_ => warning("Could not load reset cards for this account."),
		}
	}
}

#[derive(Clone, PartialEq)]
pub(super) struct Confirmation {
	id: EntityId,
	revision: EntityRevision,
	card: Card,
	surface: Surface,
	until: Instant,
}

impl Confirmation {
	fn matches(&self, row: &AccountDto, card: Card, surface: Surface) -> bool {
		self.id == row.account_id
			&& self.revision == row.account_revision
			&& self.card == card
			&& self.surface == surface
	}

	fn active(&self, now: Instant) -> bool {
		now < self.until
	}
}

fn available(s: &State, row: &AccountDto, card: Card, now: i64) -> bool {
	if s.busy
		|| s.review.is_some()
		|| !s.expanded.contains(&row.account_id)
		|| account_needs_login(row)
		|| card.expires_at_unix_seconds().is_some_and(|expiry| expiry <= now)
	{
		return false;
	}
	let Some(detail) = s.details.get(&row.account_id) else { return false };
	!detail.blocked(card)
		&& detail.receipt.permits(card)
		&& matches!(&detail.cards,Some(Inventory::Available{account_id,account_revision,details_complete:true,cards,..})
			if account_id==&row.account_id && *account_revision==row.account_revision && cards.iter().any(|c| c.descriptor==card))
}

fn now() -> i64 {
	time::OffsetDateTime::now_utc().unix_timestamp()
}

impl Controller {
	pub(super) fn observe_cards(self) {
		self.expire_receipts();
		effect(move || {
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

	fn tap_card(self, row: &AccountDto, card: Card, surface: Surface) {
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
			timer(WINDOW).await;
			if self.armed.get_untracked().as_ref() == Some(&arm) {
				self.armed.set(None);
			}
		});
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

fn operation_feedback(card: Card, status: Operation) -> Feedback {
	let selected = match card.expires_at_unix_seconds() {
		None => "The card with no expiry".to_owned(),
		Some(at) => local_date_time(at)
			.map_or_else(|| "The selected card".into(), |d| format!("The card expiring {d}")),
	};
	match status {
		Operation::Completed { outcome: ResetCardOutcome::NothingToReset } =>
			Feedback::new(Tone::Info, format!("Nothing to reset. {selected} was not used.")),
		Operation::Completed { outcome: ResetCardOutcome::AlreadyRedeemed } => Feedback::new(
			Tone::Warning,
			format!("{selected} was already used. No other card was used."),
		),
		Operation::Completed { outcome: ResetCardOutcome::NoCredit } =>
			Feedback::new(Tone::Warning, format!("{selected} was unavailable. No card was used.")),
		Operation::FailedBeforeEffect { .. } =>
			Feedback::new(Tone::Warning, format!("The reset failed. {selected} was not used.")),
		Operation::Prepared => Feedback::new(Tone::Info, "The reset request is pending."),
		Operation::Completed { outcome: ResetCardOutcome::Reset } =>
			Feedback::new(Tone::Success, "Limits reset. Card used."),
		_ => Feedback::new(
			Tone::Warning,
			"The reset is unconfirmed. Check the account before trying again.",
		),
	}
}

pub(super) fn identify(card: Card, message: &str) -> String {
	let expiry = card
		.expires_at_unix_seconds()
		.and_then(local_date_time)
		.map_or_else(|| "No expiry".to_string(), |d| format!("Expires {d}"));
	format!("Reset card ({expiry})\n{message}")
}

fn chip(
	c: Controller,
	row: &AccountDto,
	card: Card,
	surface: Surface,
	phase: Phase,
	reveal: impl Fn() -> bool + Copy + 'static,
) -> View {
	let enabled = phase == Phase::Available;
	let busy = matches!(phase, Phase::Using | Phase::Waiting | Phase::Used);
	let date = card.expires_at_unix_seconds().map_or_else(
		|| "No expiry".into(),
		|t| local_date_time(t).unwrap_or_else(|| "Unknown expiry".into()),
	);
	let selected = row.clone();
	let deadline = computed(move || {
		c.armed
			.with(|p| p.as_ref().filter(|a| a.matches(&selected, card, surface)).map(|a| a.until))
	});
	let seconds = signal(0_u64);
	effect(move || {
		let Some(until) = deadline.get() else {
			seconds.set(0);
			return;
		};
		let remaining = until.saturating_duration_since(Instant::now());
		seconds.set(remaining.as_secs_f32().ceil() as u64);
		spawn(async move {
			while deadline.get_untracked() == Some(until) {
				let left = until.saturating_duration_since(Instant::now());
				let ticks = left.as_secs_f32().ceil() as u64;
				seconds.set(ticks);
				if ticks == 0 {
					break;
				}
				timer(left - Duration::from_secs(ticks - 1)).await;
			}
		});
	});
	let armed = move || seconds.get() > 0;
	let expiry = if card.expires_at_unix_seconds().is_some() {
		format!("Expires {date}")
	} else {
		date.clone()
	};
	let title = format!("Reset card for {} ({expiry})", row.alias.as_str());
	let help = move || {
		if armed() { "Press again to reset limits. Press Esc to cancel." } else { phase.hint() }
	};
	let caption = format!("Confirm reset for {} ({expiry})", row.alias.as_str());
	let tip = move || format!("{expiry}. {}", help());
	let compact = surface == Surface::Menu;
	let row = row.clone();
	let button = view()
		.flex_none()
		.h(move || px(crate::settings::control_size(if compact { 20. } else { 24. })))
		.px(px(if compact { 5. } else { 8. }))
		.min_w(px(87.))
		.rounded(px(6.))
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
		.border_color(move || if armed() { rgba((warning() << 8) | 0xb0) } else { rgba(tint()) })
		.bg(move || if armed() { rgba((warning() << 8) | 0x1c) } else { rgba(0) })
		.opacity(if enabled || busy { 1_f32 } else { 0.52 })
		.hover(|v| v.bg(rgba(tint())))
		.focus_visible(|v| v.border_color(rgb(accent())))
		.justify_center()
		.items_center()
		.child(
			note(date)
				.text_size(px(11.))
				.number_of_lines(1)
				.opacity(move || if armed() || busy { 0. } else { 1_f32 }),
		)
		.child({
			let overlay =
				view().absolute().inset_0().flex_row().gap(px(4.)).items_center().justify_center();
			let overlay = match phase {
				Phase::Using | Phase::Waiting =>
					overlay.child(crate::motion::loading(phase.hint(), accent()).size(px(11.))),
				Phase::Used =>
					overlay.child(text("✓").text_size(px(11.)).text_color(rgb(accent())).w(px(11.))),
				_ => overlay,
			};
			overlay.child(
				text(move || {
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
				.text_color(rgb(if busy { accent() } else { warning() }))
				.text_size(px(11.)),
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
	view().flex_none().tooltip(super::hint(tip)).child(button)
}

#[cfg(test)] pub(super) mod checks;

#[cfg(test)]
mod tests {
	use super::*;
	use decodex_protocol::{ResetCardOperationResult as Operation, ResetCardOutcome};

	#[test]
	fn cold_inventory_retries_until_the_original_deadline_and_hides_stale_menu_warnings() {
		let start = Instant::now();
		let mut first = Details {
			cards: Some(Inventory::Unavailable { error: ResetCardError::ProviderUnavailable }),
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
		next.cards = Some(Inventory::Unavailable { error: ResetCardError::InventoryIncomplete });
		next.receipt = Receipt::Idle;
		next.observe(Some(&first), start + Duration::from_secs(3));
		assert!(!next.warming(start + Duration::from_secs(3)));
		assert!(
			next.notice(false, start + Duration::from_secs(3)).unwrap().text.contains("incomplete")
		);
	}

	#[test]
	fn unknown_status_blocks_every_card_and_stale_inventory_cannot_reuse_a_spent_card() {
		let card = Card::new(10, 20).unwrap();
		let other = Card::new(11, 20).unwrap();
		for state in [
			Receipt::Unchecked,
			Receipt::Unavailable,
			Receipt::Unconfirmed,
			Receipt::Known(card, Operation::EffectAmbiguous),
			Receipt::Known(card, Operation::Prepared),
		] {
			assert!(!state.permits(card));
			assert!(!state.permits(other));
		}
		for outcome in [ResetCardOutcome::Reset, ResetCardOutcome::AlreadyRedeemed] {
			let receipt = Receipt::Known(card, Operation::Completed { outcome });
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
			card: Card::new(10, 20).unwrap(),
			surface: Surface::Settings,
			until: start + WINDOW,
		};
		assert!(selected.active(start + Duration::from_millis(4999)));
		assert!(!selected.active(start + Duration::from_secs(5)));
	}
}
