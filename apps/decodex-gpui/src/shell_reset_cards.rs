//! Inline account Reset Cards. The service owns receipts and recovery.
#[cfg(target_os = "macos")]
#[path = "reset_card_journal.rs"]
mod journal;
#[path = "menu_reset_card_strip.rs"] mod menu_strip;

#[cfg(target_os = "macos")] use std::path::PathBuf;
use std::{
	cell::Cell,
	collections::HashMap,
	future::Future,
	sync::mpsc::{self, Receiver},
	time::{Duration, Instant},
};

use gpui::{
	self, AnyElement, Context, Div, InteractiveElement as _, IntoElement, KeyDownEvent,
	ParentElement as _, Rgba, Role, SharedString, Stateful, StatefulInteractiveElement as _,
	Styled as _, prelude::FluentBuilder as _,
};
use time::OffsetDateTime;
use tokio::runtime::Builder;

use crate::{
	accounts,
	shell::{
		self, Destination, Shell, WB_TEXT_MUTED, account_feedback,
		quota_meter::{self, ResetFill},
		workspace_symbols::{self, Symbol},
	},
	ui_feedback::{self, Feedback, Tone},
	ui_loading,
	ui_motion::{HintArea, HoverHint as _},
	ui_theme::{
		self, ColorScheme, PROCESS_ICON_SIZE, SETTINGS_HELP_SIZE, TEXT, TEXT_MUTED, WARNING,
		typography,
	},
};
#[cfg(any(test, feature = "visual-capture"))] use decodex_protocol::ResetCardObservationDto;
use decodex_protocol::{
	AccountDto, AccountQuotaStateDto, AccountQuotaWindowDto, AccountResetCardOperationResult,
	ClientProfile, EntityId, EntityRevision, IdempotencyKey, ResetCardClient,
	ResetCardConsumeResponse, ResetCardDescriptorDto, ResetCardError, ResetCardInventoryResult,
	ResetCardOperationResult, ResetCardOutcome,
};
use menu_strip::{Chip, Strip};

const CONFIRMATION_WINDOW: Duration = Duration::from_secs(5);
const INVENTORY_WARMUP: Duration = Duration::from_secs(20);
const INVENTORY_WARMUP_RETRY: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(super) struct ResetCardsPanel {
	pub(super) profile: Option<ClientProfile>,
	#[cfg(target_os = "macos")]
	recovery: Option<gpui::Task<()>>,
	rows: HashMap<EntityId, CardRow>,
	confirmation: Option<Confirmation>,
	updates: Option<Receiver<(EntityId, Update)>>,
	working: Option<ResetWork>,
	fills: HashMap<EntityId, ResetFill>,
}
impl ResetCardsPanel {
	fn permits_confirmation(&self, account: &EntityId) -> bool {
		match &self.working {
			Some(ResetWork::Consume) => false,
			Some(ResetWork::Read { account: reading, .. }) => reading != account,
			None => true,
		}
	}

	pub(super) fn cancel_confirmation(&mut self) -> bool {
		self.confirmation.take().is_some()
	}

	pub(super) fn cancel_confirmation_for(&mut self, account: &EntityId) -> bool {
		self.confirmation.take_if(|c| &c.account == account).is_some()
	}

	/// Keep active operations discoverable when the card strip is folded away.
	pub(super) fn summary_feedback(&self, account: &EntityId) -> Option<Feedback> {
		self.rows.get(account)?.action_feedback()
	}

	pub(super) fn recheck_menu_warnings(&mut self) {
		// Keep the card and quota snapshot while its warning waits for a fresh reply.
		for (account, row) in &mut self.rows {
			if row.availability_warning().is_some() {
				row.checked = None;

				if let Some(ResetWork::Read { account: reading, obsolete_warning }) =
					&mut self.working
					&& reading == account
				{
					*obsolete_warning = true;
				}
			}
		}
	}
}

#[cfg(any(test, feature = "visual-capture"))]
impl ResetCardsPanel {
	pub(super) fn seed_visual(&mut self, accounts: &[AccountDto]) {
		for account in accounts.iter().take(2) {
			self.rows.insert(
				account.account_id.clone(),
				CardRow {
					inventory: Some(ResetCardInventoryResult::Available {
						account_id: account.account_id.clone(),
						account_revision: account.account_revision,
						reported_available_count: Some(2),
						details_complete: true,
						cards: vec![
							ResetCardObservationDto {
								descriptor: ResetCardDescriptorDto::new(1, 4_102_444_800)
									.expect("fixture card"),
							},
							ResetCardObservationDto {
								descriptor: ResetCardDescriptorDto::new(2, 4_105_123_200)
									.expect("fixture card"),
							},
						],
						five_hour_quota: account.five_hour_quota,
						seven_day_quota: account.seven_day_quota,
					}),
					source_revision: Some(account.account_revision),
					checked: Some(Instant::now()),
					..Default::default()
				},
			);
		}
	}
}

#[derive(Clone, Copy)]
pub(super) struct MenuPalette {
	pub(super) primary: Rgba,
	pub(super) secondary: Rgba,
	pub(super) date: Rgba,
	pub(super) accent: Rgba,
	pub(super) warning: Rgba,
}
impl MenuPalette {
	fn settings() -> Self {
		Self {
			primary: ui_theme::rgb(TEXT),
			secondary: ui_theme::rgb(TEXT_MUTED),
			date: ui_theme::rgb(WARNING),
			accent: ColorScheme::current().usage_chart_ink(),
			warning: ui_theme::rgb(WARNING),
		}
	}

	fn frame(self, slot: Stateful<Div>) -> Stateful<Div> {
		slot.rounded(gpui::px(6.))
			.border_1()
			.border_color(self.primary.opacity(if self.primary.r > 0.5 { 0.15 } else { 0.18 }))
			.bg(self.primary.opacity(0.))
	}

	fn button(self, slot: Stateful<Div>, armed: bool, enabled: bool) -> Stateful<Div> {
		let dark = self.primary.r > 0.5;

		self.frame(slot)
			.role(Role::Button)
			.text_color(self.date)
			.when(armed, |b| {
				b.text_color(self.warning)
					.bg(self.warning.opacity(if dark { 0.12 } else { 0.09 }))
					.border_color(self.warning.opacity(if dark { 0.72 } else { 0.62 }))
			})
			.opacity(if enabled || armed { 1. } else { 0.55 })
			.when(enabled, |b| {
				b.cursor_pointer()
					.active(|s| s.opacity(0.76))
					.focus_visible(move |s| s.border_color(self.accent))
			})
	}
}

/// Dispatch has its own progress indicator. Only a separate problem or an
/// unresolved receipt needs an explanation below the cards.
#[derive(Default)]
enum CardStatus {
	#[default]
	Ready,
	Using,
	Unavailable,
	Pending(Option<ResetCardOperationResult>),
	Blocked(String),
}
impl CardStatus {
	fn blocked(&self) -> bool {
		!matches!(self, Self::Ready)
	}

	fn needs_attention(&self) -> bool {
		matches!(self, Self::Pending(_) | Self::Blocked(_))
	}
}

#[derive(Clone, Copy)]
struct CardReceipt {
	card: ResetCardDescriptorDto,
	result: ResetCardOperationResult,
	at: Instant,
}

#[derive(Default)]
struct CardRow {
	inventory: Option<ResetCardInventoryResult>,
	source_revision: Option<EntityRevision>,
	checked: Option<Instant>,
	availability_pending_since: Option<Instant>,
	observation_generation: u64,
	status: CardStatus,
	pending_key: Option<IdempotencyKey>,
	pending_fill: Option<ResetFill>,
	used: Option<ResetCardDescriptorDto>,
	no_credit: Option<ResetCardDescriptorDto>,
	receipt: Option<CardReceipt>,
	consuming: Option<ResetCardDescriptorDto>,
	// Preserve the displayed dates through the receipt, never their eligibility.
	submitted_cards: Option<(EntityRevision, Vec<ResetCardDescriptorDto>)>,
}
impl CardRow {
	fn begin_use(&mut self, card: ResetCardDescriptorDto) {
		self.receipt = None;
		self.submitted_cards = self.visible_cards();
		self.consuming = Some(card);
		self.status = CardStatus::Using;
	}

	fn usable(&self, account: &AccountDto, descriptor: ResetCardDescriptorDto) -> bool {
		!self.status.blocked()
			&& !self.was_used(descriptor)
			&& self.no_credit != Some(descriptor)
			&& !expired(descriptor)
			&& !shell::account_needs_login(account)
			&& matches!(self.inventory, Some(ResetCardInventoryResult::Available {
				account_revision, details_complete: true, ..
			}) if account_revision == account.account_revision)
			&& self.contains(descriptor)
	}

	fn contains(&self, descriptor: ResetCardDescriptorDto) -> bool {
		matches!(
			&self.inventory,
			Some(ResetCardInventoryResult::Available { cards, .. })
				if cards.iter().any(|card| card.descriptor == descriptor)
		)
	}

	fn was_used(&self, descriptor: ResetCardDescriptorDto) -> bool {
		self.used == Some(descriptor)
	}

	fn progress(&self, card: ResetCardDescriptorDto) -> Option<Progress> {
		if self.was_used(card) && self.used_visible() {
			return Some(Progress::Used);
		}
		if self.consuming? != card {
			return None;
		}

		match self.status {
			CardStatus::Using => Some(Progress::Resetting),
			CardStatus::Pending(Some(ResetCardOperationResult::Prepared)) =>
				Some(Progress::Pending),
			CardStatus::Pending(_) => Some(Progress::Checking),
			_ => None,
		}
	}

	fn visible_cards(&self) -> Option<(EntityRevision, Vec<ResetCardDescriptorDto>)> {
		if (self.consuming.is_some() || self.used_visible())
			&& let Some(layout) = &self.submitted_cards
		{
			return Some(layout.clone());
		}

		let Some(ResetCardInventoryResult::Available { cards, account_revision, .. }) =
			&self.inventory
		else {
			return None;
		};
		let descriptors =
			cards.iter().map(|c| c.descriptor).filter(|card| !self.was_used(*card)).collect();

		Some((*account_revision, descriptors))
	}

	fn used_visible(&self) -> bool {
		matches!(
			self.receipt,
			Some(CardReceipt {
				result: ResetCardOperationResult::Completed { outcome: ResetCardOutcome::Reset },
				..
			})
		)
	}

	fn accept_availability(
		&mut self,
		inventory: Option<ResetCardInventoryResult>,
		status_unavailable: bool,
		now: Instant,
	) {
		// Let a cold cache or a temporarily unavailable status resolve before reporting it.
		if status_unavailable
			|| matches!(
				inventory,
				Some(ResetCardInventoryResult::Unavailable {
					error: ResetCardError::ProviderUnavailable
				})
			) {
			self.availability_pending_since.get_or_insert(now);
		} else {
			self.availability_pending_since = None;
		}
		if inventory.is_some() {
			self.inventory = inventory;
		}
	}

	fn availability_warming(&self, now: Instant) -> bool {
		self.availability_pending_since.is_some_and(|since| now - since < INVENTORY_WARMUP)
	}

	fn availability_warning(&self) -> Option<&'static str> {
		match self.status {
			CardStatus::Ready => {},
			CardStatus::Unavailable => return Some("Could not check reset card status. Retrying…"),
			_ => return None,
		}
		match &self.inventory {
			Some(ResetCardInventoryResult::Available { details_complete: false, .. })
			| Some(ResetCardInventoryResult::ObservationFailed {
				error: ResetCardError::InventoryIncomplete,
				..
			})
			| Some(ResetCardInventoryResult::Unavailable {
				error: ResetCardError::InventoryIncomplete,
			}) => Some("Reset card details are incomplete. Retrying…"),
			Some(
				ResetCardInventoryResult::ObservationFailed { .. }
				| ResetCardInventoryResult::Unavailable { .. },
			) => Some("Could not load reset cards. Retrying…"),
			_ => None,
		}
	}

	fn action_feedback(&self) -> Option<Feedback> {
		match &self.status {
			CardStatus::Using => Some(Feedback::info(Progress::Resetting.label())),
			CardStatus::Pending(state) => Some(operation_feedback(*state, self.consuming)),
			CardStatus::Blocked(message) => Some(Feedback::warning(message)),
			CardStatus::Ready | CardStatus::Unavailable =>
				self.receipt.map(|r| operation_feedback(Some(r.result), Some(r.card))),
		}
	}

	fn feedback(&self, menu: bool, now: Instant) -> Option<Feedback> {
		// Do not repeat progress or success when the selected card can show it inline.
		let inline = match self.status {
			CardStatus::Using | CardStatus::Pending(Some(ResetCardOperationResult::Prepared)) =>
				self.consuming.is_some(),
			CardStatus::Ready | CardStatus::Unavailable =>
				self.used_visible() && self.used.is_some(),
			_ => false,
		};

		if inline && self.submitted_cards.is_some() {
			return None;
		}

		if let Some(result) = self.action_feedback() {
			return Some(result);
		}

		if (menu && self.checked.is_none()) || self.availability_warming(now) {
			return None;
		}

		self.availability_warning().map(Feedback::warning)
	}

	fn apply(&mut self, update: Update, obsolete_warning: bool, now: Instant) -> Option<ResetFill> {
		let mut fill = None;
		// A refusal can arrive before the inventory refresh. Only a new inventory
		// can make this credit selectable again.
		let mut no_credit = match update.inventory {
			Some(ResetCardInventoryResult::Available { .. }) => None,
			_ => self.no_credit,
		};

		// Service reads can include a historical receipt. Acknowledge only the
		// exact action started here, and never restart its feedback on a reread.
		if let Some((key, result)) = update.receipt
			&& let Some(pending) = &self.pending_key
		{
			if pending != &key {
				return None;
			}

			if let Some(card) = self.consuming.take() {
				self.receipt = Some(CardReceipt { card, result, at: now });

				if let ResetCardOperationResult::Completed { outcome } = result {
					match outcome {
						ResetCardOutcome::Reset | ResetCardOutcome::AlreadyRedeemed => {
							self.used = Some(card);

							if outcome == ResetCardOutcome::Reset {
								fill = self.pending_fill.take();
							}
						},
						ResetCardOutcome::NoCredit => no_credit = Some(card),
						ResetCardOutcome::NothingToReset => {},
					}
				}
			}
		}

		update.pending_key.apply(&mut self.pending_key);

		if self.pending_key.is_none() {
			self.pending_fill = None;
			self.consuming = None;

			if !self.used_visible() {
				self.submitted_cards = None;
			}
		}

		self.accept_availability(
			update.inventory,
			matches!(update.status, CardStatus::Unavailable),
			now,
		);

		self.status = update.status;
		self.no_credit = no_credit;
		self.checked = (!obsolete_warning || self.availability_warning().is_none()).then_some(now);

		fill
	}

	fn read_due(&self, revision: EntityRevision, generation: u64, now: Instant) -> bool {
		if self.source_revision != Some(revision)
			|| (!self.status.blocked()
				&& self.observation_generation != generation
				&& matches!(
					self.inventory,
					Some(
						ResetCardInventoryResult::ObservationFailed { .. }
							| ResetCardInventoryResult::Unavailable { .. }
					)
				)) {
			return true;
		}

		let interval = if self.availability_warming(now) && !self.status.needs_attention() {
			INVENTORY_WARMUP_RETRY
		} else if self.status.blocked() {
			Duration::from_secs(5)
		} else {
			Duration::from_secs(30)
		};

		self.checked.is_none_or(|at| now - at >= interval)
	}
}

