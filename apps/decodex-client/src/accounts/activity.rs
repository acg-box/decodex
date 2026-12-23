//! Quota bars show remaining allowance. Reset Card recovery only checks an existing receipt.
use decodex_protocol::{
	AccountCreditsDto, AccountDto, AccountObservedStateDto, AccountProfileErrorDto,
	AccountProfileResult, AccountQuotaStateDto, AccountQuotaWindowDto,
	AccountResetCardOperationResult, ClientProfile, EntityId, IdempotencyKey, ResetCardClient,
	ResetCardConsumeResponse, ResetCardDescriptorDto, ResetCardOperationResult, ResetCardOutcome,
};
use nsh_core::prelude::{
	Accessible, Interactive, ParentElement, Styled, View, px, relative, rgb, rgba, view,
};
use objc2_foundation::{NSDate, NSDateFormatter, NSLocale, NSString, NSTimeZone};
use std::path::PathBuf;

use super::{
	accent, journal, muted, note,
	service::{Controller, Details},
	warning,
};

pub(crate) fn warning_for(row: &AccountDto, details: Option<&Details>) -> Option<&'static str> {
	match row.observed_state {
		AccountObservedStateDto::PluginUnready =>
			return Some("The account provider is unavailable."),
		AccountObservedStateDto::Unavailable => return Some("This account is unavailable."),
		_ => {},
	}
	if windows(row, details)
		.iter()
		.any(|window| matches!(window.result, AccountQuotaStateDto::Error { .. }))
	{
		return Some("Could not update usage limits.");
	}
	let failure = match details?.profile.as_ref()? {
		AccountProfileResult::Current(_) => return None,
		AccountProfileResult::Cached { refresh_error, .. } => refresh_error,
		AccountProfileResult::Unavailable { error, .. } => error,
	};
	match failure {
		AccountProfileErrorDto::AccountChanged | AccountProfileErrorDto::ObservationPending => None,
		AccountProfileErrorDto::RefreshRejected
		| AccountProfileErrorDto::RefreshAmbiguous
		| AccountProfileErrorDto::AccessRejectedAfterRefresh
		| AccountProfileErrorDto::Unauthorized => Some("Sign in again to update activity."),
		_ => Some("Could not update activity."),
	}
}

pub(super) fn windows(row: &AccountDto, details: Option<&Details>) -> [AccountQuotaWindowDto; 2] {
	use decodex_protocol::ResetCardInventoryResult as Inventory;
	let base = [row.five_hour_quota, row.seven_day_quota];
	let Some(
		Inventory::Available {
			account_id, account_revision, five_hour_quota, seven_day_quota, ..
		}
		| Inventory::ObservationFailed {
			account_id,
			account_revision,
			five_hour_quota,
			seven_day_quota,
			..
		},
	) = details.and_then(|d| d.cards.as_ref())
	else {
		return base;
	};
	if *account_id != row.account_id || *account_revision != row.account_revision {
		return base;
	}
	let current = |w: AccountQuotaWindowDto| {
		matches!(
			w.result,
			AccountQuotaStateDto::Current { .. } | AccountQuotaStateDto::NotApplicable
		)
	};
	let inventory = [*five_hour_quota, *seven_day_quota];
	std::array::from_fn(|i| {
		let (old, new) = (base[i], inventory[i]);
		if !current(old)
			|| (current(new) && new.observed_at_unix_micros > old.observed_at_unix_micros)
		{
			new
		} else {
			old
		}
	})
}

pub(super) fn quota(row: &AccountDto, details: Option<&Details>, compact: bool) -> View {
	let mut meters = view().gap(px(2.)).opacity(if row.enabled { 1. } else { 0.45 });
	for (name, window) in ["5h", "7d"].into_iter().zip(windows(row, details)) {
		if window.result != AccountQuotaStateDto::NotApplicable {
			let fill = details.and_then(|d| d.submission.as_ref()?.fill(window.duration_minutes));
			meters = meters.child(meter(name, window, compact, fill));
		}
	}
	if let Some(amount) = credit_label(row.credits.as_ref()) {
		meters = meters
			.child(view().flex_row().justify_between().child(note("Credits")).child(note(amount)));
	}
	meters
}

