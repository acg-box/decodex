//! Saved activity for the account cards and the status item's account pool.
use std::collections::{BTreeMap, HashSet};

use nsh_core::prelude::{
	self, AccessibilityRole, Accessible as _, FontWeight, Interactive as _, ParentElement as _,
	Styled as _, View,
};
use time::{Date, Duration, format_description::well_known::Iso8601};

use crate::{
	accounts::service::{Load, State},
	overlay,
};
use decodex_protocol::{AccountProfileDto, AccountProfileResult, EntityId};

const DAYS: usize = 36;
const HEIGHT: f32 = 16.;

pub(super) struct Overview {
	roster: HashSet<EntityId>,
	activity: Activity,
}
impl Overview {
	pub(super) fn at_open(state: &State) -> Option<Self> {
		let activity = overview(state)?;

		Some(Self {
			roster: state.accounts.iter().map(|a| a.account_id.clone()).collect(),
			activity,
		})
	}

	fn refresh(&mut self, state: &State) {
		// Keep the last complete total through a revision refresh for this same pool.
		if let Some(next) = Self::at_open(state) {
			*self = next;
		} else if state.load != Load::Ready
			|| self.roster.len() != state.accounts.len()
			|| state.accounts.iter().any(|a| !self.roster.contains(&a.account_id))
			|| state.accounts.iter().all(|a| state.details.contains_key(&a.account_id))
		{
			self.activity = Activity::default();
		}
	}

	pub(super) fn render(&mut self, state: &State) -> View {
		self.refresh(state);

		self.activity.render(true)
	}
}

#[derive(Default)]
struct Activity {
	total: Option<u64>,
	peak: Option<u64>,
	longest: Option<u64>,
	streak: Option<u32>,
	best: Option<u32>,
	daily: BTreeMap<Date, u64>,
}
impl Activity {
	fn empty(&self) -> bool {
		self.total.is_none()
			&& self.peak.is_none()
			&& self.longest.is_none()
			&& self.streak.is_none()
			&& self.best.is_none()
			&& self.daily.is_empty()
	}

	fn add(&mut self, profile: &AccountProfileDto) {
		if let Some(value) = profile.lifetime_tokens {
			self.total = Some(self.total.unwrap_or(0).saturating_add(value));
		}

		// These are records for one account, whereas daily bars are totals across accounts.
		self.peak = self.peak.max(profile.peak_daily_tokens);
		self.longest = self.longest.max(profile.longest_task_seconds);
		self.streak = self.streak.max(profile.current_streak_days);
		self.best = self.best.max(profile.longest_streak_days);

		for day in &profile.daily_usage {
			if let Ok(date) = Date::parse(day.start_date.as_str(), &Iso8601::DATE) {
				let value = self.daily.entry(date).or_default();

				*value = value.saturating_add(day.tokens);
			}
		}
	}

	fn fields(&self) -> Vec<(&'static str, String)> {
		let streak = match (self.streak, self.best) {
			(Some(current), Some(best)) => Some(format!("{current}d (best {best}d)")),
			(Some(current), None) => Some(format!("{current}d")),
			(None, Some(best)) => Some(format!("Best {best}d")),
			(None, None) => None,
		};

		[
			("Total tokens", self.total.map(compact)),
			("Daily peak", self.peak.map(compact)),
			("Streak", streak),
			("Longest task", self.longest.map(duration)),
		]
		.into_iter()
		.filter_map(|(label, value)| Some((label, value?)))
		.collect()
	}

	fn render(&self, overview: bool) -> View {
		let fields = self.fields();
		let fields = if overview {
			["Total tokens", "Daily peak", "Streak", "Longest task"]
				.map(|name| {
					fields
						.iter()
						.find(|(key, _)| *key == name)
						.cloned()
						.unwrap_or_else(|| (name, "—".into()))
				})
				.to_vec()
		} else {
			fields
		};
		let (ink, muted) = if crate::dark() { (0xdee2ea, 0xa7b1c0) } else { (0x252c39, 0x556378) };
		let mut grid = prelude::view()
			.w_full()
			.flex_row()
			.flex_wrap()
			.justify_between()
			.gap_x(prelude::px(12.))
			.gap_y(prelude::px(4.));

		for offset in 0..fields.len().min(2) {
			let cells = fields.iter().skip(offset).step_by(2).map(|(label, value)| {
				prelude::view()
					.flex_row()
					.items_center()
					.justify_between()
					.gap(prelude::px(2.))
					.label(format!("{label} ({value})"))
					.child(
						prelude::text(*label)
							.flex_none()
							.text_size(prelude::px(9.8))
							.line_height(prelude::px(13.))
							.text_color(prelude::rgb(muted)),
					)
					.child(
						prelude::text(value.clone())
							.flex_none()
							.text_size(prelude::px(10.4))
							.line_height(prelude::px(13.))
							.font_weight(FontWeight::MEDIUM)
							.tabular_nums()
							.text_color(prelude::rgb(ink)),
					)
			});

			grid = grid.child(prelude::view().flex_none().gap(prelude::px(4.)).children(cells));
		}

		let mut content = prelude::view()
			.w_full()
			.px(prelude::px(if overview { 2. } else { 0. }))
			.gap(prelude::px(4.))
			.child(grid);

		if let Some((first, bars)) = self.bars() {
			content = content.child(chart(first, bars));
		}

		content
	}