struct Confirmation {
	account: EntityId,
	descriptor: ResetCardDescriptorDto,
	revision: EntityRevision,
	started: Instant,
}
impl Confirmation {
	fn matches(
		&self,
		account: &EntityId,
		descriptor: ResetCardDescriptorDto,
		revision: EntityRevision,
	) -> bool {
		&self.account == account
			&& self.descriptor == descriptor
			&& self.revision == revision
			&& self.started.elapsed() < CONFIRMATION_WINDOW
	}
}

struct Update {
	receipt: Option<(IdempotencyKey, ResetCardOperationResult)>,
	inventory: Option<ResetCardInventoryResult>,
	status: CardStatus,
	pending_key: PendingKeyUpdate,
}
impl Update {
	#[cfg(target_os = "macos")]
	fn recovery_blocked(state: Option<ResetCardOperationResult>) -> Self {
		let mut message = String::new();

		if let Some(state) = state {
			message.push_str(&operation_feedback(Some(state), None));
			message.push(' ');
		}

		message.push_str(
			"Resets are blocked. Decodex can’t verify reset-card-pending-v1.json and will check again. Keep the file.",
		);

		Self {
			receipt: None,
			inventory: None,
			status: CardStatus::Blocked(message),
			pending_key: PendingKeyUpdate::Preserve,
		}
	}

	fn observed(
		inventory: Option<ResetCardInventoryResult>,
		state: Option<ResetCardOperationResult>,
		key: Option<IdempotencyKey>,
	) -> Self {
		let settled = state.is_some_and(terminal)
			|| (key.is_none() && state == Some(ResetCardOperationResult::NotFound));
		let status = if !settled && key.is_some() {
			CardStatus::Pending(state)
		} else if !settled || inventory.is_none() {
			CardStatus::Unavailable
		} else {
			CardStatus::Ready
		};
		let receipt = state.filter(|s| terminal(*s)).and_then(|s| key.clone().map(|k| (k, s)));
		let pending_key = if settled {
			PendingKeyUpdate::Clear
		} else {
			key.map_or(PendingKeyUpdate::Preserve, PendingKeyUpdate::Set)
		};

		Self { inventory, status, pending_key, receipt }
	}

	fn not_accepted(message: &str) -> Self {
		Self {
			receipt: None,
			inventory: None,
			status: CardStatus::Blocked(message.into()),
			pending_key: PendingKeyUpdate::Clear,
		}
	}
}

struct CardRowView<'a> {
	shell: &'a Shell,
	account: &'a AccountDto,
	state: &'a CardRow,
	revision: EntityRevision,
	explanation: Option<&'a str>,
	hint_area: Option<&'a HintArea>,
	menu: Option<MenuPalette>,
}
impl CardRowView<'_> {
	fn slot(&self, index: usize) -> Stateful<Div> {
		let id = format!("reset-card-{}-{index}", self.account.account_id.as_str());
		let (height, inset) = if self.menu.is_some() { (20., 5.) } else { (24., 8.) };

		gpui::div()
			.id(SharedString::from(id.clone()))
			.debug_selector(move || id.clone())
			.h(typography::control_height(height))
			.px(gpui::px(inset))
			.flex_none()
			.flex()
			.items_center()
			.justify_center()
			.whitespace_nowrap()
			.font_family(typography::text_family())
			.text_size(typography::text_size(11.))
	}

	fn chip(
		&self,
		index: usize,
		descriptor: ResetCardDescriptorDto,
		cx: &mut Context<Shell>,
	) -> Chip {
		let Self { shell, account, state, revision, explanation, menu, .. } = *self;
		let account_id = account.account_id.clone();
		let valid = account.account_revision == revision && state.usable(account, descriptor);
		let ready = valid && shell.reset_cards.permits_confirmation(&account_id);
		let enabled = shell.accounts.can_manage && ready;
		let busy = shell.accounts.controls_busy();
		// A refresh only pauses confirmation. Retain the last valid appearance.
		let refreshing =
			valid && !ready && matches!(shell.reset_cards.working, Some(ResetWork::Read { .. }));
		let expiry =
			descriptor.expires_at_unix_seconds().map(date).unwrap_or_else(|| "No expiry".into());
		let validity = if expired(descriptor) {
			format!("Expired {expiry}")
		} else if descriptor.expires_at_unix_seconds().is_some() {
			format!("Expires {expiry}")
		} else {
			"No expiry".into()
		};
		let name = account.alias.as_str();
		let palette = menu.unwrap_or_else(MenuPalette::settings);

		if let Some(progress) = state.progress(descriptor) {
			let content = palette
				.frame(self.slot(index))
				.role(Role::Status)
				.aria_label(format!("Reset card for {name}. {validity}. {}", progress.label()))
				.status_hint_in(validity, self.hint_area)
				.child(chip_label(expiry, progress.inline(palette)));

			return Chip { card: descriptor, enabled: false, confirmation: None, content };
		}

		let confirmation = shell
			.reset_cards
			.confirmation
			.as_ref()
			.filter(|c| valid && c.matches(&account_id, descriptor, revision));
		let armed = confirmation.is_some();
		let title = if let Some(c) = confirmation {
			let remaining =
				CONFIRMATION_WINDOW.as_secs().saturating_sub(c.started.elapsed().as_secs());

			format!("Confirm ({remaining}s)")
		} else if expired(descriptor) {
			"Expired".into()
		} else {
			expiry.clone()
		};
		let tip = match state.status {
			CardStatus::Using | CardStatus::Pending(_) => "Wait for the current reset to finish.",
			_ if valid && matches!(shell.reset_cards.working, Some(ResetWork::Consume)) =>
				"Wait for the current reset to finish.",
			_ if shell::account_needs_login(account) => "Sign in again to use reset cards.",
			_ if state.no_credit == Some(descriptor) => "This reset card is unavailable.",
			_ if expired(descriptor) => "This reset card has expired.",
			_ if !valid => explanation.unwrap_or("Checking reset card availability…"),
			_ if refreshing => "Checking reset card availability…",
			_ if !enabled => "This reset card is unavailable.",
			_ if armed => "Confirm to use one card. Press Esc to cancel.",
			_ =>
				"Click twice within five seconds to reset this account’s Codex limits with one card.",
		};
		let confirmation = armed.then(|| format!("Reset limits for {name}?\n{validity}."));
		let hint = match &confirmation {
			Some(target) => format!("{target}\n{tip}"),
			None if valid => format!("{validity}. {tip}"),
			_ => tip.to_owned(),
		};
		let key_account = account_id.clone();
		let content = palette
			.button(self.slot(index), armed, enabled)
			.when((refreshing && shell.accounts.can_manage) || (valid && busy), |button| {
				button.opacity(1.)
			})
			.aria_label(format!("Reset card for {name}. {validity}."))
			.aria_description(tip.to_owned())
			.when(menu.is_none(), |button| button.tab_index(0).tab_stop(enabled))
			.status_hint_in(hint, self.hint_area)
			.child(chip_label(expiry, title))
			.on_click(cx.listener(move |shell, _, _, cx| {
				cx.stop_propagation();

				if enabled {
					shell.tap_reset_card(account_id.clone(), descriptor, revision, cx);
				}
			}))
			.on_key_down(cx.listener(move |shell, event: &KeyDownEvent, _, cx| {
				if enabled
					&& !event.is_held
					&& ["enter", "space"].contains(&event.keystroke.key.as_str())
				{
					cx.stop_propagation();
					shell.tap_reset_card(key_account.clone(), descriptor, revision, cx);
				}
			}));

		Chip { card: descriptor, enabled, confirmation, content }
	}
}

enum ResetWork {
	Read { account: EntityId, obsolete_warning: bool },
	Consume,
}

enum PendingKeyUpdate {
	Preserve,
	Clear,
	Set(IdempotencyKey),
}
impl PendingKeyUpdate {
	fn apply(self, pending: &mut Option<IdempotencyKey>) {
		match self {
			Self::Preserve => {},
			Self::Clear => *pending = None,
			Self::Set(key) => *pending = Some(key),
		}
	}
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Progress {
	Resetting,
	Pending,
	Checking,
	Used,
}
impl Progress {
	fn label(self) -> &'static str {
		match self {
			Self::Resetting => "Resetting limits…",
			Self::Pending => "Reset pending…",
			Self::Checking => "Checking reset…",
			Self::Used => "Limits reset.",
		}
	}

	fn inline(self, palette: MenuPalette) -> Div {
		// Inherit the date font and measure all captions in the same cell.
		let labels = [
			(self == Self::Resetting, "Using…"),
			(matches!(self, Self::Pending | Self::Checking), "Wait…"),
			(self == Self::Used, "Used"),
		];
		let caption =
			gpui::div().grid().grid_cols_max_content(1).children(labels.map(|(visible, text)| {
				gpui::div()
					.col_start(1)
					.row_start(1)
					.when(!visible, |label| label.invisible())
					.child(text)
			}));

		gpui::div()
			.debug_selector(|| "reset-progress-content".into())
			.flex()
			.items_center()
			.gap(gpui::px(4.))
			.whitespace_nowrap()
			.text_color(palette.secondary)
			.child(if self == Self::Used {
				Tone::Success
					.icon()
					.size(gpui::px(PROCESS_ICON_SIZE))
					.text_color(palette.accent)
					.into_any_element()
			} else {
				ui_loading::progress(self.label()).into_any_element()
			})
			.child(caption.debug_selector(|| "reset-progress-caption".into()).text_left())
	}
}