fn meter(
	name: &'static str,
	window: AccountQuotaWindowDto,
	compact: bool,
	fill: Option<(std::time::Instant, u8)>,
) -> View {
	use nsh_core::prelude::{next_frame, signal, spawn, text};
	let (remaining, date) = match window.result {
		AccountQuotaStateDto::Current { used_percent, resets_at_unix_micros } => (
			Some(100u8.saturating_sub(used_percent)),
			local_date_time(resets_at_unix_micros / 1_000_000),
		),
		_ => (None, None),
	};
	let shown = signal(remaining);
	if let (Some((at, from)), Some(to)) = (fill, remaining)
		&& from < to
		&& !crate::settings::reduced_motion()
	{
		// Keep the text and the meter on the same frame, even across a refresh.
		let value = move || {
			let progress = (at.elapsed().as_secs_f32() / 0.85).min(1.);
			to - (f32::from(to - from) * (1. - progress).powi(3)).round() as u8
		};
		shown.set(Some(value()));
		spawn(async move {
			while shown.get_untracked() != Some(to) {
				next_frame().await;
				shown.set(Some(value()));
			}
		});
	}
	let color = move || match shown.get() {
		Some(51..) => accent(),
		Some(21..) =>
			if crate::dark() {
				0xdaa520
			} else {
				0x986915
			},
		Some(_) => warning(),
		None => muted(),
	};
	let percent = remaining.map_or_else(|| "—".into(), |r| format!("{r}%"));
	let date = date.unwrap_or_else(|| "—".to_owned());
	let size = if compact { 10.5 } else { 11.5 };
	let description = if remaining.is_some() {
		format!("{name} quota remaining ({percent}). Resets {date}.")
	} else {
		format!("{name} quota unavailable.")
	};
	view()
		.flex_row()
		.items_center()
		.gap(px(if compact { 4. } else { 8. }))
		.label(description.clone())
		.tooltip(super::hint(description))
		.child(note(name).w(px(18.)).text_size(px(size)))
		.child(
			view()
				.flex_1()
				.min_w(px(0.))
				.h(px(5.))
				.rounded_full()
				.bg(rgba(if crate::dark() { 0xaaa4af36 } else { 0x6863722e }))
				.child(
					view()
						.h_full()
						.rounded_full()
						.w(move || relative(f32::from(shown.get().unwrap_or(0)) / 100.))
						.bg(move || rgb(color()))
						.opacity(0.84),
				),
		)
		.child(
			text(move || shown.get().map_or_else(|| "—".to_owned(), |r| format!("{r}%")))
				.text_size(px(size))
				.w(px(34.))
				.text_right()
				.text_color(move || rgb(color())),
		)
		.child(
			note(date)
				.text_size(px(size))
				.w(px(if compact { 110. } else { 136. }))
				.truncate()
				.text_right(),
		)
}

fn credit_label(credits: Option<&AccountCreditsDto>) -> Option<String> {
	let credits = credits?;
	let magnitude = u64::try_from(credits.balance_micros?).ok()?;
	let decimal = credits.balance_decimal.as_deref();
	if decimal.is_some_and(|value| value.starts_with('-')) || (magnitude == 0 && decimal.is_none())
	{
		return None;
	}
	let count = (magnitude + 500_000) / 1_000_000;
	let amount = if count == 0 { "< 1".into() } else { grouped_count(count) };
	// The published Codex Standard rate equates one credit to $0.04 of usage.
	let micros = (magnitude + u64::from(decimal.is_some())).div_ceil(25);
	let cents = (micros + 5_000) / 10_000;
	let usd = if micros < 10_000 {
		"< $0.01".into()
	} else {
		format!("≈ ${}.{:02}", cents / 100, cents % 100)
	};
	Some(format!("{amount} ({usd})"))
}

fn grouped_count(value: u64) -> String {
	let digits = value.to_string();
	let mut label = String::with_capacity(digits.len() + digits.len() / 3);

	for (index, digit) in digits.chars().enumerate() {
		if index > 0 && (digits.len() - index).is_multiple_of(3) {
			label.push(',');
		}

		label.push(digit);
	}

	label
}
pub(super) fn local_date_time(seconds: i64) -> Option<String> {
	format_local_date_time(seconds, &NSLocale::autoupdatingCurrentLocale(), None)
}
fn format_local_date_time(
	seconds: i64,
	locale: &NSLocale,
	zone: Option<&NSTimeZone>,
) -> Option<String> {
	let formatter = NSDateFormatter::new();

	formatter.setLocale(Some(locale));

	if let Some(zone) = zone {
		formatter.setTimeZone(Some(zone));
	}

	// The skeleton's j asks Foundation to apply the user's 12/24-hour preference.
	formatter.setLocalizedDateFormatFromTemplate(&NSString::from_str("MMMdjmm"));

	let date = NSDate::dateWithTimeIntervalSince1970(seconds as f64);
	let format = formatter.dateFormat().to_string();

	formatter.setDateFormat(Some(&NSString::from_str("d")));

	let day = if formatter.stringFromDate(&date).to_string().chars().count() == 1 {
		"\u{2007}d"
	} else {
		"d"
	};
	// Figure spaces match tabular digits. Preserve quoted locale text in the pattern.
	let format = format
		.split('\'')
		.enumerate()
		.map(|(index, part)| {
			if index % 2 == 0 { part.replace("dd", "d").replace('d', day) } else { part.to_owned() }
		})
		.collect::<Vec<_>>()
		.join("'");

	formatter.setDateFormat(Some(&NSString::from_str(&format)));

	let result = formatter.stringFromDate(&date).to_string();

	(!result.is_empty()).then_some(result)
}