	fn bars(&self) -> Option<(Date, [u64; DAYS])> {
		let (&last, _) = self.daily.last_key_value()?;
		let first = last.checked_sub(Duration::days((DAYS - 1) as i64))?;
		let mut buckets = [0; DAYS];

		for (&date, &value) in self.daily.range(first..) {
			buckets[(date - first).whole_days() as usize] = value;
		}

		Some((first, buckets))
	}
}

pub(crate) fn metrics(profile: &AccountProfileDto) -> Option<View> {
	let mut activity = Activity::default();

	activity.add(profile);

	(!activity.empty()).then(|| activity.render(false))
}

pub(crate) fn empty_overview() -> View {
	Activity::default().render(true).child(
		prelude::view()
			.h(prelude::px(0.5))
			.mt(prelude::px(2.))
			.bg(prelude::rgba(if crate::dark() { 0xffffff1f } else { 0x0000001f })),
	)
}

fn overview(state: &State) -> Option<Activity> {
	if state.load != Load::Ready || state.accounts.is_empty() {
		return None;
	}

	let mut activity = Activity::default();

	for row in &state.accounts {
		// Wait for all reads to settle. A cached profile can still contain usable history.
		let details = state.details.get(&row.account_id)?;

		if let Some(
			AccountProfileResult::Cached { profile, .. } | AccountProfileResult::Current(profile),
		) = details.profile.as_ref()
			&& profile.account_revision == row.account_revision
			&& profile.account_id == row.account_id
		{
			activity.add(profile);
		}
	}

	(!activity.empty()).then_some(activity)
}

fn chart(first: Date, bars: [u64; DAYS]) -> View {
	let peak = bars.iter().copied().max().unwrap_or(0);
	let total = bars.iter().copied().fold(0_u64, u64::saturating_add);
	let last = first + Duration::days((DAYS - 1) as i64);
	let color = super::menu_accent();
	let (low, high) = if crate::dark() { (0.30, 0.65) } else { (0.36, 0.86) };

	prelude::view()
		.w_full()
		.h(prelude::px(HEIGHT))
		.flex_none()
		.relative()
		.child(
			prelude::view()
				.absolute()
				.left(prelude::px(0.))
				.bottom(prelude::px(0.))
				.w_full()
				.h(prelude::px(0.5))
				.bg(prelude::rgba(if crate::dark() { 0xffffff16 } else { 0x0000001c })),
		)
		.flex_row()
		.items_end()
		.gap(prelude::px(1.5))
		.role(AccessibilityRole::Image)
		.label(format!(
			"Daily token usage from {first} through {last}, {} tokens total, {} tokens peak",
			grouped(total),
			grouped(peak)
		))
		.children(bars.into_iter().enumerate().map(|(i, value)| {
			let date = first + Duration::days(i as i64);
			let intensity = (value as f32 / peak.max(1) as f32).sqrt();
			let height = if value == 0 { 1. } else { (HEIGHT * intensity).max(2.) };

			prelude::view()
				.flex_1()
				.h(prelude::px(HEIGHT))
				.justify_end()
				.tooltip(overlay::hint(format!("{date} ({} tokens)", grouped(value))))
				.child(
					prelude::view()
						.h(prelude::px(height))
						.rounded(prelude::px(1.5))
						.bg(prelude::rgb(color))
						.opacity(low + (high - low) * intensity),
				)
		}))
}

fn compact(value: u64) -> String {
	let (divisor, suffix) = match value {
		999_950_000.. => (1_000_000_000., "B"),
		999_950.. => (1_000_000., "M"),
		1_000.. => (1_000., "K"),
		_ => return value.to_string(),
	};
	let text = format!("{:.1}", value as f64 / divisor);

	format!("{}{suffix}", text.trim_end_matches(".0"))
}

fn grouped(value: u64) -> String {
	let digits = value.to_string();
	let mut label = String::new();

	for (index, digit) in digits.chars().enumerate() {
		if index > 0 && (digits.len() - index).is_multiple_of(3) {
			label.push(',');
		}

		label.push(digit);
	}

	label
}

