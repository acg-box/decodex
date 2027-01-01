//! Quota bars show remaining allowance. Reset Card recovery only checks an existing receipt.
use std::{
	array,
	collections::{BTreeMap, BTreeSet},
	env,
	path::PathBuf,
	time::Instant,
};

use ClientFailure::{ProtocolBackpressure, ProtocolDisconnected, ProtocolTimeout};
use nsh_core::prelude::{
	self, Accessible as _, Interactive as _, Memo, ParentElement as _, Styled as _, View,
};
use objc2_foundation::{NSDate, NSDateFormatter, NSLocale, NSString, NSTimeZone};

use crate::{
	accounts::{
		self, cards,
		journal::{self, Attempt, Dispatch, Loaded},
		login,
		service::{Controller, Details},
	},
	feedback::{Feedback, Tone},
	menu, motion, overlay, settings,
};
use decodex_protocol::{
	AccountCreditsDto, AccountDto, AccountObservedStateDto, AccountProfileErrorDto,
	AccountProfileResult, AccountQuotaStateDto, AccountQuotaWindowDto,
	AccountResetCardOperationResult, ClientFailure, ClientProfile, EntityId, IdempotencyKey,
	ResetCardClient, ResetCardConsumeResponse, ResetCardDescriptorDto, ResetCardInventoryResult,
	ResetCardOperationResult, ResetCardOutcome,
};

impl Details {
	// A transient socket error cannot invalidate a saved observation for this exact
	// account revision. A response from the daemon, including Unavailable, supersedes it.
	pub(super) fn read_activity(
		&mut self,
		row: &AccountDto,
		result: Result<AccountProfileResult, ClientFailure>,
		previous: Option<&Self>,
	) {
		self.activity_read_failed =
			matches!(result, Err(ProtocolBackpressure | ProtocolDisconnected | ProtocolTimeout));
		self.profile = match result {
			Ok(profile) => Some(profile),
			Err(_) if self.activity_read_failed => previous.and_then(|d| d.profile.clone()),
			Err(_) => None,
		}
		.filter(|profile| match profile {
			AccountProfileResult::Current(p) | AccountProfileResult::Cached { profile: p, .. } =>
				p.account_id == row.account_id && p.account_revision == row.account_revision,
			AccountProfileResult::Unavailable { .. } => !self.activity_read_failed,
		});
	}

	fn activity_error(&self) -> Option<AccountProfileErrorDto> {
		match self.profile.as_ref()? {
			AccountProfileResult::Current(_) => None,
			AccountProfileResult::Cached { refresh_error, .. } => Some(*refresh_error),
			AccountProfileResult::Unavailable { error, .. } => Some(*error),
		}
	}

	pub(super) fn observing_activity(&self) -> bool {
		matches!(
			self.activity_error(),
			Some(
				AccountProfileErrorDto::ObservationPending | AccountProfileErrorDto::AccountChanged
			)
		)
	}

	pub(super) fn activity_needs_login(&self) -> bool {
		matches!(
			self.activity_error(),
			Some(
				AccountProfileErrorDto::RefreshRejected
					| AccountProfileErrorDto::RefreshAmbiguous
					| AccountProfileErrorDto::AccessRejectedAfterRefresh
					| AccountProfileErrorDto::Unauthorized
			)
		)
	}

	pub(super) fn can_retry_activity(&self, row: &AccountDto) -> bool {
		if let Some(
			AccountProfileResult::Cached { profile, .. } | AccountProfileResult::Current(profile),
		) = &self.profile
			&& (profile.account_id != row.account_id
				|| profile.account_revision != row.account_revision)
		{
			return false;
		}

		if self.activity_error().is_none() {
			return self.activity_read_failed;
		}

		matches!(
			self.activity_error(),
			Some(
				AccountProfileErrorDto::ProductStateUnavailable
					| AccountProfileErrorDto::CredentialUnavailable
					| AccountProfileErrorDto::CredentialBusy
					| AccountProfileErrorDto::ProviderUnavailable
					| AccountProfileErrorDto::ProtocolUnavailable
			)
		)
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
			self.finish(Some(Feedback::new(
				Tone::Error,
				cards::identify(descriptor, "Could not start the request. The card was not used."),
			)));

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
				let attempt = Attempt::new(&profile, &account, revision, descriptor, &key);
				let Some(dispatch) =
					journal_path().and_then(|path| Dispatch::record(&path, attempt))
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
			let message = failure
				.map(|reason| Feedback::new(Tone::Warning, cards::identify(descriptor, reason)));

			self.finish(message);
		});
	}
}

