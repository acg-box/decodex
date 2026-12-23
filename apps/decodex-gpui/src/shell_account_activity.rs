//! Account activity uses the menu-bar label/value hierarchy within the Settings card.
use std::{
	mem,
	time::{Duration, Instant},
};

use gpui::{
	self, AnyElement, InteractiveElement as _, IntoElement as _, ParentElement as _, Role,
	SharedString, StatefulInteractiveElement as _, Styled as _,
};

use crate::{
	account_profile::AccountProfileLoadState,
	shell::{
		self, AccountProfileSnapshot, Shell, WB_TEXT_FAINT, WB_TEXT_MUTED, account_feedback,
		agent_surface,
	},
	ui_loading,
	ui_motion::HoverHint as _,
	ui_theme::{self, ColorScheme, SETTINGS_HELP_SIZE, TEXT, typography},
};
#[cfg(any(test, feature = "visual-capture"))] use decodex_protocol::AccountProfileEmailDto;
use decodex_protocol::{
	AccountDto, AccountProfileDailyUsageDto, AccountProfileDto, AccountProfileErrorDto,
	AccountProfileResult, WireText,
};

pub(super) struct AccountActivity {
	pub(super) snapshot: AccountProfileSnapshot,
	pub(super) captured_at: Instant,
	previous_usage: Option<(Box<AccountProfileDto>, Instant)>,
}
impl AccountActivity {
	pub(super) fn new(snapshot: AccountProfileSnapshot) -> Self {
		Self { snapshot, captured_at: Instant::now(), previous_usage: None }
	}

	pub(super) fn update(&mut self, snapshot: AccountProfileSnapshot) {
		let previous = mem::replace(&mut self.snapshot, snapshot);
		let captured_at = mem::replace(&mut self.captured_at, Instant::now());

		if Self::profile(&self.snapshot).is_some() {
			self.previous_usage = None;
		} else if previous.load == AccountProfileLoadState::Ready
			&& let Some(
				AccountProfileResult::Current(profile)
				| AccountProfileResult::Cached { profile, .. },
			) = previous.result
		{
			self.previous_usage = Some((profile, captured_at));
		}
	}

	pub(super) fn current(&self, account: &AccountDto) -> Option<&AccountProfileSnapshot> {
		(self.snapshot.selected_revision == Some(account.account_revision))
			.then_some(&self.snapshot)
	}

	pub(super) fn usage(&self) -> Option<(&AccountProfileDto, Instant)> {
		Self::profile(&self.snapshot)
			.map(|profile| (profile, self.captured_at))
			.or_else(|| self.previous_usage.as_ref().map(|(profile, at)| (&**profile, *at)))
	}

	pub(super) fn usage_loaded(&self, account: &AccountDto) -> bool {
		self.usage().is_some()
			|| self.current(account).is_some_and(|snapshot| {
				snapshot.load == AccountProfileLoadState::Ready
					&& matches!(
						snapshot.result,
						Some(AccountProfileResult::Unavailable { error, .. })
							if !matches!(error, AccountProfileErrorDto::AccountChanged | AccountProfileErrorDto::ObservationPending)
					)
			})
	}

	pub(super) fn observation_pending(&self) -> bool {
		matches!(
			self.snapshot.result,
			Some(
				AccountProfileResult::Cached {
					refresh_error: AccountProfileErrorDto::ObservationPending,
					..
				} | AccountProfileResult::Unavailable {
					error: AccountProfileErrorDto::ObservationPending,
					..
				}
			)
		)
	}

	pub(super) fn read_due(&self, now: Instant) -> bool {
		let interval = if self.observation_pending() {
			Duration::from_secs(2)
		} else {
			Duration::from_secs(30)
		};

		now - self.captured_at >= interval
	}

	fn profile(snapshot: &AccountProfileSnapshot) -> Option<&AccountProfileDto> {
		if snapshot.load != AccountProfileLoadState::Ready {
			return None;
		}

		match snapshot.result.as_ref()? {
			AccountProfileResult::Current(profile)
			| AccountProfileResult::Cached { profile, .. } => Some(profile),
			AccountProfileResult::Unavailable { .. } => None,
		}
	}
}

