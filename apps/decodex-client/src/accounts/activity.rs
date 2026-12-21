//! Quota bars show remaining allowance. Reset Card recovery only checks an existing receipt.
use decodex_protocol::{
	AccountCreditsDto, AccountDto, AccountObservedStateDto, AccountProfileErrorDto,
	AccountProfileResult, AccountQuotaStateDto, AccountQuotaWindowDto,
	AccountResetCardOperationResult, ClientProfile, EntityId, IdempotencyKey, ResetCardClient,
	ResetCardConsumeResponse, ResetCardDescriptorDto, ResetCardInventoryResult,
	ResetCardOperationResult, ResetCardOutcome,
};
use nsh_core::prelude::{Accessible, ParentElement, Styled, View, px, relative, rgb, rgba, view};
use objc2_foundation::{NSDate, NSDateFormatter, NSLocale, NSString, NSTimeZone};
use std::path::PathBuf;

use super::{
	accent, action, actions, journal, muted, note,
	service::{Controller, Details, Review, State},
	warning,
};

pub(crate) fn warning_for(row: &AccountDto, details: Option<&Details>) -> Option<&'static str> {
	match row.observed_state {
		AccountObservedStateDto::PluginUnready =>
			return Some("The account provider is unavailable."),
		AccountObservedStateDto::Unavailable => return Some("This account is unavailable."),
		_ => {},
	}
	if [row.five_hour_quota, row.seven_day_quota]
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

pub(super) fn quota(row: &AccountDto, compact: bool) -> View {
	let mut meters = view().gap(px(2.)).opacity(if row.enabled { 1. } else { 0.45 });
	for (name, window) in [("5h", row.five_hour_quota), ("7d", row.seven_day_quota)] {
		if window.result != AccountQuotaStateDto::NotApplicable {
			meters = meters.child(meter(name, window, compact));
		}
	}
	if let Some(amount) = credit_label(row.credits.as_ref()) {
		meters = meters
			.child(view().flex_row().justify_between().child(note("Credits")).child(note(amount)));
	}
	meters
}

fn meter(name: &'static str, window: AccountQuotaWindowDto, compact: bool) -> View {
	let (remaining, date) = match window.result {
		AccountQuotaStateDto::Current { used_percent, resets_at_unix_micros } => (
			Some(100u8.saturating_sub(used_percent)),
			local_date_time(resets_at_unix_micros / 1_000_000),
		),
		_ => (None, None),
	};
	let color = match remaining {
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
		.label(description)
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
						.w(relative(f32::from(remaining.unwrap_or(0)) / 100.))
						.bg(rgb(color))
						.opacity(0.84),
				),
		)
		.child(note(percent).text_size(px(size)).w(px(34.)).text_right().text_color(rgb(color)))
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

pub(super) fn expiry(card: ResetCardDescriptorDto) -> String {
	match card.expires_at_unix_seconds() {
		Some(seconds) => local_date_time(seconds)
			.map_or_else(|| "Unknown expiry".to_owned(), |date| format!("Expires {date}")),
		None => "No expiry".to_owned(),
	}
}