// Share the widest localized date across the roster. A receipt refresh that
// leaves the timestamps alone must not reformat dates or move the meters.
#[derive(PartialEq)]
pub(super) struct QuotaDates {
	labels: BTreeMap<i64, String>,
	width: f32,
	compact: bool,
}
impl QuotaDates {
	fn new(times: &BTreeSet<i64>, compact: bool) -> Self {
		let labels = times.iter().filter_map(|&t| Some((t, local_date_time(t)?))).collect();

		Self::from_labels(labels, compact)
	}

	fn from_labels(labels: BTreeMap<i64, String>, compact: bool) -> Self {
		// Match the meter's tabular digits. Proportional ones underestimate times like 11:15.
		let font = format!(
			"tabular-nums {}px {}",
			Self::size(compact) * prelude::font_scale(),
			settings::font_family()
		);
		let width = labels
			.values()
			.map(|s| prelude::measure_text(&font, s).0.ceil() + 4.)
			.fold(14., f32::max);

		Self { labels, width, compact }
	}

	fn size(compact: bool) -> f32 {
		if compact { 10.5 } else { 11.5 }
	}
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

pub(super) fn warning_for(row: &AccountDto, details: Option<&Details>) -> Option<Feedback> {
	let warn = |text| Some(Feedback::new(Tone::Warning, text));
	let error = |text| Some(Feedback::new(Tone::Error, text));

	if let Some(d) = details {
		if d.activity_needs_login() {
			return error("Sign in again to update activity.");
		}
		if d.activity_read_failed || (d.activity_error().is_some() && !d.observing_activity()) {
			return if matches!(
				d.profile,
				Some(AccountProfileResult::Cached { .. } | AccountProfileResult::Current(_))
			) {
				warn("Could not refresh. Showing saved activity.")
			} else {
				warn("Could not update activity.")
			};
		}
	}

	match row.observed_state {
		AccountObservedStateDto::PluginUnready =>
			return warn("Account provider unavailable. Open Diagnostics."),
		AccountObservedStateDto::Unavailable => return error("This account is unavailable."),
		_ => {},
	}

	if windows(row, details).iter().any(|w| matches!(w.result, AccountQuotaStateDto::Error { .. }))
	{
		return warn("Could not update usage limits.");
	}
	if details.is_some_and(|d| d.profile.is_none()) && !login::account_needs_login(row) {
		return warn("Could not load activity. Try again later.");
	}

	None
}

pub(super) fn windows(row: &AccountDto, details: Option<&Details>) -> [AccountQuotaWindowDto; 2] {
	let base = [row.five_hour_quota, row.seven_day_quota];
	let Some(
		ResetCardInventoryResult::Available {
			account_id,
			account_revision,
			five_hour_quota,
			seven_day_quota,
			..
		}
		| ResetCardInventoryResult::ObservationFailed {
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

	array::from_fn(|i| {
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

pub(super) fn quota_dates(c: Controller, compact: bool) -> Memo<QuotaDates> {
	let times = prelude::computed(move || {
		c.state.with(|s| {
			s.accounts
				.iter()
				.flat_map(|row| windows(row, s.details.get(&row.account_id)))
				.filter_map(resets_at)
				.collect::<BTreeSet<_>>()
		})
	});

	prelude::computed(move || times.with(|values| QuotaDates::new(values, compact)))
}

pub(super) fn quota(row: &AccountDto, details: Option<&Details>, dates: &QuotaDates) -> View {
	let mut meters =
		prelude::view().gap(prelude::px(2.)).opacity(if row.enabled { 1. } else { 0.45 });

	for (name, window) in ["5h", "7d"].into_iter().zip(windows(row, details)) {
		if window.result != AccountQuotaStateDto::NotApplicable {
			let fill = details.and_then(|d| d.submission.as_ref()?.fill(window.duration_minutes));

			meters = meters.child(meter(name, window, dates, fill));
		}
	}

	if let Some(amount) = credit_label(row.credits.as_ref()) {
		meters = meters.child(
			prelude::view()
				.flex_row()
				.justify_between()
				.child(accounts::note("Credits"))
				.child(accounts::note(amount)),
		);
	}

	meters
}

pub(super) fn local_date_time(seconds: i64) -> Option<String> {
	format_local_date_time(seconds, &NSLocale::autoupdatingCurrentLocale(), None)
}

pub(super) fn details(details: Option<&Details>, needs_login: bool, compact: bool) -> Option<View> {
	let body = match details.and_then(|d| d.profile.as_ref()) {
		Some(
			AccountProfileResult::Current(p) | AccountProfileResult::Cached { profile: p, .. },
		) => menu::metrics(p)?,
		_ if !needs_login && details.is_none_or(Details::observing_activity) => prelude::view()
			.flex_row()
			.gap(prelude::px(5.))
			.items_center()
			.child(motion::loading("Loading activity…", accounts::muted()))
			.child(accounts::note("Loading activity…")),
		// The account summary already owns the error and its next action.
		_ => return None,
	};

	Some(body.pt(prelude::px(if compact { 8. } else { 6. })).pb(prelude::px(if compact {
		0.
	} else {
		3.
	})))
}

pub(super) fn terminal(state: ResetCardOperationResult) -> bool {
	matches!(
		state,
		ResetCardOperationResult::Completed { .. }
			| ResetCardOperationResult::FailedBeforeEffect { .. }
	)
}

pub(super) fn saved_resets() -> Option<(PathBuf, Loaded)> {
	let path = journal_path()?;
	let saved = journal::load(&path);

	Some((path, saved))
}

/// A saved request has priority over the account's latest operation. Never replay a consume.
pub(super) async fn previous_reset(
	profile: &ClientProfile,
	id: &EntityId,
	saved: Option<&(PathBuf, Loaded)>,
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

fn resets_at(window: AccountQuotaWindowDto) -> Option<i64> {
	match window.result {
		AccountQuotaStateDto::Current { resets_at_unix_micros, .. } =>
			Some(resets_at_unix_micros / 1_000_000),
		_ => None,
	}
}

fn meter(
	name: &'static str,
	window: AccountQuotaWindowDto,
	dates: &QuotaDates,
	fill: Option<(Instant, u8)>,
) -> View {
	let remaining = match window.result {
		AccountQuotaStateDto::Current { used_percent, .. } =>
			Some(100_u8.saturating_sub(used_percent)),
		_ => None,
	};
	let date = resets_at(window).and_then(|t| dates.labels.get(&t)).map_or("—", String::as_str);
	let shown = prelude::signal(remaining);

	if let (Some((at, from)), Some(to)) = (fill, remaining)
		&& from < to
		&& !settings::reduced_motion()
	{
		// Keep the text and the meter on the same frame, even across a refresh.
		let value = move || {
			let progress = (at.elapsed().as_secs_f32() / 0.85).min(1.);

			to - (f32::from(to - from) * (1. - progress).powi(3)).round() as u8
		};

		shown.set(Some(value()));

		prelude::spawn(async move {
			while shown.get_untracked() != Some(to) {
				prelude::next_frame().await;

				shown.set(Some(value()));
			}
		});
	}

	let color = move || match shown.get() {
		Some(51..) => accounts::accent(),
		Some(21..) =>
			if crate::dark() {
				0xdaa520
			} else {
				0x986915
			},
		Some(_) => accounts::warning(),
		None => accounts::muted(),
	};
	let percent = remaining.map_or_else(|| "—".into(), |r| format!("{r}%"));
	let size = QuotaDates::size(dates.compact);
	let gap = prelude::px(if dates.compact { 4. } else { 8. });
	let description = if remaining.is_some() {
		format!("{name} quota remaining ({percent}). Resets {date}.")
	} else {
		format!("{name} quota unavailable.")
	};

	prelude::view()
		.flex_row()
		.w_full()
		.flex_wrap()
		.justify_end()
		.items_center()
		.gap_x(gap)
		.label(description.clone())
		.tooltip(overlay::hint(description))
		// Wrap the full date as a unit before the track loses its useful width.
		.child(
			prelude::view()
				.flex_row()
				.items_center()
				.gap(gap)
				.flex_1()
				.basis(prelude::px(108.))
				.min_w_0()
				.child(accounts::note(name).w(prelude::px(18.)).text_size(prelude::px(size)))
				.child(
					prelude::view()
						.flex_1()
						.min_w(prelude::px(0.))
						.h(prelude::px(5.))
						.rounded_full()
						.bg(prelude::rgba(if crate::dark() { 0xaaa4af36 } else { 0x6863722e }))
						.child(
							prelude::view()
								.h_full()
								.rounded_full()
								.w(move || {
									prelude::relative(f32::from(shown.get().unwrap_or(0)) / 100.)
								})
								.bg(move || prelude::rgb(color()))
								.opacity(0.84),
						),
				)
				.child(
					prelude::text(move || {
						shown.get().map_or_else(|| "—".to_owned(), |r| format!("{r}%"))
					})
					.text_size(prelude::px(size))
					.w(prelude::px(34.))
					.text_right()
					.tabular_nums()
					.text_color(move || prelude::rgb(color())),
				),
		)
		.child(
			accounts::note(date)
				.text_size(prelude::px(size))
				.font_family(crate::settings::font_family)
				.tabular_nums()
				.flex_none()
				.w(prelude::px(dates.width))
				.max_w(prelude::relative(1.))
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

	let amount = if magnitude < 1_000_000 {
		"<1".into()
	} else {
		grouped_count((magnitude + 500_000) / 1_000_000)
	};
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
	let result = formatter.stringFromDate(&date).to_string();

	(!result.is_empty()).then_some(result)
}

fn journal_path() -> Option<PathBuf> {
	if cfg!(test) {
		return None;
	}

	env::var_os("HOME")
		.map(PathBuf::from)
		.map(|home| home.join("Library/Application Support/Decodex/reset-card-pending-v1.json"))
}

#[cfg(test)]
mod tests {
	use nsh_core::{
		ApproxTextEngine, Bounds, Core, MountBatch, MountItem, Points, TextAlign, TextEngine,
		element::{ParentElement, Root, Styled},
		prelude::{self, IntoElement},
	};
	use nsh_platform_macos::CoreTextEngine;

	use crate::accounts::{
		activity::{
			self, AccountCreditsDto, AccountQuotaStateDto, AccountQuotaWindowDto, BTreeMap,
			BTreeSet, NSLocale, NSString, NSTimeZone, QuotaDates, ResetCardOperationResult,
			ResetCardOutcome,
		},
		cards::checks,
	};

	#[test]
	fn compact_quota_shows_remaining_percent_and_names_unavailable_windows() {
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
				duration_minutes: 10_080,
				observed_at_unix_micros: None,
				result: AccountQuotaStateDto::Unknown,
			};
			let dates =
				QuotaDates::new(&BTreeSet::from([activity::resets_at(current).unwrap()]), true);

			prelude::view()
				.child(activity::meter("5h", current, &dates, None))
				.child(activity::meter("7d", unknown, &dates, None))
		}

		let mut core =
			Core::new(ApproxTextEngine, prelude::size(prelude::px(258.), prelude::px(72.)));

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
	fn localized_reset_dates_do_not_pad_single_digit_days() {
		let utc = NSTimeZone::timeZoneForSecondsFromGMT(0);

		for (locale, day) in [("en_US", "Jan 1"), ("zh_CN", "1月1日")] {
			let locale = NSLocale::localeWithLocaleIdentifier(&NSString::from_str(locale));
			let date =
				activity::format_local_date_time(1_798_815_000, &locale, Some(&utc)).unwrap();

			assert!(date.contains(day), "{date:?}");
			assert!(!date.contains('\u{2007}'), "{date:?}");
		}
	}

	fn date_frame(batch: &MountBatch, date: &str) -> Bounds<Points> {
		let (id, lines) = batch
			.items
			.iter()
			.find_map(|item| match item {
				MountItem::Text { id, text, layout, .. } if text.text == date => {
					assert_eq!(text.align, TextAlign::Right);
					assert_eq!(text.max_lines, 0);

					Some((*id, CoreTextEngine::default().lines(layout)))
				},
				_ => None,
			})
			.unwrap();
		let frame = batch
			.items
			.iter()
			.find_map(|item| match item {
				MountItem::Frame { id: key, frame } if *key == id => Some(*frame),
				_ => None,
			})
			.unwrap();

		assert_eq!(lines.len(), 1, "{date} {frame:?}");
		assert!(lines[0].width <= frame.size.width, "{date} {frame:?}");

		frame
	}

	#[test]
	fn compact_quota_aligns_complete_reset_times_with_tabular_digits() {
		const DATES: [&str; 2] = ["Dec 26 at 11:15", "Jan 1 at 14:50"];

		#[nsh_core::prelude::component]
		fn Meters() -> impl IntoElement {
			let dates = QuotaDates::from_labels(
				BTreeMap::from([(1, DATES[0].into()), (2, DATES[1].into())]),
				true,
			);
			let current = |duration_minutes, resets_at_unix_micros| AccountQuotaWindowDto {
				duration_minutes,
				observed_at_unix_micros: Some(1),
				result: AccountQuotaStateDto::Current { used_percent: 0, resets_at_unix_micros },
			};

			prelude::view()
				.gap(prelude::px(2.))
				.child(activity::meter("5h", current(300, 1_000_000), &dates, None))
				.child(activity::meter("7d", current(10_080, 2_000_000), &dates, None))
		}

		let width = prelude::px(256.);
		let mut core = Core::new(CoreTextEngine::default(), prelude::size(width, prelude::px(72.)));

		core.mount_root(&Root::of::<Meters>());

		let batch = core.commit().unwrap();
		let [december, january] = DATES.map(|date| date_frame(&batch, date));

		assert_eq!(december.left(), january.left());

		for frame in [december, january] {
			assert_eq!(frame.right(), width);
			assert!(frame.top() < prelude::px(12.), "{frame:?}");
		}
	}

	#[test]
	fn a_narrow_quota_keeps_the_track_and_moves_the_whole_date_below_it() {
		const DATE: &str = "Dec 23 at 12:45 PM";

		#[nsh_core::prelude::component]
		fn TestQuota() -> impl IntoElement {
			let window = AccountQuotaWindowDto {
				duration_minutes: 300,
				observed_at_unix_micros: Some(1),
				result: AccountQuotaStateDto::Current {
					used_percent: 23,
					resets_at_unix_micros: 2_000_000,
				},
			};
			let dates = QuotaDates {
				labels: BTreeMap::from([(2, DATE.into())]),
				width: 126.,
				compact: false,
			};

			prelude::view().child(activity::meter("5h", window, &dates, None))
		}

		for (width, narrow) in [(172., true), (246., false), (590., false)] {
			let mut core = Core::new(
				CoreTextEngine::default(),
				prelude::size(prelude::px(width), prelude::px(86.)),
			);

			core.mount_root(&Root::of::<TestQuota>());

			let batch = core.commit().unwrap();
			let frame = date_frame(&batch, DATE);

			assert!(
				frame.origin.x.0 >= 0.
					&& frame.origin.x.0 + frame.size.width.0 <= width + 1.
					&& frame.size.width.0 >= 125.,
				"{width} {frame:?}"
			);
			assert_eq!(frame.origin.y.0 > 12., narrow, "{width} {frame:?}");
			assert!(batch.items.iter().any(|i|matches!(i,MountItem::Frame{frame,..} if frame.size.height.0==5. && frame.size.width.0>=37.)), "track missing at {width}");
		}
	}

	#[test]
	fn credits_below_one_stay_fractional_and_dollars_use_the_unrounded_balance() {
		let mut credits = AccountCreditsDto {
			has_credits: true,
			unlimited: false,
			balance_micros: None,
			balance_decimal: None,
		};

		assert!(activity::credit_label(Some(&credits)).is_none());

		for (micros, expected) in [
			(-1, None),
			(0, None),
			(1, Some("<1 (< $0.01)")),
			(500_000, Some("<1 (≈ $0.02)")),
			(750_000, Some("<1 (≈ $0.03)")),
			(999_999, Some("<1 (≈ $0.04)")),
			(1_000_000, Some("1 (≈ $0.04)")),
			(1_500_000, Some("2 (≈ $0.06)")),
			(123_250_000, Some("123 (≈ $4.93)")),
		] {
			credits.balance_micros = Some(micros);

			assert_eq!(
				activity::credit_label(Some(&credits)).as_deref(),
				expected,
				"{micros} micros"
			);
		}

		credits.balance_micros = Some(0);
		credits.balance_decimal = Some("0.0000001".into());

		assert_eq!(activity::credit_label(Some(&credits)).as_deref(), Some("<1 (< $0.01)"));

		credits.balance_decimal = Some("-0.0000001".into());

		assert!(activity::credit_label(Some(&credits)).is_none());
	}

	#[test]
	fn settings_and_menu_show_the_same_fractional_credit_row() {
		#[nsh_core::prelude::component]
		fn Rows() -> impl IntoElement {
			let (mut row, _) = checks::inventory(0);

			row.credits = Some(AccountCreditsDto {
				has_credits: true,
				unlimited: false,
				balance_micros: Some(750_000),
				balance_decimal: None,
			});

			let render =
				|compact| activity::quota(&row, None, &QuotaDates::new(&BTreeSet::new(), compact));

			prelude::view().child(render(false)).child(render(true))
		}

		let mut core =
			Core::new(ApproxTextEngine, prelude::size(prelude::px(258.), prelude::px(180.)));

		core.mount_root(&Root::of::<Rows>());

		let batch = core.commit().expect("account rows");
		let labels = batch.items.iter().filter(
			|item| matches!(item, MountItem::Text { text, .. } if text.text == "<1 (≈ $0.03)"),
		);

		assert_eq!(labels.count(), 2);
	}

	#[test]
	fn missing_and_ambiguous_reset_receipts_are_not_terminal() {
		assert!(!activity::terminal(ResetCardOperationResult::NotFound));
		assert!(!activity::terminal(ResetCardOperationResult::EffectAmbiguous));
		assert!(!activity::terminal(ResetCardOperationResult::Prepared));
		assert!(activity::terminal(ResetCardOperationResult::Completed {
			outcome: ResetCardOutcome::Reset
		}));
	}
}