impl Shell {
	pub(super) fn account_quota_windows(
		&self,
		account: &AccountDto,
	) -> [(&'static str, AccountQuotaWindowDto); 2] {
		let inventory =
			self.reset_cards.rows.get(&account.account_id).and_then(|row| row.inventory.as_ref());
		let preferred = |account: AccountQuotaWindowDto, inventory: AccountQuotaWindowDto| {
			let current = |q: AccountQuotaWindowDto| {
				matches!(
					q.result,
					AccountQuotaStateDto::Current { .. } | AccountQuotaStateDto::NotApplicable
				)
			};

			if !current(account)
				|| (current(inventory)
					&& inventory.observed_at_unix_micros > account.observed_at_unix_micros)
			{
				inventory
			} else {
				account
			}
		};

		match inventory {
			Some(
				ResetCardInventoryResult::Available {
					account_revision,
					five_hour_quota,
					seven_day_quota,
					..
				}
				| ResetCardInventoryResult::ObservationFailed {
					account_revision,
					five_hour_quota,
					seven_day_quota,
					..
				},
			) if *account_revision == account.account_revision => [
				("5h", preferred(account.five_hour_quota, *five_hour_quota)),
				("7d", preferred(account.seven_day_quota, *seven_day_quota)),
			],
			_ => [("5h", account.five_hour_quota), ("7d", account.seven_day_quota)],
		}
	}

	pub(super) fn reset_fill_for(&self, account: &AccountDto) -> Option<ResetFill> {
		self.reset_cards
			.fills
			.get(&account.account_id)
			.filter(|fill| fill.revision == account.account_revision)
			.cloned()
	}

	fn eligible_reset_account(
		&self,
		account: &EntityId,
		descriptor: ResetCardDescriptorDto,
		revision: EntityRevision,
	) -> Option<&AccountDto> {
		let row = self.reset_cards.rows.get(account)?;

		self.accounts.accounts.iter().find(|a| {
			&a.account_id == account && a.account_revision == revision && row.usable(a, descriptor)
		})
	}

	fn tap_reset_card(
		&mut self,
		account: EntityId,
		descriptor: ResetCardDescriptorDto,
		revision: EntityRevision,
		cx: &mut Context<Self>,
	) {
		if !self.accounts.can_manage || !self.reset_cards.permits_confirmation(&account) {
			return;
		}

		let Some(target) = self.eligible_reset_account(&account, descriptor, revision) else {
			return;
		};

		if !self
			.reset_cards
			.confirmation
			.as_ref()
			.is_some_and(|c| c.matches(&account, descriptor, revision))
		{
			if let Some(row) = self.reset_cards.rows.get_mut(&account)
				&& !row.used_visible()
			{
				row.receipt = None;
			}

			self.reset_cards.confirmation =
				Some(Confirmation { account, descriptor, revision, started: Instant::now() });

			cx.notify();

			return;
		}

		let Some(profile) = self.reset_cards.profile.clone() else {
			return;
		};
		let initial = self.account_quota_windows(target).map(|(_, q)| q);

		self.reset_cards.confirmation = None;

		let Some(key) =
			accounts::canonical_uuid_v4().ok().and_then(|id| IdempotencyKey::new(id).ok())
		else {
			return;
		};
		let row = self.reset_cards.rows.get_mut(&account).expect("eligible row");

		row.pending_fill =
			Some(ResetFill { revision, initial, started: Instant::now(), confirmed_at_micros: 0 });
		row.pending_key = Some(key.clone());

		row.begin_use(descriptor);

		// Continue reconciling this intent even if the account disappears on reconnect.
		#[cfg(target_os = "macos")]
		{
			self.reset_cards.recovery = None;
		}
		self.start_reset_card_work(account.clone(), cx, ResetWork::Consume, async move {
			#[cfg(target_os = "macos")]
			let dispatch = {
				let attempt = journal::Attempt::new(&profile, &account, revision, descriptor, &key);
				let Some(dispatch) =
					journal_path().and_then(|path| journal::Dispatch::record(&path, attempt))
				else {
					return Update::not_accepted(
						"Could not save the reset request. Checking the recovery record before using a card.",
					);
				};

				dispatch
			};
			let client = ResetCardClient::new(profile.clone());
			let result = client.consume(account.clone(), descriptor, revision, key.clone()).await;

			if let Err(_) | Ok(ResetCardConsumeResponse::Rejected { .. }) = result {
				#[cfg(target_os = "macos")]
				if dispatch.retire().is_none() {
					return Update::recovery_blocked(None);
				}

				return Update::not_accepted(if result.is_err() {
					"Request not sent. Checking availability…"
				} else {
					"Card unused. Checking availability…"
				});
			}

			#[cfg(target_os = "macos")]
			drop(dispatch);

			for _ in 0..20 {
				tokio::time::sleep(Duration::from_millis(500)).await;

				match client.status(key.clone()).await {
					Ok(state) if !terminal(state) => {},
					_ => break,
				}
			}

			load(profile, account, Some(key)).await
		});
	}

	fn start_reset_card_work(
		&mut self,
		account: EntityId,
		cx: &mut Context<Self>,
		operation: ResetWork,
		work: impl Future<Output = Update> + Send + 'static,
	) {
		let (sender, receiver) = mpsc::channel();
		let failure_pending = match &operation {
			ResetWork::Consume => PendingKeyUpdate::Clear,
			ResetWork::Read { .. } => PendingKeyUpdate::Preserve,
		};
		let operation_warning = match &operation {
			ResetWork::Consume => true,
			ResetWork::Read { account, .. } => self
				.reset_cards
				.rows
				.get(account)
				.is_some_and(|row| row.status.needs_attention() || row.pending_key.is_some()),
		};

		// An explicitly confirmed card takes priority over another account's inventory read.
		// Replacing its receiver discards only that readback. The next poll refreshes it.
		self.reset_cards.working = Some(operation);
		self.reset_cards.updates = Some(receiver);
		cx.background_executor()
			.spawn(async move {
				let result = match Builder::new_current_thread().enable_all().build() {
					Ok(runtime) => runtime.block_on(work),
					Err(_) => Update {
						receipt: None,
						inventory: None,
						status: if operation_warning {
							CardStatus::Blocked("Reset cards are unavailable. Retrying…".into())
						} else {
							CardStatus::Unavailable
						},
						pending_key: failure_pending,
					},
				};
				let _ = sender.send((account, result));
			})
			.detach();

		cx.notify();
	}

	#[cfg(target_os = "macos")]
	fn start_reset_card_recovery(&mut self, cx: &mut Context<Self>) {
		if self.reset_cards.recovery.is_none()
			&& matches!(self.connection, super::ConnectionView::Online { .. })
			&& let Some(profile) = self.reset_cards.profile.clone()
			&& let Some(path) = journal_path()
		{
			self.reset_cards.recovery = Some(cx.spawn(async move |_, cx| {
				// Defer journal recovery so it never holds up the first frame.
				cx.background_executor().timer(Duration::from_secs(1)).await;

				loop {
					let profile = profile.clone();
					let path = path.clone();
					let outstanding = cx
						.background_executor()
						.spawn(async move {
							let journal = journal::load(&path);
							let mut pending = journal
								.attempts
								.into_iter()
								.filter(|attempt| attempt.belongs_to(&profile))
								.peekable();

							if pending.peek().is_none() {
								return false;
							}

							let Ok(runtime) = Builder::new_current_thread().enable_all().build()
							else {
								return true;
							};
							let client = ResetCardClient::new(profile.clone());
							let mut unresolved = false;

							for attempt in pending {
								let state = runtime.block_on(client.status(attempt.key()));

								if !state.is_ok_and(terminal)
									|| (!journal.blocked && attempt.retire(&path).is_none())
								{
									unresolved = true;
								}
							}

							unresolved
						})
						.await;

					if !outstanding {
						break;
					}

					cx.background_executor().timer(Duration::from_secs(5)).await;
				}
			}));
		}
	}

	pub(super) fn poll_reset_cards(&mut self, cx: &mut Context<Self>) {
		#[cfg(target_os = "macos")]
		self.start_reset_card_recovery(cx);

		if let Some((account, update)) =
			self.reset_cards.updates.as_ref().and_then(|rx| rx.try_recv().ok())
		{
			self.reset_cards.updates = None;

			let obsolete_warning = matches!(
				self.reset_cards.working.take(),
				Some(ResetWork::Read { obsolete_warning: true, .. })
			);
			let now = Instant::now();

			if let Some(row) = self.reset_cards.rows.get_mut(&account)
				&& let Some(mut fill) = row.apply(update, obsolete_warning, now)
			{
				fill.started = now;
				fill.confirmed_at_micros =
					(OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000) as i64;

				self.reset_cards.fills.insert(account, fill);
			}

			cx.notify();
		}

		self.reconcile_reset_card_selection(cx);

		if self.reset_cards.working.is_some() {
			return;
		}

		let visible = self.settings_open() && self.settings_selected == Destination::Accounts;
		let generation = self.account_profile_controller.observation_generation();
		let now = Instant::now();
		let next = self
			.accounts
			.accounts
			.iter()
			.find(|account| {
				let row = self.reset_cards.rows.get(&account.account_id);
				let pending = row.is_some_and(|row| row.pending_key.is_some());

				(pending
					|| ((self.menu_accounts.visible
						|| (visible && self.expanded_accounts.contains(&account.account_id)))
						&& !shell::account_needs_login(account)))
					&& row.is_none_or(|row| row.read_due(account.account_revision, generation, now))
			})
			.map(|a| (a.account_id.clone(), a.account_revision));

		if let Some((account, revision)) = next
			&& let Some(profile) = self.reset_cards.profile.clone()
		{
			let row = self.reset_cards.rows.entry(account.clone()).or_default();

			if row.source_revision != Some(revision) {
				row.availability_pending_since = None;
			}

			row.source_revision = Some(revision);
			row.observation_generation = generation;

			let key = row.pending_key.clone();

			self.start_reset_card_work(
				account.clone(),
				cx,
				ResetWork::Read { account: account.clone(), obsolete_warning: false },
				async move { load(profile, account, key).await },
			);
		}
	}

	fn reconcile_reset_card_selection(&mut self, cx: &mut Context<'_, Self>) {
		if self.reset_cards.confirmation.is_some() {
			if self.reset_cards.confirmation.as_ref().is_some_and(|c| {
				c.started.elapsed() >= CONFIRMATION_WINDOW
					|| self.eligible_reset_account(&c.account, c.descriptor, c.revision).is_none()
			}) {
				self.reset_cards.confirmation = None;
			}

			cx.notify();
		}

		for row in self.reset_cards.rows.values_mut() {
			let duration = if row.used_visible() {
				Duration::from_millis(1_200)
			} else {
				Duration::from_secs(5)
			};

			if row.receipt.is_some_and(|receipt| receipt.at.elapsed() >= duration) {
				row.receipt = None;
				row.submitted_cards = None;

				cx.notify();
			}
		}

		self.reset_cards
			.rows
			.retain(|id, _| self.accounts.accounts.iter().any(|a| &a.account_id == id));
		self.reset_cards
			.fills
			.retain(|id, _| self.accounts.accounts.iter().any(|a| &a.account_id == id));
	}
}

pub(super) fn row(
	shell: &Shell,
	account: &AccountDto,
	cx: &mut Context<Shell>,
) -> Option<AnyElement> {
	render_row(shell, account, None, cx)
}

pub(super) fn menu_row(
	shell: &Shell,
	account: &AccountDto,
	palette: MenuPalette,
	cx: &mut Context<Shell>,
) -> Option<AnyElement> {
	render_row(shell, account, Some(palette), cx)
}

fn card_label(menu: bool) -> Div {
	let (height, gap, size) = if menu { (22., 3., 10.5) } else { (24., 4., SETTINGS_HELP_SIZE) };
	let icon = if menu {
		workspace_symbols::icon_sized(Symbol::ResetCards, 11.)
	} else {
		workspace_symbols::icon(Symbol::ResetCards)
	};

	gpui::div()
		.flex()
		.items_center()
		.min_h(typography::control_height(height))
		.gap(gpui::px(gap))
		.text_size(typography::text_size(size))
		.child(gpui::div().flex_none().debug_selector(|| "reset-card-icon".into()).child(icon))
}

fn chip_label(expiry: String, title: impl IntoElement) -> Div {
	let label = || gpui::div().col_start(1).row_start(1).whitespace_nowrap();

	gpui::div()
		.grid()
		.grid_cols_max_content(1)
		.text_center()
		.font_features(ui_theme::tabular_figures())
		.child(label().invisible().child(expiry))
		.child(label().invisible().child(format!("Confirm ({}s)", CONFIRMATION_WINDOW.as_secs())))
		// An icon and a short status must not push adjacent dates or change pagination.
		.child(gpui::div().absolute().inset_0().flex().items_center().justify_center().child(title))
}

fn render_row(
	shell: &Shell,
	account: &AccountDto,
	menu: Option<MenuPalette>,
	cx: &mut Context<Shell>,
) -> Option<AnyElement> {
	let state = shell.reset_cards.rows.get(&account.account_id)?;
	let feedback = state.feedback(menu.is_some(), Instant::now());
	let notice = || {
		let feedback = feedback.as_ref()?;
		let id = format!("reset-card-feedback-{}", account.account_id.as_str());

		if let Some(palette) = menu {
			let ink = match feedback.tone {
				Tone::Warning | Tone::Error => palette.date,
				_ => palette.accent,
			};
			let icon = feedback.tone.icon().size(gpui::px(12.)).text_color(ink);

			return Some(
				account_feedback::detail(id, feedback.message.clone(), icon)
					.text_color(palette.secondary)
					.into_any_element(),
			);
		}

		ui_feedback::inline_feedback(id, "", feedback).map(|notice| notice.into_any_element())
	};
	let Some((account_revision, descriptors)) = state.visible_cards() else { return notice() };

	if descriptors.is_empty() {
		return notice().or_else(|| {
			let empty = matches!(
				state.inventory,
				Some(ResetCardInventoryResult::Available {
					details_complete: true,
					reported_available_count: Some(0),
					..
				})
			) && matches!(state.status, CardStatus::Ready)
				&& account_revision == account.account_revision
				&& !shell::account_needs_login(account);

			empty.then(|| {
				let ink = menu.unwrap_or_else(MenuPalette::settings).secondary;
				let id = format!("reset-cards-empty-{}", account.account_id.as_str());
				let message = "No reset cards available.";

				card_label(menu.is_some())
					.id(SharedString::from(id.clone()))
					.debug_selector(move || id.clone())
					.role(Role::Status)
					.aria_label(message)
					.text_color(ink)
					.child(gpui::div().min_w_0().child(message))
					.into_any_element()
			})
		});
	}

	let hint_area = feedback.as_ref().map(|_| HintArea::default());
	let row = CardRowView {
		shell,
		account,
		state,
		revision: account_revision,
		explanation: feedback.as_deref(),
		hint_area: hint_area.as_ref(),
		menu,
	};
	let chips = descriptors
		.iter()
		.copied()
		.enumerate()
		.map(|(index, descriptor)| row.chip(index, descriptor, cx))
		.collect();
	let strip = if let Some(palette) = menu {
		let progress = descriptors.iter().position(|card| state.progress(*card).is_some());

		Strip {
			account: account.account_id.as_str().into(),
			chips,
			progress,
			palette,
			hint_area: hint_area.clone(),
		}
		.into_any_element()
	} else {
		gpui::div()
			.id(SharedString::from(format!("reset-cards-{}", account.account_id.as_str())))
			.w_full()
			.flex()
			.flex_wrap()
			.items_center()
			.gap_2()
			.text_size(typography::text_size(SETTINGS_HELP_SIZE))
			.text_color(ui_theme::rgb(WB_TEXT_MUTED))
			.child(card_label(false).child("Reset cards"))
			.children(chips.into_iter().map(|chip| chip.content))
			.into_any_element()
	};
	let reveal = state.receipt.is_some()
		|| state.consuming.is_some()
		|| matches!(state.status, CardStatus::Blocked(_));

	Some(
		gpui::div()
			.min_w_0()
			.w_full()
			.flex()
			.flex_col()
			.gap(gpui::px(if menu.is_some() { 4. } else { 8. }))
			.child(strip)
			.children(notice())
			.when_some(hint_area, |row, area| position_result(row, area, reveal, account))
			.into_any_element(),
	)
}

/// Keep hints clear of the cards and their result. A short account list can also
/// reveal a new result once, then leave subsequent scrolling to the user.
fn position_result(row: Div, area: HintArea, reveal: bool, account: &AccountDto) -> Div {
	let key = SharedString::from(format!("reset-result-{}", account.account_id.as_str()));

	row.on_children_prepainted(move |children, w, cx| {
		let [cards, notice] = children.as_slice() else { return };

		area.set(cards.union(notice));

		if !reveal {
			return;
		}

		let done = w.use_keyed_state(key.clone(), cx, |_, _| Cell::new(false));
		let done = done.read(cx);

		if done.get() {
			return;
		}

		let clip = w.content_mask().bounds;

		if !clip.intersects(cards) || notice.bottom() <= clip.bottom() {
			done.set(true);

			return;
		}

		if let Some(focus) = w.take_autoscroll()
			&& !focus.intersects(cards)
		{
			done.set(true);
			w.request_autoscroll(focus);

			return;
		}

		// A wrapped group can be taller than the list. Prioritize the result.
		w.request_autoscroll(*notice);
	})
}

fn terminal(state: ResetCardOperationResult) -> bool {
	matches!(
		state,
		ResetCardOperationResult::Completed { .. }
			| ResetCardOperationResult::FailedBeforeEffect { .. }
	)
}

fn operation_feedback(
	state: Option<ResetCardOperationResult>,
	card: Option<ResetCardDescriptorDto>,
) -> Feedback {
	// The user can page to a different card while this result is still visible.
	let selected = || match card {
		Some(card) => match card.expires_at_unix_seconds() {
			Some(expiry) => format!("The card expiring {}", date(expiry)),
			None => "The card with no expiry".to_owned(),
		},
		None => "The selected card".to_owned(),
	};

	match state {
		Some(ResetCardOperationResult::Completed { outcome: ResetCardOutcome::Reset }) =>
			Feedback::success("Limits reset. Card used."),
		Some(ResetCardOperationResult::Completed {
			outcome: ResetCardOutcome::AlreadyRedeemed,
		}) => Feedback::warning(format!("{} was already used. No other card was used.", selected())),
		Some(ResetCardOperationResult::Completed { outcome: ResetCardOutcome::NothingToReset }) =>
			Feedback::info(format!("Codex found no limit to reset. {} was not used.", selected())),
		Some(ResetCardOperationResult::Completed { outcome: ResetCardOutcome::NoCredit }) =>
			Feedback::warning(format!("{} was unavailable. No card was used.", selected())),
		Some(ResetCardOperationResult::FailedBeforeEffect { .. }) =>
			Feedback::warning(format!("The reset failed. {} was not used.", selected())),
		Some(ResetCardOperationResult::Prepared) => Feedback::info("The reset request is pending."),
		Some(ResetCardOperationResult::EffectAmbiguous) =>
			Feedback::warning("The reset is unconfirmed. Don’t retry. Decodex will keep checking."),
		_ =>
			Feedback::warning("Decodex is checking the last reset. Wait before using another card."),
	}
}

fn expired(descriptor: ResetCardDescriptorDto) -> bool {
	descriptor
		.expires_at_unix_seconds()
		.is_some_and(|expiry| expiry <= OffsetDateTime::now_utc().unix_timestamp())
}

fn date(seconds: i64) -> String {
	quota_meter::local_date_time(seconds).unwrap_or_else(|| "Unknown expiry".into())
}

#[cfg(target_os = "macos")]
fn journal_path() -> Option<PathBuf> {
	// GPUI unit tests inject fixture accounts and must never open the user's journal.
	#[cfg(test)]
	{
		None
	}

	#[cfg(not(test))]
	{
		std::env::var_os("HOME")
			.map(PathBuf::from)
			.map(|home| home.join("Library/Application Support/Decodex/reset-card-pending-v1.json"))
	}
}

async fn load(
	profile: ClientProfile,
	account: EntityId,
	known_key: Option<IdempotencyKey>,
) -> Update {
	let client = ResetCardClient::new(profile.clone());
	#[cfg(target_os = "macos")]
	let Some(path) = journal_path() else {
		return Update::recovery_blocked(None);
	};
	#[cfg(target_os = "macos")]
	let journal = journal::load(&path);
	#[cfg(target_os = "macos")]
	let saved = journal.attempts.into_iter().find(|attempt| {
		attempt.belongs_to(&profile)
			&& attempt.account_id() == account.as_str()
			&& known_key.as_ref().is_none_or(|key| attempt.key() == *key)
	});
	#[cfg(target_os = "macos")]
	let known_key = known_key.or_else(|| saved.as_ref().map(journal::Attempt::key));

	#[cfg(target_os = "macos")]
	if journal.blocked && known_key.is_none() {
		return Update::recovery_blocked(None);
	}

	let inventory = client.list(account.clone()).await.ok();
	let (state, key) = if let Some(key) = known_key {
		(client.status(key.clone()).await.ok(), Some(key))
	} else {
		match client.latest_operation(account.clone()).await {
			Ok(AccountResetCardOperationResult::NotFound) =>
				(Some(ResetCardOperationResult::NotFound), None),
			Ok(AccountResetCardOperationResult::Found(operation)) =>
				(Some(operation.state), Some(operation.idempotency_key)),
			_ => (None, None),
		}
	};

	#[cfg(target_os = "macos")]
	if journal.blocked
		|| (state.is_some_and(terminal)
			&& saved.as_ref().is_some_and(|attempt| attempt.retire(&path).is_none()))
	{
		let mut update = Update::recovery_blocked(state);

		update.inventory = inventory;
		update.pending_key = key.map_or(PendingKeyUpdate::Preserve, PendingKeyUpdate::Set);

		return update;
	}

	Update::observed(inventory, state, key)
}

#[cfg(test)]
mod tests {
	use std::{
		sync::mpsc,
		time::{Duration, Instant},
	};

