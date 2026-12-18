//! Inline account Reset Cards. The service owns receipts and recovery.
#[cfg(target_os = "macos")]
#[path = "reset_card_journal.rs"]
mod journal;
#[path = "menu_reset_card_strip.rs"] mod menu_strip;

#[cfg(target_os = "macos")] use std::path::PathBuf;
use std::{
	collections::HashMap,
	future::Future,
	sync::mpsc::{self, Receiver},
	time::{Duration, Instant},
};

use gpui::{
	self, AnyElement, Context, Div, InteractiveElement as _, IntoElement as _, KeyDownEvent,
	ParentElement as _, Rgba, Role, SharedString, Stateful, StatefulInteractiveElement as _,
	Styled as _, prelude::FluentBuilder as _,
};
use time::OffsetDateTime;
use tokio::runtime::Builder;

use crate::{
	accounts,
	shell::{
		self, Destination, Shell, WB_TEXT_MUTED,
		quota_meter::{self, ResetFill},
		workspace_symbols::{self, Symbol},
	},
	ui_feedback::{self, Feedback},
	ui_motion::HoverHint as _,
	ui_theme::{self, ColorScheme, SETTINGS_HELP_SIZE, TEXT, TEXT_MUTED, WARNING, typography},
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

	pub(super) fn cancel_confirmation(&mut self) {
		self.confirmation = None;
	}

	pub(super) fn recheck_menu_warnings(&mut self) {
		// Keep the card and quota snapshot while its warning waits for a fresh reply.
		for (account, row) in &mut self.rows {
			if !row.operation_warning && row.availability_warning().is_some() {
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

	fn chip(self, index: usize, phase: ChipPhase, enabled: bool) -> Stateful<Div> {
		let dark = self.primary.r > 0.5;
		let ink = match phase {
			ChipPhase::Available => self.date,
			ChipPhase::Armed => self.warning,
			ChipPhase::Using | ChipPhase::Used => self.accent,
		};
		let (fill, border) = match phase {
			ChipPhase::Using | ChipPhase::Armed => (
				ink.opacity(if dark { 0.12 } else { 0.09 }),
				ink.opacity(if dark { 0.72 } else { 0.62 }),
			),
			ChipPhase::Available | ChipPhase::Used =>
				(self.primary.opacity(0.), self.primary.opacity(if dark { 0.15 } else { 0.18 })),
		};

		gpui::div()
			.id(("reset-card", index))
			.role(Role::Button)
			.h(gpui::px(20.))
			.px(gpui::px(4.))
			.flex_none()
			.flex()
			.items_center()
			.justify_center()
			.whitespace_nowrap()
			.rounded(gpui::px(6.))
			.border_1()
			.border_color(border)
			.bg(fill)
			.font_family(typography::text_family())
			.text_size(typography::text_size(11.))
			.text_color(ink.opacity(if phase == ChipPhase::Using { 0.75 } else { 1. }))
			.opacity(if enabled || phase == ChipPhase::Using { 1. } else { 0.46 })
			.when(enabled, |b| {
				b.cursor_pointer()
					.active(|s| s.opacity(0.76))
					.focus_visible(move |s| s.border_color(self.accent))
			})
	}
}

#[derive(Default)]
struct CardRow {
	inventory: Option<ResetCardInventoryResult>,
	source_revision: Option<EntityRevision>,
	checked: Option<Instant>,
	availability_pending_since: Option<Instant>,
	observation_generation: u64,
	blocked: bool,
	operation_warning: bool,
	pending_key: Option<IdempotencyKey>,
	pending_fill: Option<ResetFill>,
	used: Option<(ResetCardDescriptorDto, Instant)>,
	used_visible: bool,
	consuming: Option<ResetCardDescriptorDto>,
	message: String,
}
impl CardRow {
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

	fn availability_warning(&self) -> Option<&str> {
		if self.blocked {
			return Some(&self.message);
		}

		match &self.inventory {
			Some(ResetCardInventoryResult::Available { details_complete: false, .. })
			| Some(ResetCardInventoryResult::ObservationFailed {
				error: ResetCardError::InventoryIncomplete,
				..
			})
			| Some(ResetCardInventoryResult::Unavailable {
				error: ResetCardError::InventoryIncomplete,
			}) => Some("The provider returned incomplete card details."),
			Some(
				ResetCardInventoryResult::ObservationFailed { .. }
				| ResetCardInventoryResult::Unavailable { .. },
			) => Some("Could not load reset cards for this account."),
			_ => None,
		}
	}

	fn warning(&self, menu: bool, now: Instant) -> Option<&str> {
		if self.operation_warning {
			return Some(&self.message);
		}
		if (menu && self.checked.is_none()) || self.availability_warming(now) {
			return None;
		}

		self.availability_warning()
	}

	fn read_due(&self, revision: EntityRevision, generation: u64, now: Instant) -> bool {
		if self.source_revision != Some(revision)
			|| (!self.blocked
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

		let interval = if self.availability_warming(now) && !self.operation_warning {
			INVENTORY_WARMUP_RETRY
		} else if self.blocked {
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
	completed_reset: Option<(EntityId, IdempotencyKey)>,
	inventory: Option<ResetCardInventoryResult>,
	blocked: bool,
	operation_warning: bool,
	pending_key: PendingKeyUpdate,
	message: String,
}
impl Update {
	#[cfg(target_os = "macos")]
	fn recovery_blocked() -> Self {
		Self {
			completed_reset: None,
			inventory: None,
			blocked: true,
			operation_warning: true,
			pending_key: PendingKeyUpdate::Preserve,
			message: "Could not read or update the last reset record. Further resets are blocked. Keep the recovery journal for support.".into(),
		}
	}

	fn observed(
		account: EntityId,
		inventory: Option<ResetCardInventoryResult>,
		state: Option<ResetCardOperationResult>,
		key: Option<IdempotencyKey>,
	) -> Self {
		let (operation_blocked, message) = operation_presentation(state, key.is_some());
		let blocked = operation_blocked || inventory.is_none();
		let operation_warning = operation_blocked && key.is_some();
		let message = if blocked && !operation_warning {
			"Could not load reset card status."
		} else {
			message
		};
		let completed_reset = match (&state, &key) {
			(
				Some(ResetCardOperationResult::Completed { outcome: ResetCardOutcome::Reset }),
				Some(key),
			) => Some((account, key.clone())),
			_ => None,
		};
		let pending_key = if operation_blocked {
			key.map_or(PendingKeyUpdate::Preserve, PendingKeyUpdate::Set)
		} else {
			PendingKeyUpdate::Clear
		};

		Self {
			inventory,
			blocked,
			operation_warning,
			pending_key,
			message: message.into(),
			completed_reset,
		}
	}

	fn not_accepted(message: &str) -> Self {
		Self {
			completed_reset: None,
			inventory: None,
			blocked: true,
			operation_warning: true,
			pending_key: PendingKeyUpdate::Clear,
			message: message.into(),
		}
	}
}

struct CardRowView<'a> {
	shell: &'a Shell,
	account: &'a AccountDto,
	state: &'a CardRow,
	revision: EntityRevision,
	details_complete: bool,
	menu: Option<MenuPalette>,
}
impl CardRowView<'_> {
	fn chip(
		&self,
		index: usize,
		descriptor: ResetCardDescriptorDto,
		cx: &mut Context<Shell>,
	) -> Chip {
		let Self { shell, account, state, revision, details_complete, menu } = *self;
		let account_id = account.account_id.clone();
		let armed = shell
			.reset_cards
			.confirmation
			.as_ref()
			.filter(|c| c.matches(&account_id, descriptor, revision));
		let used = state.used.is_some_and(|(card, _)| card == descriptor);
		let pending = state.consuming == Some(descriptor) && state.pending_key.is_some();
		let expiry =
			descriptor.expires_at_unix_seconds().map(date).unwrap_or_else(|| "No expiry".into());
		let title = if used {
			"✓ Used".into()
		} else if pending {
			"Using…".into()
		} else if let Some(c) = armed {
			format!(
				"Use card ({}s)",
				CONFIRMATION_WINDOW.as_secs().saturating_sub(c.started.elapsed().as_secs())
			)
		} else {
			expiry.clone()
		};
		let valid_card = !shell::account_needs_login(account)
			&& !state.blocked
			&& details_complete
			&& account.account_revision == revision
			&& !used
			&& descriptor
				.expires_at_unix_seconds()
				.is_none_or(|expiry| expiry > OffsetDateTime::now_utc().unix_timestamp());
		let ready = valid_card && shell.reset_cards.permits_confirmation(&account.account_id);
		let enabled = shell.accounts.can_manage && ready;
		let controls_busy = shell.accounts.controls_busy();
		// An inventory read only blocks confirmation. Keep the last valid card's appearance.
		let refreshing = valid_card
			&& (shell.accounts.can_manage || controls_busy)
			&& !state.operation_warning
			&& state.pending_key.is_none()
			&& matches!(
				&shell.reset_cards.working,
				Some(ResetWork::Read { account: reading, .. }) if reading == &account_id
			);
		let tip = if used {
			"Card used.".to_owned()
		} else if pending {
			"Using reset card…".to_owned()
		} else if state.blocked {
			state.message.clone()
		} else if !enabled {
			"This reset card is unavailable.".to_owned()
		} else if armed.is_some() {
			"Click again to use this reset card.".to_owned()
		} else {
			"Click twice within five seconds to use this reset card.".to_owned()
		};
		let accessible = if descriptor.expires_at_unix_seconds().is_some() {
			format!("Reset card, expires {expiry}")
		} else {
			"Reset card, no expiry".into()
		};
		let phase = if used {
			ChipPhase::Used
		} else if pending {
			ChipPhase::Using
		} else if armed.is_some() {
			ChipPhase::Armed
		} else {
			ChipPhase::Available
		};
		let palette = menu.unwrap_or_else(MenuPalette::settings);
		let key_account = account_id.clone();
		let button = palette
			.chip(index, phase, enabled)
			.when(refreshing || (ready && controls_busy), |button| button.opacity(1.))
			.aria_label(accessible)
			.aria_description(tip.clone())
			.when(menu.is_none(), |button| {
				button.h(gpui::px(24.)).px_2().tab_index(0).tab_stop(enabled)
			})
			.id(SharedString::from(format!("reset-card-{}-{index}", account_id.as_str())))
			.debug_selector({
				let id = account_id.clone();

				move || format!("reset-card-{}-{index}", id.as_str())
			})
			.hover_hint(tip)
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

		(descriptor, enabled, button)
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
enum ChipPhase {
	Available,
	Armed,
	Using,
	Used,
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

	fn tap_reset_card(
		&mut self,
		account: EntityId,
		descriptor: ResetCardDescriptorDto,
		revision: EntityRevision,
		cx: &mut Context<Self>,
	) {
		let eligible = self.accounts.can_manage && self.reset_cards.rows.get(&account).is_some_and(|row| {
            !row.blocked && self.reset_cards.permits_confirmation(&account)
                && matches!(&row.inventory, Some(ResetCardInventoryResult::Available { account_revision, details_complete: true, cards, .. })
                    if *account_revision == revision && cards.iter().any(|card| card.descriptor == descriptor))
        }) && self.accounts.accounts.iter().any(|row| row.account_id == account && row.account_revision == revision && !shell::account_needs_login(row))
            && descriptor.expires_at_unix_seconds().is_none_or(|expiry| expiry > OffsetDateTime::now_utc().unix_timestamp());

		if !eligible {
			return;
		}
		if !self
			.reset_cards
			.confirmation
			.as_ref()
			.is_some_and(|c| c.matches(&account, descriptor, revision))
		{
			self.reset_cards.confirmation =
				Some(Confirmation { account, descriptor, revision, started: Instant::now() });

			cx.notify();

			return;
		}

		let Some(profile) = self.reset_cards.profile.clone() else {
			return;
		};

		self.reset_cards.confirmation = None;

		let Some(key) =
			accounts::canonical_uuid_v4().ok().and_then(|id| IdempotencyKey::new(id).ok())
		else {
			return;
		};
		let fill = self
			.accounts
			.accounts
			.iter()
			.find(|row| row.account_id == account && row.account_revision == revision)
			.map(|row| ResetFill {
				revision,
				initial: self.account_quota_windows(row).map(|(_, q)| q),
				started: Instant::now(),
				confirmed_at_micros: 0,
			});
		let row = self.reset_cards.rows.get_mut(&account).expect("eligible row");

		row.pending_fill = fill;
		row.pending_key = Some(key.clone());
		row.consuming = Some(descriptor);
		row.blocked = true;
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
					return Update::recovery_blocked();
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
				.is_some_and(|row| row.operation_warning || row.pending_key.is_some()),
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
						completed_reset: None,
						inventory: None,
						blocked: true,
						operation_warning,
						pending_key: failure_pending,
						message: "Reset cards unavailable.".into(),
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

			if let Some(row) = self.reset_cards.rows.get_mut(&account) {
				if let Some((_, key)) = &update.completed_reset
					&& row.pending_key.as_ref() == Some(key)
					&& let Some(mut fill) = row.pending_fill.take()
				{
					fill.started = Instant::now();
					fill.confirmed_at_micros =
						(OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000) as i64;

					self.reset_cards.fills.insert(account.clone(), fill);

					row.used = row.consuming.take().map(|card| (card, Instant::now()));
					row.used_visible = row.used.is_some();
				}

				if !update.blocked {
					row.pending_fill = None;
					row.consuming = None;
				}

				let now = Instant::now();

				row.accept_availability(
					update.inventory,
					update.blocked && !update.operation_warning,
					now,
				);

				row.blocked = update.blocked;
				row.operation_warning = update.operation_warning;

				update.pending_key.apply(&mut row.pending_key);

				row.message = update.message;
				row.checked = (!obsolete_warning
					|| row.operation_warning
					|| row.availability_warning().is_none())
				.then_some(now);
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
					|| !self
						.accounts
						.accounts
						.iter()
						.any(|a| a.account_id == c.account && a.account_revision == c.revision)
			}) {
				self.reset_cards.confirmation = None;
			}

			cx.notify();
		}

		for row in self.reset_cards.rows.values_mut() {
			if row.used_visible
				&& row.used.is_some_and(|(_, time)| time.elapsed() >= Duration::from_millis(350))
			{
				row.used_visible = false;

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

fn chip_label(expiry: String, title: String) -> Div {
	// Reserve both labels in one cell, as in the menu bar reset card.
	let label = || gpui::div().col_start(1).row_start(1).whitespace_nowrap();

	gpui::div()
		.grid()
		.grid_cols_max_content(1)
		.text_center()
		.font_features(ui_theme::tabular_figures())
		.child(label().invisible().child(expiry))
		.child(label().invisible().child(format!("Use card ({}s)", CONFIRMATION_WINDOW.as_secs())))
		.child(label().child(title))
}

fn render_row(
	shell: &Shell,
	account: &AccountDto,
	menu: Option<MenuPalette>,
	cx: &mut Context<Shell>,
) -> Option<AnyElement> {
	let state = shell.reset_cards.rows.get(&account.account_id)?;
	let notice = || {
		let feedback = Feedback::warning(state.warning(menu.is_some(), Instant::now())?.to_owned());

		ui_feedback::inline_feedback(
			format!("reset-card-feedback-{}", account.account_id.as_str()),
			"Reset cards",
			&feedback,
		)
		.map(|notice| notice.into_any_element())
	};
	let Some(ResetCardInventoryResult::Available {
		cards, details_complete, account_revision, ..
	}) = &state.inventory
	else {
		return notice();
	};
	let mut descriptors: Vec<_> = cards
		.iter()
		.map(|card| card.descriptor)
		.filter(|card| state.used_visible || !state.used.is_some_and(|(used, _)| used == *card))
		.collect();

	if let Some((used, _)) = state.used
		&& state.used_visible
		&& !descriptors.contains(&used)
	{
		descriptors.push(used);
	}

	if descriptors.is_empty() {
		return notice();
	}

	let row = CardRowView {
		shell,
		account,
		state,
		revision: *account_revision,
		details_complete: *details_complete,
		menu,
	};
	let chips = descriptors
		.into_iter()
		.enumerate()
		.map(|(index, descriptor)| row.chip(index, descriptor, cx))
		.collect();
	let strip = if let Some(palette) = menu {
		Strip { account: account.account_id.as_str().into(), chips, palette }.into_any_element()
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
			.child(
				gpui::div()
					.flex()
					.items_center()
					.gap_1()
					.child(workspace_symbols::icon(Symbol::ResetCards))
					.child("Reset cards"),
			)
			.children(chips.into_iter().map(|(_, _, chip)| chip))
			.into_any_element()
	};

	Some(
		gpui::div()
			.min_w_0()
			.w_full()
			.flex()
			.flex_col()
			.child(strip)
			.children(notice())
			.into_any_element(),
	)
}

fn terminal(state: ResetCardOperationResult) -> bool {
	matches!(
		state,
		ResetCardOperationResult::Completed { .. }
			| ResetCardOperationResult::FailedBeforeEffect { .. }
	)
}

fn operation_presentation(
	state: Option<ResetCardOperationResult>,
	known_request: bool,
) -> (bool, &'static str) {
	match state {
		Some(ResetCardOperationResult::NotFound) if !known_request =>
			(false, "Click twice within five seconds to use a card."),
		Some(ResetCardOperationResult::Completed { outcome: ResetCardOutcome::Reset }) =>
			(false, "Limits reset. Card used."),
		Some(ResetCardOperationResult::Completed {
			outcome: ResetCardOutcome::AlreadyRedeemed,
		}) => (false, "Selected card already used. No other card used."),
		Some(ResetCardOperationResult::Completed { outcome: ResetCardOutcome::NothingToReset }) =>
			(false, "Nothing to reset. Card unused."),
		Some(ResetCardOperationResult::Completed { outcome: ResetCardOutcome::NoCredit }) =>
			(false, "Selected card unavailable. No other card used."),
		Some(ResetCardOperationResult::FailedBeforeEffect { .. }) =>
			(false, "Stopped before redemption. Checking availability…"),
		Some(ResetCardOperationResult::Prepared) => (true, "Request queued. Checking result…"),
		Some(ResetCardOperationResult::EffectAmbiguous) =>
			(true, "Checking the reset. Decodex won’t submit it again."),
		_ => (true, "Checking the previous reset before another card can be used."),
	}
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
		return Update::recovery_blocked();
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
		return Update::recovery_blocked();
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
		let mut update = Update::recovery_blocked();

		if let Some(state) = state {
			update.message =
				format!("{} {}", operation_presentation(Some(state), true).1, update.message);
		}

		update.inventory = inventory;
		update.pending_key = key.map_or(PendingKeyUpdate::Preserve, PendingKeyUpdate::Set);

		return update;
	}

	Update::observed(account, inventory, state, key)
}

#[cfg(test)]
mod tests {
	use std::{
		sync::mpsc,
		time::{Duration, Instant},
	};

	#[cfg(test)] use gpui::Styled as _;
	use gpui::TestAppContext;

	use crate::{
		client_lifecycle::ConnectionView,
		shell::{
			Shell,
			reset_cards::{
				self,
				ChipPhase::{Armed, Available, Used, Using},
				Confirmation, MenuPalette, PendingKeyUpdate, Update,
			},
		},
	};
	use decodex_protocol::{
		EntityId, EntityRevision, IdempotencyKey, ResetCardDescriptorDto, ResetCardError,
		ResetCardInventoryResult, ResetCardOperationResult, ResetCardOutcome,
	};

	#[test]
	fn menu_reset_chip_uses_distinct_date_confirmation_and_receipt_colors() {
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

			for (phase, enabled, ink, outline, fill, opacity) in [
				(Available, true, date, primary.opacity(idle_border), primary.opacity(0.), 1.),
				(
					Armed,
					true,
					palette.warning,
					palette.warning.opacity(active_border),
					palette.warning.opacity(active_fill),
					1.,
				),
				(
					Using,
					false,
					palette.accent.opacity(0.75),
					palette.accent.opacity(active_border),
					palette.accent.opacity(active_fill),
					1.,
				),
				(
					Used,
					false,
					palette.accent,
					primary.opacity(idle_border),
					primary.opacity(0.),
					0.46,
				),
			] {
				let mut chip = palette.chip(0, phase, enabled);
				let style = chip.style();

				assert_eq!(style.text.color, Some(ink.into()));
				assert_eq!(style.border_color, Some(outline.into()));
				assert_eq!(style.background, Some(fill.into()));
				assert_eq!(style.opacity, Some(opacity));
			}
		}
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
					blocked: true,
					operation_warning: true,
					pending_key: Some(key.clone()),
					message: "Checking the reset.".into(),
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
			assert!(s.reset_cards.rows[&third.account_id].blocked);

			sender
				.send((
					second.account_id.clone(),
					Update::observed(
						second.account_id.clone(),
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
						Update::observed(
							account.account_id.clone(),
							inventory,
							Some(ResetCardOperationResult::NotFound),
							None,
						),
					))
					.unwrap();

				s.reset_cards.updates = Some(receiver);

				s.poll_reset_cards(cx);

				assert!(super::menu_row(s, first, palette, cx).is_some());

				let second_warning =
					s.reset_cards.rows[&second.account_id].warning(true, Instant::now());

				assert_eq!(
					second_warning,
					(account == second).then_some("The provider returned incomplete card details.")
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
			assert!(row.blocked, "fresh account availability is still required");
			assert!(s.reset_cards.fills.is_empty());
			assert!(s.reset_cards.updates.is_none(), "polling must not resend the command");

			let inventory = s.reset_cards.rows[&account].inventory.clone();
			let (sender, receiver) = mpsc::channel();

			sender
				.send((
					account.clone(),
					Update::observed(
						account.clone(),
						inventory,
						Some(ResetCardOperationResult::NotFound),
						None,
					),
				))
				.unwrap();

			s.reset_cards.updates = Some(receiver);

			s.poll_reset_cards(cx);

			assert!(
				!s.reset_cards.rows[&account].blocked,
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
		let account = EntityId::new("21000000-0000-4000-8000-000000000099").unwrap();
		let key = IdempotencyKey::new("uncertain-request").unwrap();

		for state in [
			None,
			Some(ResetCardOperationResult::NotFound),
			Some(ResetCardOperationResult::EffectAmbiguous),
		] {
			let update = Update::observed(account.clone(), None, state, Some(key.clone()));

			assert!(update.blocked);
			assert!(update.operation_warning);
			assert!(
				matches!(update.pending_key, PendingKeyUpdate::Set(ref current) if current == &key)
			);
		}
	}

	#[test]
	fn missing_inventory_keeps_redemption_blocked() {
		let account = EntityId::new("21000000-0000-4000-8000-000000000099").unwrap();

		for state in [Some(ResetCardOperationResult::NotFound), None] {
			let update = Update::observed(account.clone(), None, state, None);

			assert!(update.blocked, "a failed inventory read must not re-enable stale cards");
			assert!(!update.operation_warning);

			let now = Instant::now();
			let mut row = super::CardRow {
				blocked: update.blocked,
				message: update.message,
				checked: Some(now),
				..Default::default()
			};

			row.accept_availability(update.inventory, true, now);

			assert_eq!(row.warning(true, now), None);
			assert_eq!(
				row.warning(true, now + super::INVENTORY_WARMUP),
				Some("Could not load reset card status.")
			);
		}
	}

	#[test]
	fn missing_or_ambiguous_receipts_block_new_redemption() {
		assert!(reset_cards::operation_presentation(None, false).0);
		assert!(
			reset_cards::operation_presentation(
				Some(ResetCardOperationResult::EffectAmbiguous),
				true
			)
			.0
		);
		assert!(
			reset_cards::operation_presentation(Some(ResetCardOperationResult::NotFound), true).0
		);
		assert!(
			!reset_cards::operation_presentation(Some(ResetCardOperationResult::NotFound), false).0
		);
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
	fn completed_receipt_reports_the_exact_outcome() {
		let state =
			ResetCardOperationResult::Completed { outcome: ResetCardOutcome::NothingToReset };

		assert!(reset_cards::terminal(state));

		let (blocked, message) = reset_cards::operation_presentation(Some(state), true);

		assert!(!blocked);
		assert!(message.contains("Card unused"));
	}
}
#[cfg(test)]
mod render_tests {
	use std::{thread, time::Duration};

	use gpui::{self, Modifiers, MouseButton, TestAppContext};

	use crate::{
		client_lifecycle::ConnectionView,
		shell::{Destination, Shell},
		ui_frame,
	};
	use decodex_protocol::AccountQuotaStateDto;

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
			s.reset_cards.confirmation = None;
			s.reset_cards.rows.get_mut(&second).unwrap().blocked = true;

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