#[cfg(any(test, feature = "visual-capture"))]
impl Shell {
	pub(super) fn seed_account_activity(&mut self) {
		for account in &self.accounts.accounts {
			let profile = AccountProfileDto {
				account_id: account.account_id.clone(),
				account_revision: account.account_revision,
				observed_at_unix_micros: 0,
				email: AccountProfileEmailDto::Redacted,
				plan_type: Some(WireText::new("pro").expect("fixture plan")),
				display_name: None,
				username: None,
				lifetime_tokens: Some(1_240_000),
				peak_daily_tokens: Some(82_000),
				longest_task_seconds: Some(3_600),
				current_streak_days: Some(7),
				longest_streak_days: Some(12),
				daily_usage: (1..=28)
					.map(|day| AccountProfileDailyUsageDto {
						start_date: WireText::new(format!("2026-09-{day:02}"))
							.expect("fixture date"),
						tokens: ((day * 137) % 83) * 1_000,
					})
					.collect(),
			};
			let mut snapshot = self.account_profile.clone();

			snapshot.selected = Some(account.account_id.clone());
			snapshot.selected_revision = Some(account.account_revision);
			snapshot.load = AccountProfileLoadState::Ready;
			snapshot.result = Some(AccountProfileResult::Current(Box::new(profile)));

			self.account_activity
				.insert(account.account_id.clone(), AccountActivity::new(snapshot));
		}
	}
}

pub(super) fn panel(shell: &Shell, account: &AccountDto) -> Option<AnyElement> {
	let snapshot = shell.account_activity.get(&account.account_id).and_then(|a| a.current(account));

	render_panel(
		account,
		snapshot.and_then(AccountActivity::profile),
		loading(snapshot),
		|values| settings_metrics(account, values),
		chart,
	)
}

pub(super) fn current_result<'a>(
	shell: &'a Shell,
	account: &AccountDto,
) -> Option<&'a AccountProfileResult> {
	shell
		.account_activity
		.get(&account.account_id)
		.and_then(|activity| activity.current(account))
		.and_then(|snapshot| snapshot.result.as_ref())
}

pub(super) fn plan(result: &AccountProfileResult) -> Option<&WireText> {
	match result {
		AccountProfileResult::Current(profile) | AccountProfileResult::Cached { profile, .. } =>
			profile.plan_type.as_ref(),
		AccountProfileResult::Unavailable { plan_type, .. } => plan_type.as_ref(),
	}
}