	use gpui::TestAppContext;
	#[cfg(test)] use gpui::{InteractiveElement as _, Styled as _};

	use crate::{
		client_lifecycle::ConnectionView,
		shell::{
			Shell,
			menubar_panel::tests,
			reset_cards::{self, Confirmation, MenuPalette, PendingKeyUpdate, Progress, Update},
		},
	};
	use decodex_protocol::{
		EntityId, EntityRevision, IdempotencyKey, ResetCardDescriptorDto, ResetCardError,
		ResetCardInventoryResult, ResetCardOperationResult, ResetCardOutcome,
	};

	#[test]
	fn reset_status_keeps_the_date_outline_and_inherits_its_font() {
		for (primary, date, idle_border, active_fill, active_border) in
			[(0xffffff, 0xd6b99a, 0.15, 0.12, 0.72), (0x000000, 0x94611d, 0.18, 0.09, 0.62)]
		{
			let primary = gpui::rgb(primary);
			let date = gpui::rgb(date);
			let palette = MenuPalette {
				primary,
				date,
				secondary: gpui::rgb(0x888888),
				accent: gpui::rgb(0x007aff),
				warning: gpui::rgb(0xff9500),
			};

			for (armed, ink, outline, fill) in [
				(false, date, primary.opacity(idle_border), primary.opacity(0.)),
				(
					true,
					palette.warning,
					palette.warning.opacity(active_border),
					palette.warning.opacity(active_fill),
				),
			] {
				let mut chip = palette.button(gpui::div().id("date"), armed, true);
				let style = chip.style();

				assert_eq!(style.text.color, Some(ink.into()));
				assert_eq!(style.border_color, Some(outline.into()));
				assert_eq!(style.background, Some(fill.into()));
				assert_eq!(style.opacity, Some(1.));
			}

			let mut frame = palette.frame(gpui::div().id("status"));

			assert_eq!(frame.style().border_color, Some(primary.opacity(idle_border).into()));
			assert_eq!(frame.style().background, Some(primary.opacity(0.).into()));

			for phase in
				[Progress::Resetting, Progress::Pending, Progress::Checking, Progress::Used]
			{
				let mut status = phase.inline(palette);
				let style = status.style();

				assert_eq!(style.text.color, Some(palette.secondary.into()));
				assert!(style.text.font_size.is_none());
				assert!(style.background.is_none());
				assert!(style.border_color.is_none());
			}
		}
	}

	#[gpui::test]
	fn confirming_a_card_shows_only_current_progress_in_both_account_views(
		cx: &mut TestAppContext,
	) {
		let (shell, visual) =
			cx.add_window_view(|w, cx| Shell::new(w, cx, ConnectionView::Stopped));

		shell.update(visual, |s, cx| {
			s.visual_accounts_and_health();

			let account = s.accounts.accounts[0].clone();
			let id = account.account_id.clone();
			let inventory = s.reset_cards.rows[&id].inventory.clone();
			let Some(ResetCardInventoryResult::Available { cards, .. }) = &inventory else {
				panic!("fixture reset cards");
			};
			let card = cards[0].descriptor;
			let (sender, receiver) = mpsc::channel();

			sender
				.send((
					id.clone(),
					Update::observed(inventory, Some(ResetCardOperationResult::NotFound), None),
				))
				.unwrap();

			s.reset_cards.updates = Some(receiver);

			s.poll_reset_cards(cx);

			s.reset_cards.profile = Some(tests::fixture_profile());

			for _ in 0..2 {
				s.tap_reset_card(id.clone(), card, account.account_revision, cx);
			}

			let row = &s.reset_cards.rows[&id];

			assert!(row.pending_key.is_some());
			assert_eq!(row.consuming, Some(card));

			for menu in [true, false] {
				assert_eq!(row.feedback(menu, Instant::now()), None);
			}
		});
	}

	#[gpui::test]
	fn a_new_confirmation_replaces_the_last_result_and_requires_current_inventory(
		cx: &mut TestAppContext,
	) {
		let (shell, visual) =
			cx.add_window_view(|w, cx| Shell::new(w, cx, ConnectionView::Stopped));

		shell.update(visual, |s, cx| {
			s.visual_accounts_and_health();

			let account = s.accounts.accounts[0].clone();
			let id = account.account_id.clone();
			let row = s.reset_cards.rows.get_mut(&id).unwrap();
			let card = ResetCardDescriptorDto::new(1, 4_102_444_800).unwrap();
			let key = IdempotencyKey::new("current-reset").unwrap();
			let result =
				ResetCardOperationResult::Completed { outcome: ResetCardOutcome::NothingToReset };
			let now = Instant::now();

			row.begin_use(card);

			row.pending_key = Some(key.clone());

			row.apply(Update::observed(None, Some(result), Some(key)), false, now);

			let feedback = row.feedback(true, now).unwrap();

			assert!(feedback.contains("was not used"));
			assert!(feedback.contains(&super::date(card.expires_at_unix_seconds().unwrap())));

			let available = row.inventory.clone();

			row.apply(
				Update::observed(available, Some(ResetCardOperationResult::NotFound), None),
				false,
				now,
			);
			s.tap_reset_card(id.clone(), card, account.account_revision, cx);

			assert!(s.reset_cards.confirmation.is_some());

			let row = s.reset_cards.rows.get_mut(&id).unwrap();

			assert!(row.feedback(true, now).is_none());

			row.inventory = None;

			s.reconcile_reset_card_selection(cx);

			assert!(s.reset_cards.confirmation.is_none());
		});
	}