pub(super) fn details(details: Option<&Details>, compact: bool) -> View {
	let mut body = view()
		.gap(px(if compact { 6. } else { 8. }))
		.pt(px(if compact { 8. } else { 6. }))
		.pb(px(if compact { 0. } else { 3. }));
	let Some(details) = details else { return body.child(note("Loading activity…")) };
	match &details.profile {
		Some(AccountProfileResult::Current(p)) => body = body.child(crate::menu::metrics(p)),
		Some(AccountProfileResult::Cached { profile, refresh_error }) => {
			body = body.child(crate::menu::metrics(profile));
			if *refresh_error != AccountProfileErrorDto::ObservationPending {
				body = body.child(note("Showing saved activity."));
			}
		},
		Some(AccountProfileResult::Unavailable {
			error: AccountProfileErrorDto::ObservationPending,
			..
		}) => body = body.child(note("Loading activity…")),
		_ => body = body.child(note("Account activity is unavailable.")),
	}
	body
}

fn journal_path() -> Option<PathBuf> {
	if cfg!(test) {
		return None;
	}
	std::env::var_os("HOME")
		.map(PathBuf::from)
		.map(|home| home.join("Library/Application Support/Decodex/reset-card-pending-v1.json"))
}

pub(super) fn terminal(state: ResetCardOperationResult) -> bool {
	matches!(
		state,
		ResetCardOperationResult::Completed { .. }
			| ResetCardOperationResult::FailedBeforeEffect { .. }
	)
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(crate) enum Receipt {
	#[default]
	Unchecked,
	Idle,
	Unavailable,
	Unconfirmed,
	Known(ResetCardDescriptorDto, ResetCardOperationResult),
}

impl Receipt {
	pub(super) fn state(self) -> Option<ResetCardOperationResult> {
		match self {
			Self::Known(_, op) => Some(op),
			Self::Idle => Some(ResetCardOperationResult::NotFound),
			_ => None,
		}
	}

	pub(super) fn spent(self, card: ResetCardDescriptorDto) -> bool {
		matches!(self, Self::Known(
			used,
			ResetCardOperationResult::Completed {
				outcome: ResetCardOutcome::Reset | ResetCardOutcome::AlreadyRedeemed,
			},
		) if used == card)
	}

	pub(super) fn permits(self, card: ResetCardDescriptorDto) -> bool {
		match self {
			Self::Idle => true,
			Self::Known(_, state) => terminal(state) && !self.spent(card),
			_ => false,
		}
	}
}

pub(super) fn saved_resets() -> Option<(PathBuf, journal::Loaded)> {
	let path = journal_path()?;
	let saved = journal::load(&path);
	Some((path, saved))
}

/// A saved request has priority over the account's latest operation. Never replay a consume.
pub(super) async fn previous_reset(
	profile: &ClientProfile,
	id: &EntityId,
	saved: Option<&(PathBuf, journal::Loaded)>,
	check_latest: bool,
) -> (Receipt, Option<IdempotencyKey>) {
	let Some((path, journal)) = saved else {
		return (if check_latest { Receipt::Unconfirmed } else { Receipt::Unchecked }, None);
	};
	let client = ResetCardClient::new(profile.clone());
	if let Some(saved) =
		journal.attempts.iter().find(|a| a.belongs_to(profile) && a.account_id() == id.as_str())
	{
		let Ok(observed) = client.status(saved.key()).await else {
			return (Receipt::Unconfirmed, None);
		};
		if journal.blocked
			|| observed == ResetCardOperationResult::NotFound
			|| (terminal(observed) && saved.retire(path).is_none())
		{
			return (Receipt::Unconfirmed, None);
		}
		return (Receipt::Known(saved.descriptor(), observed), Some(saved.key()));
	}
	if !check_latest {
		return (Receipt::Unchecked, None);
	}
	if journal.blocked {
		return (Receipt::Unconfirmed, None);
	}
	match client.latest_operation(id.clone()).await {
		Ok(AccountResetCardOperationResult::Found(op)) if &op.account_id == id =>
			(Receipt::Known(op.descriptor, op.state), Some(op.idempotency_key)),
		Ok(AccountResetCardOperationResult::NotFound) => (Receipt::Idle, None),
		_ => (Receipt::Unavailable, None),
	}
}

impl Controller {
	pub(super) fn redeem(self, row: &AccountDto, descriptor: ResetCardDescriptorDto) {
		let profile = self.profile.get();
		let account = row.account_id.clone();
		let revision = row.account_revision;
		if !self.begin("Checking the reset card…", Some(&account)) {
			return;
		}
		let Ok(key) = IdempotencyKey::new(crate::request_id()) else {
			self.finish(Some("Could not start the request. The card was not used."));
			return;
		};
		self.state.update(|s| {
			s.message = None;
			if let Some(detail) = s.details.get_mut(&account) {
				detail.submit(row, descriptor, key.clone());
			}
		});
		self.run(async move {
			let result = crate::background(async move {
				let attempt = journal::Attempt::new(&profile, &account, revision, descriptor, &key);
				let Some(dispatch) =
					journal_path().and_then(|path| journal::Dispatch::record(&path, attempt))
				else {
					return Some("Could not save the request. The card was not used.");
				};
				let client = ResetCardClient::new(profile.clone());
				let reply =
					client.consume(account.clone(), descriptor, revision, key.clone()).await;
				if matches!(reply, Err(_) | Ok(ResetCardConsumeResponse::Rejected { .. })) {
					return if dispatch.retire().is_some() {
						Some("The request was not accepted. The card was not used.")
					} else {
						Some(
							"Could not update the reset record. Check the account before trying again.",
						)
					};
				}
				drop(dispatch);
				// The next read follows the exact journal key, even after the menu closes.
				None
			})
			.await;
			let failure = result
				.unwrap_or(Some("Reset unconfirmed. Check the account before using another card."));
			let message = failure.map(|reason| super::cards::identify(descriptor, reason));
			self.finish(message.as_deref());
		});
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use nsh_core::prelude::{IntoElement, size};

	#[test]
	fn compact_quota_shows_remaining_percent_and_names_unavailable_windows() {
		use nsh_core::{ApproxTextEngine, Core, MountItem, element::Root};

		#[nsh_core::prelude::component]
		fn Meters() -> impl IntoElement {
			let current = AccountQuotaWindowDto {
				duration_minutes: 300,
				observed_at_unix_micros: Some(1_700_000_000_000_000),
				result: AccountQuotaStateDto::Current {
					used_percent: 23,
					resets_at_unix_micros: 1_700_010_000_000_000,
				},
			};
			let unknown = AccountQuotaWindowDto {
				duration_minutes: 10080,
				observed_at_unix_micros: None,
				result: AccountQuotaStateDto::Unknown,
			};
			view().child(meter("5h", current, true, None)).child(meter("7d", unknown, true, None))
		}

		let mut core = Core::new(ApproxTextEngine, size(px(258.), px(72.)));
		core.mount_root(&Root::of::<Meters>());
		let batch = core.commit().expect("account quota");
		assert!(
			batch
				.items
				.iter()
				.any(|item| matches!(item, MountItem::Text { text, .. } if text.text == "77%"))
		);
		assert!(batch.items.iter().any(|item| matches!(item, MountItem::ViewProps { props, .. } if props.accessibility.label.as_deref() == Some("7d quota unavailable."))));
	}

	#[test]
	fn credits_retain_small_balances_and_use_the_unrounded_dollar_estimate() {
		let mut credits = AccountCreditsDto {
			has_credits: true,
			unlimited: false,
			balance_micros: Some(123_250_000),
			balance_decimal: None,
		};
		assert_eq!(credit_label(Some(&credits)).as_deref(), Some("123 (≈ $4.93)"));
		credits.balance_micros = Some(1);
		assert_eq!(credit_label(Some(&credits)).as_deref(), Some("< 1 (< $0.01)"));
		credits.balance_micros = Some(0);
		assert!(credit_label(Some(&credits)).is_none());
		credits.balance_micros = None;
		assert!(credit_label(Some(&credits)).is_none());
	}

	#[test]
	fn missing_and_ambiguous_reset_receipts_are_not_terminal() {
		assert!(!terminal(ResetCardOperationResult::NotFound));
		assert!(!terminal(ResetCardOperationResult::EffectAmbiguous));
		assert!(!terminal(ResetCardOperationResult::Prepared));
		assert!(terminal(ResetCardOperationResult::Completed { outcome: ResetCardOutcome::Reset }));
	}
}