fn duration(seconds: u64) -> String {
	let (hours, minutes, seconds) = (seconds / 3_600, seconds / 60 % 60, seconds % 60);

	match (hours, minutes, seconds) {
		(0, 0, s) => format!("{s}s"),
		(0, m, 0) => format!("{m}m"),
		(0, m, s) => format!("{m}m {s}s"),
		(h, 0, _) => format!("{h}h"),
		(h, m, _) => format!("{h}h {m}m"),
	}
}

#[cfg(test)]
mod tests {
	use crate::{
		accounts::service::Details,
		menu::activity::{
			AccountProfileDto, AccountProfileResult, Activity, Load, Overview, State,
		},
	};
	use decodex_protocol::{
		AccountDto, AccountLifecycleReadinessDto, AccountObservedStateDto,
		AccountProfileDailyUsageDto, AccountProfileEmailDto, AccountQuotaStateDto,
		AccountQuotaWindowDto, EntityId, EntityRevision, WireText,
	};

	fn profile(id: &str, total: u64, records: &[(&str, u64)]) -> AccountProfileDto {
		AccountProfileDto {
			account_id: EntityId::new(id).unwrap(),
			account_revision: EntityRevision(1),
			observed_at_unix_micros: 100,
			email: AccountProfileEmailDto::Redacted,
			plan_type: None,
			display_name: None,
			username: None,
			lifetime_tokens: Some(total),
			peak_daily_tokens: None,
			longest_task_seconds: None,
			current_streak_days: None,
			longest_streak_days: None,
			daily_usage: records
				.iter()
				.map(|(day, tokens)| AccountProfileDailyUsageDto {
					start_date: WireText::new(*day).unwrap(),
					tokens: *tokens,
				})
				.collect(),
		}
	}

	#[test]
	fn a_refresh_preserves_the_total_only_for_the_same_pool() {
		let quota = |duration_minutes| AccountQuotaWindowDto {
			duration_minutes,
			observed_at_unix_micros: None,
			result: AccountQuotaStateDto::Unknown,
		};
		let snapshot = profile("a", 1_000, &[]);
		let row = AccountDto {
			account_id: snapshot.account_id.clone(),
			alias: WireText::new("A").unwrap(),
			enabled: true,
			account_revision: snapshot.account_revision,
			observed_state: AccountObservedStateDto::Unknown,
			lifecycle_readiness: AccountLifecycleReadinessDto::Ready,
			credential_binding: None,
			unsettled_operation: None,
			credits: None,
			five_hour_quota: quota(300),
			seven_day_quota: quota(10_080),
		};
		let mut state = State { load: Load::Ready, accounts: vec![row], ..State::default() };

		assert!(Overview::at_open(&state).is_none());

		state.details.insert(
			snapshot.account_id.clone(),
			Details {
				profile: Some(AccountProfileResult::Current(Box::new(snapshot))),
				..Details::default()
			},
		);

		let mut summary = Overview::at_open(&state).unwrap();

		state.load = Load::Failed(crate::accounts::service::ListError::Stale);

		assert!(Overview::at_open(&state).is_none());

		state.load = Load::Ready;

		state.details.clear();

		state.accounts[0].account_revision = EntityRevision(2);

		summary.refresh(&state);

		assert_eq!(summary.activity.total, Some(1_000));

		state.accounts[0].account_id = EntityId::new("b").unwrap();

		summary.refresh(&state);

		assert!(summary.activity.empty());
	}

	#[test]
	fn pooled_usage_keeps_sparse_days_and_only_the_last_36_calendar_days() {
		let mut activity = Activity::default();

		activity.add(&profile("a", 5_000, &[("2024-01-01", 100), ("2024-02-29", 400)]));
		activity.add(&profile("b", 6_000, &[("2024-02-29", 800), ("2024-03-03", 200)]));

		let (start, bars) = activity.bars().unwrap();

		assert_eq!(start.to_string(), "2024-01-28");
		assert_eq!(bars[32..], [1_200, 0, 0, 200]);
		assert_eq!(bars.iter().sum::<u64>(), 1_400);
		assert_eq!(activity.fields(), [("Total tokens", String::from("11K"))]);
	}

	#[test]
	fn individual_records_keep_the_best_reported_value() {
		let mut activity = Activity::default();
		let mut a = profile("a", u64::MAX, &[]);
		let mut b = profile("b", 1, &[]);

		a.peak_daily_tokens = Some(140);
		a.longest_task_seconds = Some(3_661);
		a.longest_streak_days = Some(12);
		b.current_streak_days = Some(2);
		b.peak_daily_tokens = Some(120);

		activity.add(&a);
		activity.add(&b);

		assert_eq!(activity.total, Some(u64::MAX));
		assert_eq!(activity.peak, Some(140));
		assert_eq!(activity.fields()[2].1, "2d (best 12d)");
		assert_eq!(activity.fields()[3].1, "1h 1m");
		assert!(activity.bars().is_none());
	}
}