	#[test]
	fn only_the_current_request_can_finish_or_restart_its_feedback() {
		let key = IdempotencyKey::new("current-reset").unwrap();
		let old = IdempotencyKey::new("earlier-reset").unwrap();
		let card = ResetCardDescriptorDto::new(1, 4_102_444_800).unwrap();
		let result = ResetCardOperationResult::Completed { outcome: ResetCardOutcome::Reset };
		let mut row = super::CardRow {
			consuming: Some(card),
			status: super::CardStatus::Using,
			pending_key: Some(key.clone()),
			..Default::default()
		};
		let now = Instant::now();

		row.apply(Update::observed(None, Some(result), Some(old)), false, now);

		assert_eq!(row.pending_key.as_ref(), Some(&key));
		assert_eq!(row.consuming, Some(card));
		assert!(row.receipt.is_none());

		for (state, tone) in [
			(ResetCardOperationResult::Prepared, crate::ui_feedback::Tone::Info),
			(ResetCardOperationResult::EffectAmbiguous, crate::ui_feedback::Tone::Warning),
		] {
			row.apply(Update::observed(None, Some(state), Some(key.clone())), false, now);

			assert_eq!(row.feedback(true, now).unwrap().tone, tone);
			assert_eq!(row.pending_key.as_ref(), Some(&key));
			assert!(row.status.blocked());
		}

		row.apply(Update::observed(None, Some(result), Some(key.clone())), false, now);

		assert!(row.was_used(card));
		assert!(row.used_visible());
		assert_eq!(row.feedback(true, now).unwrap().tone, crate::ui_feedback::Tone::Success);

		row.receipt = None;

		row.apply(Update::observed(None, Some(result), Some(key)), false, now);

		assert!(row.receipt.is_none());
		assert!(row.was_used(card));
	}

	#[gpui::test]
	fn a_removed_card_keeps_its_position_until_the_receipt_expires(cx: &mut TestAppContext) {
		let (shell, visual) =
			cx.add_window_view(|w, cx| Shell::new(w, cx, ConnectionView::Stopped));

		shell.update(visual, |s, _| {
			s.visual_accounts_and_health();

			for (slot, account) in s.accounts.accounts.iter().take(2).enumerate() {
				let row = s.reset_cards.rows.get_mut(&account.account_id).unwrap();
				let key = IdempotencyKey::new("completed-card").unwrap();
				let result =
					ResetCardOperationResult::Completed { outcome: ResetCardOutcome::Reset };
				let original = row.visible_cards().unwrap();
				let mut inventory = row.inventory.clone();
				let Some(ResetCardInventoryResult::Available { cards, .. }) = &mut inventory else {
					panic!("fixture inventory");
				};
				let card = cards.remove(slot).descriptor;

				row.begin_use(card);

				row.pending_key = Some(key.clone());

				row.apply(
					Update::observed(
						inventory.clone(),
						Some(ResetCardOperationResult::Prepared),
						Some(key.clone()),
					),
					false,
					Instant::now(),
				);

				assert_eq!(row.visible_cards().unwrap(), original);
				assert!(row.feedback(true, Instant::now()).is_none());
				assert!(!row.contains(card));
				assert!(!row.usable(account, card));

				row.apply(
					Update::observed(inventory, Some(result), Some(key)),
					false,
					Instant::now(),
				);

				assert_eq!(row.visible_cards().unwrap(), original);
				assert!(!row.usable(account, card));

				row.receipt = None;

				assert_eq!(row.visible_cards().unwrap().1, [original.1[1 - slot]]);
			}
		});
	}

	#[gpui::test]
	fn a_missing_inventory_preserves_only_the_reset_layout(cx: &mut TestAppContext) {
		let (shell, visual) =
			cx.add_window_view(|w, cx| Shell::new(w, cx, ConnectionView::Stopped));

		shell.update(visual, |s, _| {
			s.visual_accounts_and_health();

			let account = &s.accounts.accounts[0];
			let row = s.reset_cards.rows.get_mut(&account.account_id).unwrap();
			let original = row.visible_cards().unwrap();
			let key = IdempotencyKey::new("lost-inventory").unwrap();
			let unavailable = ResetCardInventoryResult::Unavailable {
				error: ResetCardError::ProviderUnavailable,
			};

			row.begin_use(original.1[1]);

			row.pending_key = Some(key.clone());

			for result in [
				ResetCardOperationResult::Prepared,
				ResetCardOperationResult::Completed { outcome: ResetCardOutcome::Reset },
			] {
				row.apply(
					Update::observed(Some(unavailable.clone()), Some(result), Some(key.clone())),
					false,
					Instant::now(),
				);

				assert_eq!(row.visible_cards().as_ref(), Some(&original));
				assert!(row.feedback(true, Instant::now()).is_none());
				assert!(row.progress(original.1[1]).is_some());
				assert!(original.1.iter().all(|card| !row.usable(account, *card)));
			}

			row.receipt = None;

			assert!(row.visible_cards().is_none());
		});
	}

	#[gpui::test]
	fn a_refused_card_waits_for_fresh_inventory_without_blocking_its_neighbor(
		cx: &mut TestAppContext,
	) {
		let (shell, visual) =
			cx.add_window_view(|w, cx| Shell::new(w, cx, ConnectionView::Stopped));

		shell.update(visual, |s, cx| {
			s.visual_accounts_and_health();

			let account = s.accounts.accounts[0].clone();
			let id = account.account_id.clone();
			let row = s.reset_cards.rows.get_mut(&id).unwrap();
			let inventory = row.inventory.clone();
			let card = ResetCardDescriptorDto::new(1, 4_102_444_800).unwrap();
			let other = ResetCardDescriptorDto::new(2, 4_105_123_200).unwrap();
			let key = IdempotencyKey::new("refused-card").unwrap();
			let now = Instant::now();
			let result =
				ResetCardOperationResult::Completed { outcome: ResetCardOutcome::NoCredit };

			row.pending_key = Some(key.clone());

			row.begin_use(card);
			row.apply(
				Update::observed(
					inventory.clone(),
					Some(ResetCardOperationResult::Prepared),
					Some(key.clone()),
				),
				false,
				now,
			);

			assert!(row.feedback(true, now).is_none(), "the card already shows progress");
			assert!(!row.usable(&account, other));

			row.apply(Update::observed(inventory.clone(), Some(result), Some(key)), false, now);

			let expiry = super::date(card.expires_at_unix_seconds().unwrap());

			for menu in [false, true] {
				let result = row.feedback(menu, now).unwrap();

				assert!(result.contains("unavailable"));
				assert!(result.contains(&expiry), "the user can already be on another date");
			}

			assert!(!row.usable(&account, card));
			assert!(row.usable(&account, other));

			s.tap_reset_card(id.clone(), card, account.account_revision, cx);

			assert!(s.reset_cards.confirmation.is_none());

			let row = s.reset_cards.rows.get_mut(&id).unwrap();

			row.apply(
				Update::observed(inventory, Some(ResetCardOperationResult::NotFound), None),
				false,
				now,
			);

			assert!(row.usable(&account, card));
		});
	}

	#[gpui::test]
	fn missing_inventory_rechecks_without_showing_a_provider_failure(cx: &mut TestAppContext) {
		let (shell, visual) =
			cx.add_window_view(|w, cx| Shell::new(w, cx, ConnectionView::Stopped));

		shell.update(visual, |s, cx| {
			s.visual_accounts_and_health();

			let account = s.accounts.accounts[0].clone();
			let now = Instant::now();
			let mut row = s.reset_cards.rows.remove(&account.account_id).unwrap();
			let available = row.inventory.take().unwrap();
			let missing = ResetCardInventoryResult::Unavailable {
				error: ResetCardError::ProviderUnavailable,
			};

			row.checked = Some(now);
			row.observation_generation = 7;

			row.accept_availability(Some(missing.clone()), false, now);

			assert!(!row.read_due(account.account_revision, 7, now));
			assert!(row.read_due(account.account_revision, 8, now));
			assert!(row.read_due(account.account_revision, 7, now + super::INVENTORY_WARMUP_RETRY));

			s.reset_cards.rows.insert(account.account_id.clone(), row);

			assert!(super::row(s, &account, cx).is_none(), "the cache has not loaded yet");

			let row = s.reset_cards.rows.get_mut(&account.account_id).unwrap();

			row.accept_availability(Some(missing), false, now + super::INVENTORY_WARMUP_RETRY);

			assert!(!row.availability_warming(now + super::INVENTORY_WARMUP));

			row.accept_availability(
				Some(ResetCardInventoryResult::ObservationFailed {
					account_id: account.account_id.clone(),
					account_revision: account.account_revision,
					five_hour_quota: account.five_hour_quota,
					seven_day_quota: account.seven_day_quota,
					error: ResetCardError::ProviderUnavailable,
				}),
				false,
				now,
			);

			assert!(!row.read_due(account.account_revision, 7, now));
			assert!(row.read_due(account.account_revision, 8, now));
			assert!(super::row(s, &account, cx).is_some(), "a real provider failure is visible");

			let row = s.reset_cards.rows.get_mut(&account.account_id).unwrap();

			row.accept_availability(Some(available), false, now);

			assert!(row.availability_pending_since.is_none());
			assert!(super::row(s, &account, cx).is_some(), "the available cards are visible");
		});
	}

	#[gpui::test]
	fn opening_the_menu_rechecks_cached_warnings_before_showing_them(cx: &mut TestAppContext) {
		let (shell, visual) =
			cx.add_window_view(|w, cx| Shell::new(w, cx, ConnectionView::Stopped));

		shell.update(visual, |s, cx| {
			s.visual_accounts_and_health();

			let accounts = s.accounts.clone();
			let [first, second, third] = &accounts.accounts[..] else { panic!("fixture accounts") };
			let palette = super::MenuPalette {
				primary: gpui::rgb(0xffffff),
				secondary: gpui::rgb(0x888888),
				date: gpui::rgb(0xd6b99a),
				accent: gpui::rgb(0x007aff),
				warning: gpui::rgb(0xff9500),
			};
			let now = Instant::now();
			let available = s.reset_cards.rows[&first.account_id].inventory.clone();
			let failure = ResetCardInventoryResult::Unavailable {
				error: ResetCardError::InventoryIncomplete,
			};

			for account in [first, second] {
				let row = s.reset_cards.rows.get_mut(&account.account_id).unwrap();

				row.accept_availability(Some(failure.clone()), false, now);

				assert!(super::menu_row(s, account, palette, cx).is_some());
			}

			let key = IdempotencyKey::new("pending-reset").unwrap();

			s.reset_cards.rows.insert(
				third.account_id.clone(),
				super::CardRow {
					status: super::CardStatus::Pending(None),
					pending_key: Some(key.clone()),
					checked: Some(now),
					..Default::default()
				},
			);

			s.reset_cards.working = Some(super::ResetWork::Read {
				account: second.account_id.clone(),
				obsolete_warning: false,
			});

			let (sender, receiver) = mpsc::channel();

			s.reset_cards.updates = Some(receiver);

			s.set_menu_accounts_visible(true, cx);

			s.accounts = accounts.clone();

			for account in [first, second] {
				assert!(super::menu_row(s, account, palette, cx).is_none());
				assert!(s.reset_cards.rows[&account.account_id].read_due(
					account.account_revision,
					0,
					now
				));
			}

			assert!(super::menu_row(s, third, palette, cx).is_some());
			assert_eq!(s.reset_cards.rows[&third.account_id].pending_key.as_ref(), Some(&key));
			assert!(s.reset_cards.rows[&third.account_id].status.blocked());

			sender
				.send((
					second.account_id.clone(),
					Update::observed(
						Some(failure.clone()),
						Some(ResetCardOperationResult::NotFound),
						None,
					),
				))
				.unwrap();
			s.poll_reset_cards(cx);

			assert!(super::menu_row(s, second, palette, cx).is_none());

			for (account, inventory) in [(first, available), (second, Some(failure))] {
				let (sender, receiver) = mpsc::channel();

				sender
					.send((
						account.account_id.clone(),
						Update::observed(inventory, Some(ResetCardOperationResult::NotFound), None),
					))
					.unwrap();

				s.reset_cards.updates = Some(receiver);

				s.poll_reset_cards(cx);

				assert!(super::menu_row(s, first, palette, cx).is_some());

				let second_warning =
					s.reset_cards.rows[&second.account_id].feedback(true, Instant::now());

				assert_eq!(
					second_warning.as_deref(),
					(account == second).then_some("Reset card details are incomplete. Retrying…")
				);
			}
		});
	}

	#[gpui::test]
	fn rejected_request_is_cleared_without_unblocking_redemption(cx: &mut TestAppContext) {
		let (shell, visual) =
			cx.add_window_view(|w, cx| Shell::new(w, cx, ConnectionView::Stopped));

		shell.update(visual, |s, cx| {
			s.visual_accounts_and_health();

			let account = s.accounts.accounts[0].account_id.clone();
			let key = IdempotencyKey::new("rejected-request").unwrap();

			s.reset_cards.rows.get_mut(&account).unwrap().pending_key = Some(key);

			let (sender, receiver) = mpsc::channel();

			sender
				.send((account.clone(), Update::not_accepted("Rejected before acceptance")))
				.unwrap();

			s.reset_cards.updates = Some(receiver);

			s.poll_reset_cards(cx);

			let row = &s.reset_cards.rows[&account];

			assert!(
				row.pending_key.is_none(),
				"a rejected request cannot have a durable receipt to poll"
			);
			assert!(row.status.blocked(), "fresh account availability is still required");
			assert!(s.reset_cards.fills.is_empty());
			assert!(s.reset_cards.updates.is_none(), "polling must not resend the command");

			let inventory = s.reset_cards.rows[&account].inventory.clone();
			let (sender, receiver) = mpsc::channel();

			sender
				.send((
					account.clone(),
					Update::observed(inventory, Some(ResetCardOperationResult::NotFound), None),
				))
				.unwrap();

			s.reset_cards.updates = Some(receiver);

			s.poll_reset_cards(cx);

			assert!(
				!s.reset_cards.rows[&account].status.blocked(),
				"a fresh inventory and no operation restore explicit confirmation"
			);
			assert!(s.reset_cards.rows[&account].pending_key.is_none());
			assert!(s.reset_cards.fills.is_empty());
			assert!(s.reset_cards.updates.is_none());
		});
	}