pub(super) fn panel_with_metrics(
	shell: &Shell,
	account: &AccountDto,
	grid: impl FnOnce(Vec<(&'static str, String)>) -> AnyElement,
	daily_chart: impl FnOnce(&[AccountProfileDailyUsageDto]) -> Option<AnyElement>,
) -> Option<AnyElement> {
	let activity = shell.account_activity.get(&account.account_id);

	render_panel(
		account,
		activity.and_then(AccountActivity::usage).map(|(profile, _)| profile),
		loading(activity.and_then(|a| a.current(account))),
		grid,
		daily_chart,
	)
}

pub(super) fn chart(records: &[AccountProfileDailyUsageDto]) -> Option<AnyElement> {
	let peak = records.iter().map(|day| day.tokens).max()?.max(1);
	let usage_ink = ColorScheme::current().usage_chart_ink();

	Some(
		gpui::div()
			.id("account-activity-chart")
			.debug_selector(|| "account-activity-chart".into())
			.h(gpui::px(18.))
			.w_full()
			.flex()
			.items_end()
			.gap(gpui::px(1.5))
			.border_b_1()
			.border_color(ui_theme::rgba(0xffffff16))
			.children(records.iter().enumerate().map(|(index, day)| {
				let tip = format!("{}: {} tokens", day.start_date.as_str(), day.tokens);

				gpui::div()
					.id(("account-activity-day", index))
					.flex_1()
					.h(gpui::px(if day.tokens == 0 {
						1.
					} else {
						(18. * (day.tokens as f32 / peak as f32).sqrt()).max(2.)
					}))
					.rounded(gpui::px(1.5))
					.bg(if day.tokens == 0 { ui_theme::rgb(WB_TEXT_FAINT) } else { usage_ink }
						.opacity(0.65))
					.hover_hint(tip.clone())
			}))
			.into_any_element(),
	)
}

pub(super) fn metrics(profile: &AccountProfileDto) -> Vec<(&'static str, String)> {
	let mut metrics = Vec::new();

	if let Some(value) = profile.lifetime_tokens {
		metrics.push(("Total tokens", agent_surface::compact_tokens(value)));
	}
	if let Some(value) = profile.peak_daily_tokens {
		metrics.push(("Daily peak", agent_surface::compact_tokens(value)));
	}

	let streak = match (profile.current_streak_days, profile.longest_streak_days) {
		(Some(current), Some(longest)) => Some(format!("{current}d (best {longest}d)")),
		(Some(current), None) => Some(format!("{current}d")),
		(None, Some(longest)) => Some(format!("Best {longest}d")),
		(None, None) => None,
	};

	if let Some(value) = streak {
		metrics.push(("Streak", value));
	}
	if let Some(seconds) = profile.longest_task_seconds {
		let (hours, minutes, remainder) = (seconds / 3_600, (seconds % 3_600) / 60, seconds % 60);
		let value = if hours > 0 {
			if minutes > 0 { format!("{hours}h {minutes}m") } else { format!("{hours}h") }
		} else if minutes > 0 {
			if remainder > 0 { format!("{minutes}m {remainder}s") } else { format!("{minutes}m") }
		} else {
			format!("{seconds}s")
		};

		metrics.push(("Longest task", value));
	}

	metrics
}

fn loading(snapshot: Option<&AccountProfileSnapshot>) -> bool {
	snapshot.is_none_or(|snapshot| match snapshot.load {
		AccountProfileLoadState::Loading => true,
		AccountProfileLoadState::Ready => matches!(
			snapshot.result,
			Some(AccountProfileResult::Unavailable {
				error: AccountProfileErrorDto::ObservationPending
					| AccountProfileErrorDto::AccountChanged,
				..
			})
		),
		_ => false,
	})
}

fn render_panel(
	account: &AccountDto,
	profile: Option<&AccountProfileDto>,
	loading: bool,
	grid: impl FnOnce(Vec<(&'static str, String)>) -> AnyElement,
	daily_chart: impl FnOnce(&[AccountProfileDailyUsageDto]) -> Option<AnyElement>,
) -> Option<AnyElement> {
	let loading = loading && !shell::account_needs_login(account);
	let account = &account.account_id;
	let content = gpui::div()
		.id(SharedString::from(format!("account-activity-{}", account.as_str())))
		.debug_selector({
			let account = account.clone();

			move || format!("account-activity-{}", account.as_str())
		})
		.w_full()
		.flex()
		.flex_col()
		.gap(gpui::px(8.))
		.text_size(typography::text_size(SETTINGS_HELP_SIZE))
		.line_height(typography::text_size(16.))
		.text_color(ui_theme::rgb(WB_TEXT_MUTED));
	let Some(profile) = profile else {
		return loading.then(|| {
			let label = "Loading activity…";

			content
				.child(account_feedback::detail(
					format!("account-activity-loading-{}", account.as_str()),
					label,
					ui_loading::progress(label),
				))
				.into_any_element()
		});
	};
	let values = metrics(profile);
	let chart = daily_chart(&profile.daily_usage);
	let grid = (!values.is_empty()).then(|| grid(values));

	(grid.is_some() || chart.is_some())
		.then(|| content.children(grid).children(chart).into_any_element())
}

fn settings_metrics(account: &AccountDto, values: Vec<(&'static str, String)>) -> AnyElement {
	let account = &account.account_id;

	gpui::div()
		.w_full()
		.grid()
		.grid_cols(2)
		.gap_x(gpui::px(32.))
		.gap_y(gpui::px(4.))
		.children(values.into_iter().enumerate().map(|(index, (label, value))| {
			gpui::div()
				.id(("account-activity-metric", index))
				.debug_selector({
					let account = account.clone();

					move || format!("account-activity-metric-{}-{index}", account.as_str())
				})
				.role(Role::Label)
				.aria_label(format!("{label}: {value}"))
				.flex()
				.min_w_0()
				.items_center()
				.justify_between()
				.gap_3()
				.whitespace_nowrap()
				.child(gpui::div().text_color(ui_theme::rgb(WB_TEXT_MUTED)).child(label))
				.child(
					gpui::div()
						.flex_none()
						.text_color(ui_theme::rgb(TEXT))
						.font_features(ui_theme::tabular_figures())
						.child(value),
				)
		}))
		.into_any_element()
}

#[cfg(test)]
mod tests {
	use std::mem;

	use futures_util::FutureExt as _;
	use gpui::TestAppContext;

	use crate::{
		account_profile::AccountProfileLoadState,
		client_lifecycle::ConnectionView,
		shell::{Destination, Shell},
	};
	use decodex_protocol::{
		CURRENT_VERSION, QueryPayload, QueryResultEnvelope, QueryResultPayload, ServerId,
	};

	#[gpui::test]
	fn account_details_animate_without_moving_the_identity_or_overlapping_siblings(
		cx: &mut TestAppContext,
	) {
		let (shell, visual) =
			cx.add_window_view(|window, cx| Shell::new(window, cx, ConnectionView::Stopped));

		shell.update(visual, |s, cx| s.open_settings(Destination::Accounts, cx));

		let settings = &mut *visual;

		shell.update(settings, |s, cx| {
			s.visual_accounts_and_health();
			cx.notify();
		});
		settings.update(crate::ui_frame::draw_current_frame);

		let collapsed = settings.debug_bounds("account-card-1").unwrap();
		let identity = settings.debug_bounds("account-identity-0").unwrap();

		for _ in 0..3 {
			settings.simulate_click(identity.center(), Default::default());
			settings.update(crate::ui_frame::draw_current_frame);

			assert_eq!(settings.debug_bounds("account-card-1").unwrap(), collapsed);

			settings.executor().advance_clock(std::time::Duration::from_millis(50));
			settings.update(crate::ui_frame::draw_frame);

			let opening = settings.debug_bounds("account-card-1").unwrap();

			settings.executor().advance_clock(std::time::Duration::from_millis(150));
			settings.update(crate::ui_frame::draw_frame);

			let expanded = settings.debug_bounds("account-card-1").unwrap();
			let activity = settings
				.debug_bounds("account-activity-70000000-0000-4000-8000-000000000001")
				.unwrap();

			assert!(
				expanded.top() > activity.bottom(),
				"details must not overlap the next account"
			);
			assert!(opening.top() > collapsed.top() && opening.top() < expanded.top());
			assert_eq!(settings.debug_bounds("account-identity-0").unwrap(), identity);

			for _ in 0..3 {
				settings.update(crate::ui_frame::draw_frame);

				assert_eq!(settings.debug_bounds("account-card-1").unwrap(), expanded);
			}

			settings.simulate_click(identity.center(), Default::default());
			settings.update(crate::ui_frame::draw_current_frame);

			assert_eq!(settings.debug_bounds("account-card-1").unwrap(), expanded);

			settings.executor().advance_clock(std::time::Duration::from_millis(50));
			settings.update(crate::ui_frame::draw_frame);

			let closing = settings.debug_bounds("account-card-1").unwrap();

			assert!(closing.top() > collapsed.top() && closing.top() < expanded.top());

			settings.executor().advance_clock(std::time::Duration::from_millis(150));
			settings.update(crate::ui_frame::draw_frame);

			assert_eq!(settings.debug_bounds("account-card-1").unwrap(), collapsed);
			assert!(
				settings
					.debug_bounds("account-activity-70000000-0000-4000-8000-000000000001")
					.is_none()
			);
		}
	}

	#[gpui::test]
	fn startup_warms_the_hidden_menu_overview_once(cx: &mut TestAppContext) {
		let server = ServerId::new("10000000-0000-4000-8000-000000000001").unwrap();
		let (shell, w) = cx.add_window_view(|w, cx| Shell::new(w, cx, ConnectionView::Stopped));

		shell.update(w, |s, _| {
			s.visual_accounts_and_health();

			let mut fixtures = mem::take(&mut s.account_activity);
			let roster = s.accounts.accounts.clone();

			s.connection = ConnectionView::Online { generation: 1, applied: None };

			let profiles = s.account_profile_controller.clone();

			profiles.bind_session(1, server.clone());

			assert!(!s.account_views_visible());

			s.refresh_expanded_activity(false);

			assert!(profiles.next_dispatch(1, &server).now_or_never().is_none());

			for account in roster {
				s.refresh_expanded_activity(true);

				let query = profiles.next_dispatch(1, &server).now_or_never().unwrap();

				assert_eq!(
					query.payload,
					QueryPayload::GetAccountProfile {
						account_id: account.account_id.clone(),
						include_email: false,
					}
				);

				let profile =
					fixtures.remove(&account.account_id).unwrap().snapshot.result.unwrap();

				profiles.route_result(
					1,
					&server,
					&QueryResultEnvelope {
						version: CURRENT_VERSION,
						server_id: server.clone(),
						query_id: query.query_id,
						payload: QueryResultPayload::AccountProfile(profile),
					},
				);

				s.account_profile = profiles.snapshot();

				s.record_account_activity(s.account_profile.clone());
			}

			s.refresh_expanded_activity(true);

			assert_eq!(s.menu_accounts.overview_prepared_for, Some(1));
			assert_eq!(s.account_activity.len(), s.accounts.accounts.len());
			assert_eq!(profiles.snapshot().load, AccountProfileLoadState::Closed);

			for activity in s.account_activity.values_mut() {
				activity.captured_at -= std::time::Duration::from_secs(60);
			}

			s.refresh_expanded_activity(true);

			assert!(profiles.next_dispatch(1, &server).now_or_never().is_none());
		});
	}

	#[gpui::test]
	fn activity_stops_loading_on_failure_and_skips_empty_profiles(cx: &mut TestAppContext) {
		let (shell, visual) =
			cx.add_window_view(|window, cx| Shell::new(window, cx, ConnectionView::Stopped));

		shell.update(visual, |s, _| {
			s.visual_accounts_and_health();

			let account = &s.accounts.accounts[0];
			let id = &account.account_id;
			let snapshot = &mut s.account_activity.get_mut(id).unwrap().snapshot;
			let Some(decodex_protocol::AccountProfileResult::Current(p)) = snapshot.result.as_mut()
			else {
				panic!("expected the fixture's profile")
			};

			p.lifetime_tokens = None;
			p.peak_daily_tokens = None;
			p.current_streak_days = None;
			p.longest_streak_days = None;
			p.longest_task_seconds = None;

			p.daily_usage.clear();

			assert!(super::panel(s, account).is_none());

			for load in [
				AccountProfileLoadState::Loading,
				AccountProfileLoadState::Offline,
				AccountProfileLoadState::Refused,
			] {
				let snapshot = &mut s.account_activity.get_mut(id).unwrap().snapshot;

				snapshot.result = None;
				snapshot.load = load;

				let loading = load == AccountProfileLoadState::Loading;

				assert_eq!(super::panel(s, account).is_some(), loading);
				assert_eq!(
					super::panel_with_metrics(s, account, |_| unreachable!(), |_| None).is_some(),
					loading
				);
			}
		});
	}

	#[gpui::test]
	fn activity_chart_waits_for_the_current_account_revision(cx: &mut TestAppContext) {
		let (shell, visual) =
			cx.add_window_view(|window, cx| Shell::new(window, cx, ConnectionView::Stopped));

		shell.update(visual, |s, cx| {
			s.visual_accounts_and_health();

			s.settings_selected = Destination::Accounts;

			s.show_overlay(crate::shell::WorkspaceOverlay::Settings, cx);

			let id = s.accounts.accounts[0].account_id.clone();

			s.expanded_accounts.insert(id.clone());
			cx.notify();
		});

		for (width, height) in [(1_440., 1_000.), (920., 620.)] {
			visual.update(|w, cx| {
				w.resize(gpui::size(gpui::px(width), gpui::px(height)));
				w.draw(cx).clear(cx);
			});

			let cells = [
				"account-activity-metric-70000000-0000-4000-8000-000000000001-0",
				"account-activity-metric-70000000-0000-4000-8000-000000000001-1",
				"account-activity-metric-70000000-0000-4000-8000-000000000001-2",
				"account-activity-metric-70000000-0000-4000-8000-000000000001-3",
			]
			.map(|selector| visual.debug_bounds(selector).unwrap());

			assert_eq!(cells[0].top(), cells[1].top());
			assert_eq!(cells[2].top(), cells[3].top());
			assert!(cells[0].right() < cells[1].left(), "metric columns have reading space");
			assert!(cells[0].bottom() < cells[2].top(), "metrics must not wrap into each other");
			assert!(
				cells[3].bottom() < visual.debug_bounds("account-activity-chart").unwrap().top()
			);
		}

		assert!(visual.debug_bounds("account-activity-chart").is_some());

		shell.update(visual, |s, cx| {
			s.accounts.accounts[0].account_revision.0 += 1;

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(
			visual.debug_bounds("account-activity-chart").is_none(),
			"old-revision usage must not be rendered for the current account"
		);
		assert!(
			visual.debug_bounds("account-activity-70000000-0000-4000-8000-000000000001").is_some(),
			"retain the loading panel while current activity is unavailable"
		);

		shell.update(visual, |s, cx| {
			s.seed_account_activity();
			cx.notify();
		});
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(
			visual.debug_bounds("account-activity-chart").is_some(),
			"current-revision activity can be shown again"
		);

		let identity = visual.debug_bounds("account-identity-0").unwrap();

		visual.simulate_click(identity.center(), Default::default());
		visual.update(crate::ui_frame::draw_frame);
		shell.read_with(visual, |s, _| assert!(s.expanded_accounts.is_empty()));
		visual.simulate_click(identity.center(), Default::default());
		visual.update(crate::ui_frame::draw_frame);

		assert!(visual.debug_bounds("account-activity-chart").is_some());
	}
}