pub(super) fn details(
	c: Controller,
	state: &State,
	row: &AccountDto,
	details: Option<&Details>,
) -> View {
	let mut body = view().gap(px(6.)).py(px(5.));
	if let Some(routing) = &state.routing
		&& routing.order.len() > 1
		&& let Some(index) = routing.order.iter().position(|id| *id == row.account_id)
	{
		let mut controls = actions();
		for (title, offset) in [("Move up", -1), ("Move down", 1)] {
			if let Some(target) =
				index.checked_add_signed(offset).and_then(|i| routing.order.get(i))
			{
				let id = row.account_id.clone();
				let target = target.clone();
				let revision = routing.revision;
				controls = controls.child(
					action(title, false, move || c.move_to(&id, &target, revision))
						.disabled(state.busy),
				);
			}
		}
		body = body.child(controls);
	}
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
	if let Some(ResetCardInventoryResult::Available {
		account_revision,
		details_complete,
		cards,
		reported_available_count,
		..
	}) = &details.cards
		&& *account_revision == row.account_revision
	{
		let allowed = !state.busy
			&& matches!(
				details.operation,
				Some(ResetCardOperationResult::NotFound)
					| Some(
						ResetCardOperationResult::Completed { .. }
							| ResetCardOperationResult::FailedBeforeEffect { .. }
					)
			);
		if *details_complete && !cards.is_empty() {
			let mut strip = actions().child(note("Reset cards"));
			for card in cards {
				let descriptor = card.descriptor;
				let selected = row.clone();
				strip = strip.child(
					action(expiry(descriptor), false, move || {
						c.review(&selected, Review::Redeem(descriptor))
					})
					.disabled(!allowed),
				);
			}
			body = body.child(strip);
		} else if reported_available_count.is_some_and(|n| n > 0) {
			body = body.child(note("Reset Card details are unavailable. Check again later."));
		}
	}
	if details.cards.is_some() && details.operation != Some(ResetCardOperationResult::NotFound) {
		body = body.child(note(reset_message(details.operation)));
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

fn terminal(state: ResetCardOperationResult) -> bool {
	matches!(
		state,
		ResetCardOperationResult::Completed { .. }
			| ResetCardOperationResult::FailedBeforeEffect { .. }
	)
}

fn reset_message(state: Option<ResetCardOperationResult>) -> &'static str {
	match state {
		Some(ResetCardOperationResult::Completed { outcome: ResetCardOutcome::Reset }) =>
			"Limits reset. Card used.",
		Some(ResetCardOperationResult::Completed { outcome: ResetCardOutcome::NothingToReset }) =>
			"Nothing to reset. Card unused.",
		Some(ResetCardOperationResult::Completed {
			outcome: ResetCardOutcome::AlreadyRedeemed,
		}) => "This card was already used. No other card was used.",
		Some(ResetCardOperationResult::Completed { outcome: ResetCardOutcome::NoCredit }) =>
			"This card was unavailable. No other card was used.",
		Some(ResetCardOperationResult::FailedBeforeEffect { .. }) =>
			"The request stopped before redemption.",
		Some(ResetCardOperationResult::Prepared) => "The reset request is queued.",
		Some(ResetCardOperationResult::EffectAmbiguous) =>
			"The reset is unconfirmed. Decodex will not submit it again.",
		_ => "The previous reset could not be verified. Check again before using another card.",
	}
}

/// A saved request has priority over the account's latest operation. Never replay a consume.
pub(super) async fn previous_reset(
	profile: &ClientProfile,
	id: &EntityId,
) -> Option<ResetCardOperationResult> {
	let path = journal_path()?;
	let journal = journal::load(&path);
	let client = ResetCardClient::new(profile.clone());
	if let Some(saved) =
		journal.attempts.iter().find(|a| a.belongs_to(profile) && a.account_id() == id.as_str())
	{
		let observed = client.status(saved.key()).await.ok()?;
		if journal.blocked || observed == ResetCardOperationResult::NotFound {
			return None;
		}
		if terminal(observed) {
			saved.retire(&path)?;
		}
		return Some(observed);
	}
	if journal.blocked {
		return None;
	}
	match client.latest_operation(id.clone()).await.ok()? {
		AccountResetCardOperationResult::Found(operation) => Some(operation.state),
		AccountResetCardOperationResult::NotFound => Some(ResetCardOperationResult::NotFound),
		AccountResetCardOperationResult::Unavailable { .. } => None,
	}
}

impl Controller {
	pub(super) fn redeem(self, row: &AccountDto, descriptor: ResetCardDescriptorDto) {
		let profile = self.profile.get();
		let account = row.account_id.clone();
		let revision = row.account_revision;
		if !self.begin("Checking the Reset Card…") {
			return;
		}
		let valid = self.state.with_untracked(|s| {
			let Some(detail) = s.details.get(&account) else { return false };
			let Some(ResetCardInventoryResult::Available {
				account_revision,
				details_complete: true,
				cards,
				..
			}) = &detail.cards
			else {
				return false;
			};
			*account_revision == revision
				&& cards.iter().any(|card| card.descriptor == descriptor)
				&& detail
					.operation
					.is_some_and(|s| s == ResetCardOperationResult::NotFound || terminal(s))
		});
		if !valid {
			self.finish(Some("The card or account changed. Check its current status."));
			return;
		}
		// A new confirmation requires both a fresh inventory and the latest operation receipt.
		self.state.update(|s| {
			if let Some(detail) = s.details.get_mut(&account) {
				detail.cards = None;
				detail.operation = None;
			}
		});
		let Ok(key) = IdempotencyKey::new(crate::request_id()) else {
			self.finish(Some("Could not start the request. The card was not used."));
			return;
		};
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
				// The account row tracks pending receipts until a definitive result is available.
				match previous_reset(&profile, &account).await {
					Some(ResetCardOperationResult::Prepared) => None,
					status => Some(reset_message(status)),
				}
			})
			.await;
			self.finish(result.unwrap_or(Some(
				"Reset unconfirmed. Check the account before using another card.",
			)));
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
			view().child(meter("5h", current, true)).child(meter("7d", unknown, true))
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