	#[test]
	fn inventory_checks_leave_other_accounts_interactive_without_overlapping_uses() {
		let first = EntityId::new("first").unwrap();
		let second = EntityId::new("second").unwrap();
		let mut cards = reset_cards::ResetCardsPanel {
			working: Some(reset_cards::ResetWork::Read {
				account: first.clone(),
				obsolete_warning: false,
			}),
			..Default::default()
		};

		assert!(!cards.permits_confirmation(&first));
		assert!(cards.permits_confirmation(&second));

		cards.working = Some(reset_cards::ResetWork::Consume);

		assert!(!cards.permits_confirmation(&first));
		assert!(!cards.permits_confirmation(&second));
	}

	#[test]
	fn failed_or_uncertain_status_reads_keep_the_exact_request() {
		let key = IdempotencyKey::new("uncertain-request").unwrap();

		for state in [
			None,
			Some(ResetCardOperationResult::NotFound),
			Some(ResetCardOperationResult::EffectAmbiguous),
		] {
			let update = Update::observed(None, state, Some(key.clone()));

			assert!(update.status.blocked());
			assert!(update.status.needs_attention());
			assert!(
				matches!(update.pending_key, PendingKeyUpdate::Set(ref current) if current == &key)
			);
		}
	}

	#[test]
	fn missing_inventory_keeps_redemption_blocked() {
		for state in [Some(ResetCardOperationResult::NotFound), None] {
			let update = Update::observed(None, state, None);

			assert!(
				update.status.blocked(),
				"a failed inventory read must not re-enable stale cards"
			);
			assert!(!update.status.needs_attention());

			let now = Instant::now();
			let mut row =
				super::CardRow { status: update.status, checked: Some(now), ..Default::default() };

			row.accept_availability(update.inventory, true, now);

			assert_eq!(row.feedback(true, now), None);
			assert_eq!(
				row.feedback(true, now + super::INVENTORY_WARMUP).as_deref(),
				Some("Could not check reset card status. Retrying…")
			);
		}
	}

	#[test]
	fn missing_or_ambiguous_receipts_block_new_redemption() {
		let inventory = Some(ResetCardInventoryResult::Unavailable {
			error: ResetCardError::ProviderUnavailable,
		});

		for state in [
			None,
			Some(ResetCardOperationResult::EffectAmbiguous),
			Some(ResetCardOperationResult::NotFound),
		] {
			let key = IdempotencyKey::new("existing-reset").unwrap();

			assert!(Update::observed(inventory.clone(), state, Some(key)).status.blocked());
			assert_eq!(
				Update::observed(inventory.clone(), state, None).status.blocked(),
				state != Some(ResetCardOperationResult::NotFound)
			);
		}
	}

	#[test]
	fn confirmation_is_bound_to_account_card_revision_and_deadline() {
		let id = EntityId::new("21000000-0000-4000-8000-000000000099").unwrap();
		let other = EntityId::new("21000000-0000-4000-8000-000000000098").unwrap();
		let card = ResetCardDescriptorDto::new(1, 4_102_444_800).unwrap();
		let mut c = Confirmation {
			account: id.clone(),
			descriptor: card,
			revision: EntityRevision(1),
			started: Instant::now(),
		};

		assert!(c.matches(&id, card, EntityRevision(1)));
		assert!(!c.matches(&other, card, EntityRevision(1)));
		assert!(!c.matches(&id, card, EntityRevision(2)));

		c.started -= Duration::from_secs(6);

		assert!(!c.matches(&id, card, EntityRevision(1)));
	}

	#[test]
	fn a_failed_reset_identifies_the_submitted_card_even_after_paging() {
		let failure = ResetCardOperationResult::FailedBeforeEffect {
			error: ResetCardError::ProviderUnavailable,
		};

		for expiry in [Some(4_102_444_800), None] {
			let card = ResetCardDescriptorDto::new(1, expiry).unwrap();
			let label = expiry.map(super::date).unwrap_or_else(|| "no expiry".into());
			let result = reset_cards::operation_feedback(Some(failure), Some(card));

			assert!(result.contains("reset failed"));
			assert!(result.contains(&label));
			assert!(result.contains("was not used"));
		}
	}

	#[test]
	fn completed_receipt_reports_the_exact_outcome() {
		let state =
			ResetCardOperationResult::Completed { outcome: ResetCardOutcome::NothingToReset };

		assert!(reset_cards::terminal(state));

		let feedback = reset_cards::operation_feedback(Some(state), None);

		assert!(feedback.contains("card was not used"));
	}
}
#[cfg(test)]
mod render_tests {
	use std::{
		cell::RefCell,
		rc::Rc,
		thread,
		time::{Duration, Instant},
	};

	use gpui::{self, Modifiers, MouseButton, TestAppContext};

	use crate::{
		client_lifecycle::ConnectionView,
		shell::{Destination, Shell, menubar_panel::MenuBarPanel},
		ui_frame,
	};
	use decodex_protocol::{
		AccountQuotaStateDto, ResetCardDescriptorDto, ResetCardInventoryResult,
		ResetCardOperationResult, ResetCardOutcome,
	};

	#[gpui::test]
	fn empty_label_requires_a_confirmed_zero_count(cx: &mut TestAppContext) {
		let (shell, w) = cx.add_window_view(|w, cx| Shell::new(w, cx, ConnectionView::Stopped));
		let id = shell.update(w, |s, cx| {
			s.open_settings(Destination::Accounts, cx);
			s.visual_accounts_and_health();
			s.accounts.accounts.truncate(1);

			let id = s.accounts.accounts[0].account_id.clone();

			s.expanded_accounts.insert(id.clone());

			id
		});

		w.simulate_resize(gpui::size(gpui::px(1_200.), gpui::px(900.)));

		let selector = "reset-cards-empty-70000000-0000-4000-8000-000000000001";

		for (count, complete, visible) in
			[(Some(0), true, true), (None, true, false), (Some(0), false, false)]
		{
			shell.update(w, |s, cx| {
				let row = s.reset_cards.rows.get_mut(&id).unwrap();
				let Some(ResetCardInventoryResult::Available {
					cards,
					reported_available_count,
					details_complete,
					..
				}) = &mut row.inventory
				else {
					panic!("missing inventory fixture");
				};

				cards.clear();

				*reported_available_count = count;
				*details_complete = complete;

				cx.notify();
			});

			settle(w);

			assert_eq!(w.debug_bounds(selector).is_some(), visible);
		}
	}

	#[gpui::test]
	fn escape_after_tab_cancels_the_card_before_dismissing_settings(cx: &mut TestAppContext) {
		cx.update(crate::shell::bind_keys);

		let (shell, w) = cx.add_window_view(|w, cx| Shell::new(w, cx, ConnectionView::Stopped));

		shell.update(w, |s, cx| {
			s.open_settings(Destination::Accounts, cx);
			s.visual_accounts_and_health();
			s.expanded_accounts.insert(s.accounts.accounts[0].account_id.clone());
			cx.notify();
		});
		w.simulate_resize(gpui::size(gpui::px(1_200.), gpui::px(900.)));

		settle(w);

		let card = w.debug_bounds("reset-card-70000000-0000-4000-8000-000000000001-0").unwrap();

		w.simulate_click(card.center(), Default::default());
		w.simulate_keystrokes("tab");

		settle(w);

		assert!(shell.read_with(w, |s, _| s.reset_cards.confirmation.is_some()));

		w.simulate_keystrokes("escape");

		settle(w);

		assert!(
			shell.read_with(w, |s, _| s.settings_open() && s.reset_cards.confirmation.is_none())
		);

		w.simulate_click(card.center(), Default::default());
		shell.update(w, |s, cx| {
			assert!(s.reset_cards.confirmation.is_some());

			s.close_overlay(cx);

			assert!(s.reset_cards.confirmation.is_none());
		});
	}

	#[gpui::test]
	fn a_single_card_keeps_its_frame_and_label_until_success_expires(cx: &mut TestAppContext) {
		let (shell, _) = cx.add_window_view(|w, cx| Shell::new(w, cx, ConnectionView::Stopped));
		let frames = Rc::new(RefCell::new(Vec::new()));
		let record = frames.clone();
		let (_panel, w) = cx.add_window_view(|_, cx| {
			MenuBarPanel::new(shell.downgrade(), cx).with_layout(Rc::new(move |_, layout| {
				record.replace(layout.cards.iter().map(|c| c.bounds).collect());
			}))
		});

		shell.update(w, |s, cx| {
			s.visual_accounts_and_health();

			s.menu_accounts.visible = true;

			let id = s.accounts.accounts[0].account_id.clone();
			let row = s.reset_cards.rows.get_mut(&id).unwrap();
			let Some(ResetCardInventoryResult::Available {
				cards, reported_available_count, ..
			}) = &mut row.inventory
			else {
				panic!("missing inventory fixture");
			};

			cards.truncate(1);

			*reported_available_count = Some(1);

			cx.notify();
		});

		settle(w);

		let pointer = frames.borrow()[1].origin + gpui::point(gpui::px(35.), gpui::px(14.));

		w.simulate_click(pointer, Default::default());

		settle(w);

		let action = "reset-card-70000000-0000-4000-8000-000000000001-0";
		let detail = "reset-card-feedback-70000000-0000-4000-8000-000000000001";
		let original = frames.borrow().clone();
		let button = w.debug_bounds(action).unwrap();
		let label = w.debug_bounds("reset-card-symbol").unwrap();
		let icon = w.debug_bounds("reset-card-icon").unwrap();
		let mut initial = None;

		w.simulate_click(button.center(), Default::default());

		settle(w);

		assert_eq!(w.debug_bounds(action), Some(button));
		assert!(shell.read_with(w, |s, _| s.reset_cards.confirmation.is_some()));

		for phase in [
			super::Progress::Resetting,
			super::Progress::Pending,
			super::Progress::Checking,
			super::Progress::Used,
		] {
			show_progress(&shell, w, phase, 0);

			assert_eq!(w.debug_bounds("reset-card-symbol"), Some(label));
			assert_eq!(w.debug_bounds("reset-card-icon"), Some(icon));
			assert_eq!(w.debug_bounds(action), Some(button));

			let origin = progress_origins(w, button);

			assert_eq!(*initial.get_or_insert(origin), origin);

			if phase == super::Progress::Checking {
				assert!(w.debug_bounds(detail).is_some());

				continue;
			}

			assert!(w.debug_bounds(detail).is_none());
			assert_eq!(*frames.borrow(), original);
		}

		shell.update(w, |s, cx| {
			let id = &s.accounts.accounts[0].account_id;
			let row = s.reset_cards.rows.get_mut(id).unwrap();
			let Some(ResetCardInventoryResult::Available {
				cards, reported_available_count, ..
			}) = &mut row.inventory
			else {
				panic!("missing inventory fixture");
			};

			cards.clear();

			*reported_available_count = Some(0);

			cx.notify();
		});

		settle(w);

		assert_eq!(w.debug_bounds(action), Some(button));

		expire_success(&shell, w);

		assert!(w.debug_bounds(action).is_none());
		assert!(w.debug_bounds("reset-card-symbol").is_none());
		assert_eq!(w.debug_bounds("reset-card-icon"), Some(icon));
		assert!(w.debug_bounds("reset-cards-empty-70000000-0000-4000-8000-000000000001").is_some());
	}

	#[gpui::test]
	fn a_card_without_an_expiry_keeps_the_next_date_in_place(cx: &mut TestAppContext) {
		let (shell, w) = cx.add_window_view(|w, cx| Shell::new(w, cx, ConnectionView::Stopped));

		shell.update(w, |s, cx| {
			s.open_settings(Destination::Accounts, cx);
			s.visual_accounts_and_health();

			let id = s.accounts.accounts[0].account_id.clone();
			let row = s.reset_cards.rows.get_mut(&id).unwrap();
			let Some(ResetCardInventoryResult::Available { cards, .. }) = &mut row.inventory else {
				panic!("missing inventory fixture");
			};

			cards[0].descriptor = ResetCardDescriptorDto::new(1, None).unwrap();

			s.expanded_accounts.insert(id);
			cx.notify();
		});

		w.simulate_resize(gpui::size(gpui::px(1_200.), gpui::px(900.)));

		settle(w);

		let action = "reset-card-70000000-0000-4000-8000-000000000001-0";
		let button = w.debug_bounds(action).unwrap();
		let neighbor = "reset-card-70000000-0000-4000-8000-000000000001-1";
		let next = w.debug_bounds(neighbor).unwrap();
		let mut initial = None;

		for phase in [super::Progress::Resetting, super::Progress::Checking, super::Progress::Used]
		{
			show_progress(&shell, w, phase, 0);

			let origin = progress_origins(w, button);

			assert_eq!(*initial.get_or_insert(origin), origin);
			assert_eq!(w.debug_bounds(action), Some(button));
			assert_eq!(w.debug_bounds(neighbor), Some(next));
		}
	}

