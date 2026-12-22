//! A confirmation belongs to one visible card, account revision and surface.
use super::{
	accent,
	activity::{Receipt, local_date_time, reset_message},
	login::account_needs_login,
	muted, note,
	service::{Controller, Details, State, Surface},
	tint, warning,
};
use decodex_protocol::{
	AccountDto, EntityId, EntityRevision, ResetCardDescriptorDto as Card, ResetCardError,
	ResetCardInventoryResult as Inventory,
};
use nsh_core::prelude::{
	AccessibilityRole, Accessible, Element, Interactive, ParentElement, Styled, View, computed,
	effect, px, rgb, rgba, signal, spawn, text, timer, view,
};
use std::time::{Duration, Instant};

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

	fn loading(&self, now: Instant) -> bool {
		self.receipt == Receipt::Unchecked
			|| (self.warming(now)
				&& matches!(self.receipt, Receipt::Idle | Receipt::Unavailable)
				&& !matches!(self.cards, Some(Inventory::Available { .. })))
	}

	fn notice(&self, opening: bool, now: Instant) -> Option<&'static str> {
		match self.receipt {
			Receipt::Unchecked => return None,
			Receipt::Unconfirmed => return Some(reset_message(None)),
			Receipt::Known(_, status) => return Some(reset_message(Some(status))),
			Receipt::Idle | Receipt::Unavailable => {},
		}
		if opening || self.warming(now) {
			return None;
		}
		if self.receipt == Receipt::Unavailable {
			return Some("Could not check the last reset. Check again before using another card.");
		}
		match self.cards {
			Some(Inventory::Available { details_complete: true, .. }) => None,
			Some(
				Inventory::Available { .. }
				| Inventory::ObservationFailed { error: ResetCardError::InventoryIncomplete, .. }
				| Inventory::Unavailable { error: ResetCardError::InventoryIncomplete },
			) => Some("The provider returned incomplete card details."),
			_ => Some("Could not load reset cards for this account."),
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
	detail.receipt.permits(card)
		&& matches!(&detail.cards,Some(Inventory::Available{account_id,account_revision,details_complete:true,cards,..})
			if account_id==&row.account_id && *account_revision==row.account_revision && cards.iter().any(|c| c.descriptor==card))
}

fn now() -> i64 {
	time::OffsetDateTime::now_utc().unix_timestamp()
}

impl Controller {
	pub(super) fn observe_cards(self) {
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
	Using,
	Used,
}

impl Phase {
	fn hint(self) -> &'static str {
		match self {
			Self::Available =>
				"Press the same card twice within five seconds to use it. You cannot undo this action.",
			Self::Unavailable => "This reset card is unavailable.",
			Self::Using => "Using reset card…",
			Self::Used => "This reset card was used.",
		}
	}
}

fn chip(c: Controller, row: &AccountDto, card: Card, surface: Surface, phase: Phase) -> View {
	let enabled = phase == Phase::Available;
	let busy = matches!(phase, Phase::Using | Phase::Used);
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
			loop {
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
	let tip = format!("{expiry}. {}", phase.hint());
	let row = row.clone();
	view()
		.flex_none()
		.h(px(20.))
		.px(px(4.))
		.min_w(px(83.))
		.rounded(px(6.))
		.role(AccessibilityRole::Button)
		.label(move || if armed() { format!("Use reset card ({expiry})") } else { title.clone() })
		.accessibility_description(phase.hint())
		.tooltip(super::hint(tip))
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
			note(date).number_of_lines(1).opacity(move || if armed() || busy { 0. } else { 1_f32 }),
		)
		.child(
			view().absolute().inset_0().items_center().justify_center().child(
				text(move || {
					if phase == Phase::Used {
						"✓ Used".into()
					} else if phase == Phase::Using {
						"Using…".into()
					} else if armed() {
						format!("Use card ({}s)", seconds.get())
					} else {
						String::new()
					}
				})
				.number_of_lines(1)
				.text_color(rgb(if busy { accent() } else { warning() }))
				.text_size(px(11.5)),
			),
		)
		.on_press(move || c.tap_card(&row, card, surface))
}

pub(super) fn append(
	mut body: View,
	c: Controller,
	s: &State,
	row: &AccountDto,
	detail: &Details,
	compact: bool,
) -> View {
	if let Some(Inventory::Available {
		account_id,
		account_revision,
		details_complete: true,
		cards,
		..
	}) = &detail.cards
		&& account_id == &row.account_id
		&& *account_revision == row.account_revision
		&& !cards.is_empty()
	{
		let surface = if compact { Surface::Menu } else { Surface::Settings };
		let now = now();
		let strip =
			view().flex_row().gap(px(8.)).items_center().children(cards.iter().map(|item| {
				let card = item.descriptor;
				let phase = if detail.receipt.spent(card) {
					Phase::Used
				} else if s.target.as_ref() == Some(&row.account_id) && s.resetting == Some(card) {
					Phase::Using
				} else if available(s, row, card, now) {
					Phase::Available
				} else {
					Phase::Unavailable
				};
				chip(c, row, card, surface, phase)
			}));
		body = body.child(if compact {
			view()
				.w_full()
				.min_w_0()
				.h(px(26.))
				.child(crate::motion::scroll().horizontal().child(strip))
		} else {
			let caption = view()
				.flex_row()
				.items_center()
				.gap(px(4.))
				.child(crate::icon("reset-cards", 12., muted))
				.child(note("Reset card expiry"));
			view()
				.flex_row()
				.flex_wrap()
				.items_center()
				.gap(px(8.))
				.child(caption)
				.child(strip.min_w_0().flex_shrink(1.).flex_wrap())
		});
	} else if detail.loading(Instant::now()) && !account_needs_login(row) {
		body = body.child(
			view()
				.h(px(if compact { 26. } else { 20. }))
				.justify_center()
				.child(note("Checking reset cards…")),
		);
	}
	if let Some(message) = detail.notice(compact && s.opening_menu, Instant::now())
		&& !(s.target.as_ref() == Some(&row.account_id)
			&& (s.resetting.is_some() || s.message.as_deref() == Some(message)))
	{
		body = body.child(note(message).selectable(true));
	}
	body
}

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
		assert!(next.notice(false, start + Duration::from_secs(3)).unwrap().contains("incomplete"));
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