	#[gpui::test]
	fn a_reset_status_shows_the_card_expiry_only_on_hover_and_ignores_clicks(
		cx: &mut TestAppContext,
	) {
		let (shell, w) = cx.add_window_view(|w, cx| Shell::new(w, cx, ConnectionView::Stopped));

		shell.update(w, |s, cx| {
			s.open_settings(Destination::Accounts, cx);
			s.visual_accounts_and_health();
			s.expanded_accounts.insert(s.accounts.accounts[0].account_id.clone());
			cx.notify();
		});
		w.simulate_resize(gpui::size(gpui::px(1_200.), gpui::px(900.)));

		settle(w);

		let trigger = "reset-card-70000000-0000-4000-8000-000000000001-1";
		let date = w.debug_bounds(trigger).unwrap();

		w.simulate_mouse_move(date.center(), None, Default::default());

		show_progress(&shell, w, super::Progress::Resetting, 1);
		settle(w);

		assert!(w.debug_bounds("hover-hint-surface").is_none());

		w.simulate_mouse_move(
			date.center() + gpui::point(gpui::px(2.), gpui::px(0.)),
			None,
			Default::default(),
		);
		w.run_until_parked();
		w.executor().advance_clock(Duration::from_millis(500));
		w.run_until_parked();
		w.update(ui_frame::draw_current_frame);

		assert!(w.debug_bounds("hover-hint-surface").is_some());
		assert_eq!(w.debug_bounds(trigger), Some(date));

		w.simulate_click(date.center(), Default::default());

		assert!(shell.read_with(w, |s, _| s.reset_cards.confirmation.is_none()));

		show_progress(&shell, w, super::Progress::Checking, 1);

		let detail = "reset-card-feedback-70000000-0000-4000-8000-000000000001";

		verify_result_hint(w, trigger, detail);
		verify_result_hint(w, "reset-card-70000000-0000-4000-8000-000000000001-0", detail);
	}

	fn verify_result_hint(
		w: &mut gpui::VisualTestContext,
		trigger: &'static str,
		detail: &'static str,
	) {
		let control = w.debug_bounds(trigger).unwrap();
		let message = w.debug_bounds(detail).unwrap();

		w.simulate_mouse_move(gpui::point(gpui::px(1.), gpui::px(1.)), None, Default::default());
		w.simulate_mouse_move(control.center(), None, Default::default());
		w.run_until_parked();
		w.executor().advance_clock(Duration::from_millis(500));
		w.run_until_parked();
		w.update(ui_frame::draw_current_frame);

		let hint = w.debug_bounds("hover-hint-surface").unwrap();

		assert!(!hint.intersects(&control));
		assert!(!hint.intersects(&message), "{hint:?} covers {message:?}");

		settle(w);

		assert_eq!(w.debug_bounds("hover-hint-surface"), Some(hint));
		assert_eq!(w.debug_bounds(trigger), Some(control));
		assert_eq!(w.debug_bounds(detail), Some(message));
	}

	#[gpui::test]
	fn accounts_reveals_a_new_reset_result_below_the_last_visible_date(cx: &mut TestAppContext) {
		let (shell, w) = cx.add_window_view(|w, cx| Shell::new(w, cx, ConnectionView::Stopped));

		shell.update(w, |s, cx| {
			s.open_settings(Destination::Accounts, cx);
			s.visual_accounts_and_health();
			s.expanded_accounts.insert(s.accounts.accounts[0].account_id.clone());
			cx.notify();
		});
		w.simulate_resize(gpui::size(gpui::px(942.), gpui::px(480.)));

		settle(w);

		let action = "reset-card-70000000-0000-4000-8000-000000000001-1";
		let detail = "reset-card-feedback-70000000-0000-4000-8000-000000000001";
		let viewport = w.debug_bounds("account-list").unwrap();
		let card = w.debug_bounds(action).unwrap();
		let delta = viewport.bottom() - gpui::px(4.) - card.bottom();

		w.simulate_event(gpui::ScrollEvent {
			position: viewport.center(),
			delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), delta)),
			..Default::default()
		});

		settle(w);

		let card = w.debug_bounds(action).unwrap();

		assert!(viewport.contains(&card.center()), "{card:?} in {viewport:?}");

		show_progress(&shell, w, super::Progress::Resetting, 1);

		assert_eq!(w.debug_bounds(action), Some(card));

		show_progress(&shell, w, super::Progress::Checking, 1);
		settle(w);

		let warning = w.debug_bounds(detail).unwrap();

		assert!(w.debug_bounds(action).unwrap().top() >= viewport.top());
		assert!(warning.bottom() <= viewport.bottom(), "{warning:?} in {viewport:?}");
	}

	#[gpui::test]
	fn a_short_menu_reveals_the_reset_warning_without_trapping_scroll(cx: &mut TestAppContext) {
		cx.update(crate::shell::bind_keys);

		let (shell, _) = cx.add_window_view(|w, cx| Shell::new(w, cx, ConnectionView::Stopped));
		let layout = Rc::new(RefCell::new(None));
		let capture = layout.clone();
		let (panel, w) = cx.add_window_view(|_, cx| {
			MenuBarPanel::new(shell.downgrade(), cx).with_layout(Rc::new(move |_, layout| {
				capture.replace(layout.cards.get(1).cloned());
			}))
		});

		shell.update(w, |s, cx| {
			s.visual_accounts_and_health();
			s.accounts.accounts.truncate(1);

			s.menu_accounts.visible = true;

			cx.notify();
		});

		panel.update(w, |p, cx| p.set_available_height(250., cx));

		settle(w);

		let account = layout.borrow().clone().unwrap();
		let pointer = account.bounds.origin + gpui::point(gpui::px(35.), gpui::px(14.));
		let action = "reset-card-70000000-0000-4000-8000-000000000001-0";
		let detail = "reset-card-feedback-70000000-0000-4000-8000-000000000001";

		w.simulate_click(pointer, Default::default());

		settle(w);

		for _ in 0..12 {
			w.simulate_keystrokes("tab");

			settle(w);

			if w.debug_bounds(action).unwrap().bottom()
				<= layout.borrow().as_ref().unwrap().clip.bottom()
			{
				break;
			}
		}

		let viewport = layout.borrow().as_ref().unwrap().clip;
		let card = w.debug_bounds(action).unwrap();

		assert!(card.bottom() <= viewport.bottom(), "{card:?} in {viewport:?}");

		show_progress(&shell, w, super::Progress::Resetting, 0);
		show_progress(&shell, w, super::Progress::Checking, 0);
		settle(w);

		let viewport = layout.borrow().as_ref().unwrap().clip;
		let warning = w.debug_bounds(detail).unwrap();

		assert!(w.debug_bounds(action).unwrap().top() >= viewport.top());
		assert!(warning.bottom() <= viewport.bottom(), "{warning:?} in {viewport:?}");

		verify_result_hint(w, action, detail);

		w.simulate_event(gpui::ScrollEvent {
			position: viewport.center(),
			delta: gpui::ScrollDelta::Lines(gpui::point(0., 80.)),
			..Default::default()
		});

		settle(w);

		assert!(w.debug_bounds(detail).unwrap().bottom() > viewport.bottom());
	}

	#[gpui::test]
	fn menu_progress_keeps_the_chip_and_next_account_in_place(cx: &mut TestAppContext) {
		cx.update(crate::shell::bind_keys);

		let (shell, _) = cx.add_window_view(|w, cx| Shell::new(w, cx, ConnectionView::Stopped));
		let frames = Rc::new(RefCell::new(Vec::new()));
		let record = frames.clone();
		let (_panel, w) = cx.add_window_view(|_, cx| {
			MenuBarPanel::new(shell.downgrade(), cx).with_layout(Rc::new(move |_, layout| {
				record.replace(layout.cards.iter().map(|c| c.bounds).collect());
			}))
		});

		shell.update(w, |s, cx| {
			s.visual_accounts_and_health();

			s.menu_accounts.visible = true;

			cx.notify();
		});

		settle(w);

		let pointer = frames.borrow()[1].origin + gpui::point(gpui::px(35.), gpui::px(14.));

		w.simulate_click(pointer, Default::default());

		settle(w);

		let selector = "reset-card-70000000-0000-4000-8000-000000000001-0";
		let detail = "reset-card-feedback-70000000-0000-4000-8000-000000000001";
		let chip = w.debug_bounds(selector).unwrap();
		let icon = w.debug_bounds("reset-card-icon").unwrap();
		let paged = w.debug_bounds("reset-cards-next").is_some();
		let neighbor = "reset-card-70000000-0000-4000-8000-000000000001-1";
		let original = frames.borrow().clone();

		w.simulate_click(chip.center(), Default::default());

		settle(w);

		assert!(shell.read_with(w, |s, _| s.reset_cards.confirmation.is_some()));
		assert_eq!(w.debug_bounds(selector), Some(chip));

		w.simulate_keystrokes("shift-tab escape");

		settle(w);

		assert!(shell.read_with(w, |s, _| s.reset_cards.confirmation.is_none()));
		assert_eq!(w.debug_bounds(selector), Some(chip));

		w.simulate_click(chip.center(), Default::default());

		settle(w);

		assert!(shell.read_with(w, |s, _| s.reset_cards.confirmation.is_some()));

		w.simulate_click(pointer, Default::default());

		settle(w);

		assert!(shell.read_with(w, |s, _| s.reset_cards.confirmation.is_none()));

		w.simulate_click(pointer, Default::default());

		settle(w);

		for slot in [0, 1] {
			if slot == 1
				&& let Some(arrow) = w.debug_bounds("reset-cards-next")
			{
				w.simulate_click(arrow.center(), Default::default());

				settle(w);
			}

			let first = w.debug_bounds(selector).unwrap();
			let second = w.debug_bounds(neighbor).unwrap();
			let selected = if slot == 0 { first } else { second };
			let mut initial = None;

			for phase in
				[super::Progress::Resetting, super::Progress::Pending, super::Progress::Used]
			{
				show_progress(&shell, w, phase, slot);

				let origin = progress_origins(w, selected);

				assert_eq!(*initial.get_or_insert(origin), origin);
				assert_eq!(w.debug_bounds("reset-card-icon"), Some(icon));
				assert_eq!(w.debug_bounds(selector), Some(first));
				assert_eq!(w.debug_bounds(neighbor), Some(second));
				assert!(w.debug_bounds(detail).is_none());
				assert_eq!(*frames.borrow(), original);
			}
		}

		expire_success(&shell, w);

		let remaining = w.debug_bounds(selector).unwrap();

		assert!(w.debug_bounds(neighbor).is_none());
		assert_eq!(w.debug_bounds("reset-card-icon"), Some(icon));
		assert_eq!(remaining.size, chip.size);
		assert_eq!(*frames.borrow(), original);

		if !paged {
			assert_eq!(remaining, chip);
		}

		show_blocked_warning(&shell, w);

		let message = w.debug_bounds(detail).unwrap();
		let cards = frames.borrow().clone();

		assert!(message.top() > chip.bottom());
		assert!(message.left() >= cards[1].left() && message.right() <= cards[1].right());
		assert!(message.bottom() < cards[1].bottom() && cards[1].bottom() < cards[2].top());

		verify_folded_warning(shell, w, pointer);
	}

	fn expire_success(shell: &gpui::Entity<Shell>, w: &mut gpui::VisualTestContext) {
		shell.update(w, |s, cx| {
			let id = &s.accounts.accounts[0].account_id;
			let row = s.reset_cards.rows.get_mut(id).unwrap();

			row.receipt.as_mut().unwrap().at = Instant::now() - Duration::from_millis(1_200);

			s.reconcile_reset_card_selection(cx);
		});

		settle(w);
	}

	fn show_blocked_warning(shell: &gpui::Entity<Shell>, w: &mut gpui::VisualTestContext) {
		shell.update(w, |s, cx| {
			let id = &s.accounts.accounts[0].account_id;
			let row = s.reset_cards.rows.get_mut(id).unwrap();

			row.status = super::CardStatus::Blocked(
				"Decodex cannot verify this reset. Keep the recovery file for support.".into(),
			);
			row.used = None;

			cx.notify();
		});

		settle(w);
	}

	fn progress_origins(
		w: &mut gpui::VisualTestContext,
		frame: gpui::Bounds<gpui::Pixels>,
	) -> (gpui::Point<gpui::Pixels>, gpui::Point<gpui::Pixels>) {
		let icon = w.debug_bounds("reset-progress-content").unwrap();
		let caption = w.debug_bounds("reset-progress-caption").unwrap();

		assert!(frame.contains(&icon.origin));
		assert!(caption.right() < frame.right(), "{caption:?} must fit inside {frame:?}");

		(icon.origin, caption.origin)
	}

	fn show_progress(
		shell: &gpui::Entity<Shell>,
		w: &mut gpui::VisualTestContext,
		phase: super::Progress,
		slot: usize,
	) {
		shell.update(w, |s, cx| {
			s.reset_cards.confirmation = None;

			let id = &s.accounts.accounts[0].account_id;
			let row = s.reset_cards.rows.get_mut(id).unwrap();

			row.receipt = None;
			row.used = None;

			let card = row.visible_cards().unwrap().1[slot];

			row.begin_use(card);

			row.status = match phase {
				super::Progress::Resetting => super::CardStatus::Using,
				super::Progress::Pending =>
					super::CardStatus::Pending(Some(ResetCardOperationResult::Prepared)),
				super::Progress::Checking => super::CardStatus::Pending(None),
				super::Progress::Used => {
					row.consuming = None;
					row.used = Some(card);
					row.receipt = Some(super::CardReceipt {
						card,
						result: ResetCardOperationResult::Completed {
							outcome: ResetCardOutcome::Reset,
						},
						at: Instant::now(),
					});

					super::CardStatus::Ready
				},
			};

			cx.notify();
		});

		settle(w);
	}

	fn settle(w: &mut gpui::VisualTestContext) {
		w.update(ui_frame::draw_current_frame);
		w.executor().advance_clock(Duration::from_millis(260));
		w.update(ui_frame::draw_frame);
	}

	fn verify_folded_warning(
		shell: gpui::Entity<Shell>,
		w: &mut gpui::VisualTestContext,
		pointer: gpui::Point<gpui::Pixels>,
	) {
		let trigger = "menu-account-notice-70000000-0000-4000-8000-000000000001";

		assert!(w.debug_bounds(trigger).is_none(), "the expanded warning is already visible");

		w.simulate_click(pointer, Default::default());

		settle(w);

		let warning = w.debug_bounds(trigger).expect("a folded account keeps its reset warning");

		w.simulate_resize(gpui::size(gpui::px(288.), warning.bottom() + gpui::px(16.)));
		w.update(ui_frame::draw_current_frame);
		w.simulate_click(warning.center(), Default::default());

		settle(w);

		let popup = w.debug_bounds("menu-notice-detail").expect("folded reset warning");

		assert!(popup.bottom() <= warning.top(), "leave the notice button visible");

		w.simulate_keystrokes("tab escape");

		settle(w);

		assert!(w.debug_bounds("menu-notice-detail").is_none());

		let warning = w.debug_bounds(trigger).expect("dismissing a notice keeps its source");

		w.simulate_click(warning.center(), Default::default());

		settle(w);

		assert!(w.debug_bounds("menu-notice-detail").is_some());

		shell.update(w, |s, cx| {
			let id = &s.accounts.accounts[0].account_id;

			s.reset_cards.rows.get_mut(id).unwrap().status = super::CardStatus::Ready;

			cx.notify();
		});

		settle(w);

		assert!(w.debug_bounds(trigger).is_none());
		assert!(w.debug_bounds("menu-notice-detail").is_none());
	}

	#[gpui::test]
	fn quota_rows_align_reset_values_and_hide_inapplicable_windows(cx: &mut TestAppContext) {
		let (shell, visual) =
			cx.add_window_view(|window, cx| Shell::new(window, cx, ConnectionView::Stopped));

		shell.update(visual, |shell, cx| {
			shell.visual_accounts_and_health();
			shell.accounts.accounts.truncate(1);

			shell.settings_selected = Destination::Accounts;

			shell.show_overlay(crate::shell::WorkspaceOverlay::Settings, cx);
			cx.notify();
		});

		visual.update(|window, cx| {
			window.resize(gpui::size(gpui::px(1_248.), gpui::px(840.)));
			window.draw(cx).clear(cx);
		});

		let five = visual.debug_bounds("quota-reset-5h").unwrap();
		let seven = visual.debug_bounds("quota-reset-7d").unwrap();

		assert_eq!(five.size.width, seven.size.width);
		assert_eq!(five.origin.x, seven.origin.x);
		assert!(five.bottom() < seven.top());

		for unavailable in [AccountQuotaStateDto::NotApplicable, AccountQuotaStateDto::Unknown] {
			shell.update(visual, |shell, cx| {
				shell.accounts.accounts[0].five_hour_quota.result = unavailable;

				cx.notify();
			});

			visual.update(crate::ui_frame::draw_current_frame);

			let next_seven = visual.debug_bounds("quota-reset-7d").unwrap();

			assert_eq!(next_seven.origin.x, seven.origin.x);
			assert_eq!(next_seven.size, seven.size);

			if unavailable == AccountQuotaStateDto::NotApplicable {
				assert!(visual.debug_bounds("quota-reset-5h").is_none());
				assert_eq!(next_seven.top(), five.top());
			} else {
				let next_five = visual.debug_bounds("quota-reset-5h").unwrap();

				assert_eq!(next_five, five, "unknown usage retains its row and value alignment");
				assert_eq!(next_seven, seven);
			}
		}
	}

	#[gpui::test]
	fn account_card_padding_last_row_and_drag_handle_have_distinct_targets(
		cx: &mut TestAppContext,
	) {
		let (shell, visual) =
			cx.add_window_view(|window, cx| Shell::new(window, cx, ConnectionView::Stopped));
		let last = shell.update(visual, |shell, cx| {
			shell.visual_accounts_and_health();

			shell.settings_selected = Destination::Accounts;

			shell.show_overlay(crate::shell::WorkspaceOverlay::Settings, cx);
			cx.notify();

			shell.accounts.accounts.last().unwrap().account_id.clone()
		});

		visual.update(|window, cx| {
			window.resize(gpui::size(gpui::px(1_248.), gpui::px(840.)));
			window.draw(cx).clear(cx);
		});

		let first = visual.debug_bounds("account-card-0").unwrap();
		let identity = visual.debug_bounds("account-identity-0").unwrap();
		let quota = visual.debug_bounds("account-quota-0").unwrap();

		assert!(identity.bottom() < quota.top(), "quota sits below the account header");
		assert!(first.bottom() > quota.bottom(), "the account surface contains its usage");

		// Click the outside padding of the last row repeatedly, including after its height changes.
		for expanded in [true, false, true, false] {
			let bounds = visual.debug_bounds("account-card-2").unwrap();

			visual.simulate_click(
				gpui::point(bounds.left() + gpui::px(3.), bounds.top() + gpui::px(3.)),
				Modifiers::default(),
			);
			shell.read_with(visual, |s, _| {
				assert_eq!(s.expanded_accounts.contains(&last), expanded)
			});
			visual.update(crate::ui_frame::draw_current_frame);

			thread::sleep(Duration::from_millis(250));

			visual.update(crate::ui_frame::draw_current_frame);
		}

		let handle = visual.debug_bounds("account-reorder-2").unwrap().center();

		visual.simulate_click(handle, Modifiers::default());
		shell.read_with(visual, |s, _| assert!(!s.expanded_accounts.contains(&last)));
		visual.simulate_mouse_down(handle, MouseButton::Left, Modifiers::default());
		visual.simulate_mouse_move(
			handle + gpui::point(gpui::px(0.), gpui::px(-20.)),
			MouseButton::Left,
			Modifiers::default(),
		);
		visual.update(|_, cx| assert!(cx.has_active_drag()));
		visual.simulate_mouse_up(handle, MouseButton::Left, Modifiers::default());
		shell.read_with(visual, |s, _| {
			assert!(
				!s.expanded_accounts.contains(&last),
				"A completed drag must not toggle disclosure"
			)
		});
	}

	#[gpui::test]
	fn short_settings_window_can_scroll_expanded_accounts_to_the_last_card(
		cx: &mut TestAppContext,
	) {
		let (shell, visual) =
			cx.add_window_view(|window, cx| Shell::new(window, cx, ConnectionView::Stopped));

		shell.update(visual, |s, cx| {
			s.open_settings(Destination::Accounts, cx);
		});

		let settings = &mut *visual;

		shell.update(settings, |s, cx| {
			s.visual_accounts_and_health();

			for account in s.accounts.accounts.iter().take(2) {
				s.expanded_accounts.insert(account.account_id.clone());
			}

			cx.notify();
		});
		settings.simulate_resize(gpui::size(gpui::px(920.), gpui::px(480.)));
		settings.update(|window, cx| {
			assert_eq!(window.viewport_size().height, gpui::px(480.));

			ui_frame::draw_current_frame(window, cx);
		});

		let viewport = settings.debug_bounds("account-list").unwrap();
		let last_card = "reset-card-70000000-0000-4000-8000-000000000002-0";
		let before = settings.debug_bounds(last_card).unwrap();

		assert!(
			before.bottom() > viewport.bottom(),
			"The fixture must overflow its viewport: viewport={viewport:?}, card={before:?}"
		);

		settings.simulate_event(gpui::ScrollEvent {
			position: viewport.center(),
			delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-1_000.))),
			..Default::default()
		});
		settings.update(crate::ui_frame::draw_frame);

		let after = settings.debug_bounds(last_card).unwrap();

		assert!(
			after.top() < before.top(),
			"Expanded accounts must scroll: viewport={viewport:?}, before={before:?}, after={after:?}"
		);
		assert!(after.bottom() <= viewport.bottom(), "The last Reset card must remain reachable");
	}

	#[gpui::test]
	fn multiple_account_disclosures_keep_cards_and_activity_independent(cx: &mut TestAppContext) {
		let (shell, visual) =
			cx.add_window_view(|window, cx| Shell::new(window, cx, ConnectionView::Stopped));
		let (first, second) = shell.update(visual, |shell, cx| {
			shell.visual_accounts_and_health();

			shell.settings_selected = Destination::Accounts;

			shell.show_overlay(crate::shell::WorkspaceOverlay::Settings, cx);

			let first = shell.accounts.accounts[0].account_id.clone();
			let second = shell.accounts.accounts[1].account_id.clone();

			shell.toggle_account_activity(first.clone(), cx);
			shell.toggle_account_activity(second.clone(), cx);

			(first, second)
		});

		visual.update(|window, cx| {
			window.resize(gpui::size(gpui::px(1_440.), gpui::px(1_000.)));
			window.draw(cx).clear(cx);
		});
		visual.executor().advance_clock(Duration::from_millis(250));
		visual.update(crate::ui_frame::draw_frame);

		for selector in [
			"account-activity-70000000-0000-4000-8000-000000000001",
			"account-activity-70000000-0000-4000-8000-000000000002",
			"reset-card-70000000-0000-4000-8000-000000000001-0",
			"reset-card-70000000-0000-4000-8000-000000000002-0",
		] {
			assert!(visual.debug_bounds(selector).is_some(), "{selector}");
		}

		let activity =
			visual.debug_bounds("account-activity-70000000-0000-4000-8000-000000000001").unwrap();

		visual.simulate_click(activity.center(), Modifiers::default());
		shell.read_with(visual, |s, _| {
			assert!(
				s.expanded_accounts.contains(&first),
				"Reading activity must not collapse its account"
			);
			assert!(s.expanded_accounts.contains(&second));
		});

		verify_account_disclosure_chips(&shell, visual, &first);

		shell.update(visual, |s, cx| s.toggle_account_activity(first.clone(), cx));
		visual.update(crate::ui_frame::draw_frame);
		visual.executor().advance_clock(Duration::from_millis(250));
		visual.update(crate::ui_frame::draw_frame);

		assert!(visual.debug_bounds("reset-card-70000000-0000-4000-8000-000000000001-0").is_none());
		assert!(visual.debug_bounds("reset-card-70000000-0000-4000-8000-000000000002-0").is_some());

		shell.update(visual, |s, cx| {
			assert!(s.reset_cards.confirmation.is_none(), "collapsing cancels confirmation");

			s.reset_cards.rows.get_mut(&second).unwrap().status = super::CardStatus::Unavailable;

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_frame);

		let blocked =
			visual.debug_bounds("reset-card-70000000-0000-4000-8000-000000000002-0").unwrap();

		visual.simulate_click(blocked.center(), Modifiers::default());
		shell.read_with(visual, |s, _| {
			assert!(s.reset_cards.confirmation.is_none());
			assert!(
				s.reset_cards.updates.is_none(),
				"Uncertain status must not dispatch a redemption"
			);
		});

		assert!(visual.debug_bounds("accounts-refresh").is_none());
		assert!(visual.debug_bounds("account-reset-cards-0").is_none());
	}

	fn verify_account_disclosure_chips(
		shell: &gpui::Entity<Shell>,
		visual: &mut gpui::VisualTestContext,
		first: &decodex_protocol::EntityId,
	) {
		let chip =
			visual.debug_bounds("reset-card-70000000-0000-4000-8000-000000000001-0").unwrap();
		let border = |visual: &mut gpui::VisualTestContext| {
			visual.update(|window, _| {
				let center = chip.scale(window.scale_factor()).center();

				window
					.painted_quads()
					.into_iter()
					.rev()
					.find(|quad| quad.bounds.contains(&center) && quad.border_color.a > 0.)
					.expect("painted reset card border")
					.border_color
			})
		};
		let ready_border = border(visual);

		shell.update(visual, |s, cx| {
			s.reset_cards.working =
				Some(super::ResetWork::Read { account: first.clone(), obsolete_warning: false });

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_frame);

		assert_eq!(
			visual.debug_bounds("reset-card-70000000-0000-4000-8000-000000000001-0"),
			Some(chip)
		);
		assert_eq!(border(visual), ready_border, "an inventory read keeps the card's ink");

		visual.simulate_click(chip.center(), Modifiers::default());

		shell.update(visual, |s, cx| {
			assert!(s.reset_cards.confirmation.is_none());

			s.reset_cards.working = None;

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_frame);
		visual.simulate_click(chip.center(), Modifiers::default());
		shell.read_with(visual, |s, _| {
			assert_eq!(s.reset_cards.confirmation.as_ref().map(|c| &c.account), Some(first));
			assert!(s.reset_cards.updates.is_none(), "First click must not send a request");
			assert!(
				s.expanded_accounts.contains(first),
				"Card clicks must not collapse the account"
			);
		});
		visual.update(crate::ui_frame::draw_frame);

		assert_eq!(
			visual.debug_bounds("reset-card-70000000-0000-4000-8000-000000000001-0"),
			Some(chip)
		);
	}
}
