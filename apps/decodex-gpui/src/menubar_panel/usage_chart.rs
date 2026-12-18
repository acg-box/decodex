//! Use the same 36 calendar days, bar geometry and blue-gray scale in both menu charts.
use time::{Date, Duration, format_description::well_known::Iso8601};

use crate::{
	shell::{
		agent_surface::{self},
		menubar_panel::{
			Div, InteractiveElement, MenuColors, ParentElement, Role, Stateful,
			StatefulInteractiveElement, Styled,
		},
	},
	ui_motion::HoverHint as _,
};
use decodex_protocol::AccountProfileDailyUsageDto;

const DAYS: usize = 36;
const HEIGHT: f32 = 16.;
const MONTHS: [&str; 12] =
	["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

#[derive(PartialEq)]
pub(super) struct Series {
	first: Date,
	buckets: [u64; DAYS],
}
impl Series {
	pub(super) fn new(records: &[AccountProfileDailyUsageDto]) -> Option<Self> {
		let parse = |r: &AccountProfileDailyUsageDto| {
			Date::parse(r.start_date.as_str(), &Iso8601::DATE).ok()
		};
		let last = parse(records.last()?)?;
		let first = last - Duration::days((DAYS - 1) as i64);
		let mut buckets = [0; DAYS];
		// Profiles usually contain every day. The protocol guarantees ordered unique dates.
		let recent = &records[records.len().saturating_sub(DAYS)..];
		let offset = (parse(recent.first()?)? - first).whole_days();

		if offset == (DAYS - recent.len()) as i64 {
			for (bucket, day) in buckets[DAYS - recent.len()..].iter_mut().zip(recent) {
				*bucket = day.tokens;
			}
		} else {
			for day in recent {
				let index = (parse(day)? - first).whole_days();

				if index >= 0 {
					buckets[index as usize] = day.tokens;
				}
			}
		}

		Some(Self { first, buckets })
	}

	pub(super) fn render(&self, colors: MenuColors, id: &'static str) -> Stateful<Div> {
		let peak = self.buckets.iter().copied().max().unwrap_or(0);
		let total = self.buckets.iter().copied().fold(0_u64, u64::saturating_add);
		let last = self.first + Duration::days((DAYS - 1) as i64);
		let palette = colors.detail_colors();
		let ink = colors.accent();
		let (low, high) = if palette.is_light() { (0.36, 0.86) } else { (0.30, 0.65) };
		let separator = colors.primary.opacity(if palette.is_light() { 0.11 } else { 0.085 });

		gpui::div()
			.id(id)
			.debug_selector(move || id.into())
			.role(Role::Image)
			.aria_label(format!(
				"Daily token usage from {} through {last}, {} tokens total, {} tokens peak",
				self.first,
				agent_surface::grouped_count(total),
				agent_surface::grouped_count(peak)
			))
			.w_full()
			.h(gpui::px(HEIGHT))
			.flex_none()
			.relative()
			.child(
				gpui::div().absolute().bottom_0().left_0().w_full().h(gpui::px(0.5)).bg(separator),
			)
			.child(gpui::div().size_full().flex().items_end().gap(gpui::px(1.5)).children(
				self.buckets.iter().enumerate().map(|(index, &value)| {
					let date = self.first + Duration::days(index as i64);
					let intensity = (value as f32 / peak.max(1) as f32).sqrt();
					let height = if value == 0 { 1. } else { (HEIGHT * intensity).max(2.) };
					let tip = format!(
						"{} {}: {} tokens",
						MONTHS[date.month() as usize - 1],
						date.day(),
						agent_surface::grouped_count(value)
					);

					gpui::div()
						.id(("menu-usage-day", index))
						.flex_1()
						.h(gpui::px(height))
						.rounded(gpui::px(1.5))
						.bg(ink.opacity(low + (high - low) * intensity))
						.hover_hint(tip)
				}),
			))
	}
}

pub(super) fn empty(colors: MenuColors) -> Div {
	gpui::div()
		.debug_selector(|| "menu-overview-usage-empty".into())
		.w_full()
		.h(gpui::px(0.5))
		.mt(gpui::px(2.))
		.flex_none()
		.bg(colors.primary.opacity(0.12))
}

#[cfg(test)]
mod tests {
	use std::time::Duration;

	use crate::{
		client_lifecycle::ConnectionView,
		shell::menubar_panel::{
			MenuBarPanel, Shell,
			usage_chart::{AccountProfileDailyUsageDto, DAYS, MenuColors},
		},
		ui_frame, ui_theme,
	};
	use decodex_protocol::{
		AccountProfileEmailDto, AccountProfileErrorDto, AccountProfileResult, WireText,
	};

	fn seed_usage(s: &mut Shell) {
		for (account, totals) in s.accounts.accounts.iter().zip([[1_000, 4_000], [6_000, 2_000]]) {
			let activity = s.account_activity.get_mut(&account.account_id).unwrap();
			let Some(AccountProfileResult::Current(profile)) = &mut activity.snapshot.result else {
				panic!("current fixture")
			};

			profile.daily_usage = ["2026-11-29", "2026-12-03"]
				.into_iter()
				.zip(totals)
				.map(|(date, tokens)| AccountProfileDailyUsageDto {
					start_date: WireText::new(date).unwrap(),
					tokens,
				})
				.collect();
		}
	}

	fn bars(w: &mut gpui::VisualTestContext, selector: &'static str) -> Vec<(f64, f64, f32)> {
		let bounds = w.debug_bounds(selector).expect("usage chart");

		w.update(|w, _| {
			let scale = w.scale_factor();
			let bounds = bounds.scale(scale);
			let theme = MenuColors::fallback().detail_colors();
			let expected = gpui::Hsla::from(theme.rgb(if theme.is_light() {
				ui_theme::INFO
			} else {
				ui_theme::BLUE
			}));
			let mut bars = w
				.painted_quads()
				.into_iter()
				.filter_map(|quad| {
					let color = quad.background.as_solid()?;
					let center = quad.bounds.center();

					(bounds.contains(&center)
						&& quad.content_mask.bounds.contains(&center)
						&& (color.h - expected.h).abs() < 0.001
						&& (color.s - expected.s).abs() < 0.001
						&& quad.bounds.bottom() <= bounds.bottom())
					.then_some((
						f64::from(quad.bounds.left()),
						f64::from(quad.bounds.size.height) / f64::from(scale),
						color.a,
					))
				})
				.collect::<Vec<_>>();

			bars.sort_by(|a, b| a.0.total_cmp(&b.0));
			bars.dedup_by_key(|b| b.0.to_bits());

			bars
		})
	}

	#[gpui::test]
	fn menu_paints_36_calendar_days_for_the_overview_and_account_and_removes_empty_history(
		cx: &mut gpui::TestAppContext,
	) {
		let (shell, _) = cx.add_window_view(|w, cx| Shell::new(w, cx, ConnectionView::Stopped));
		let (panel, w) = cx.add_window_view(|_, cx| MenuBarPanel::new(shell.downgrade(), cx));
		let (first, second, second_activity) = shell.update(w, |s, cx| {
			s.visual_accounts_and_health();
			s.accounts.accounts.truncate(2);

			s.menu_accounts.visible = true;

			seed_usage(s);

			cx.notify();

			let first = s.accounts.accounts[0].account_id.clone();
			let second = s.accounts.accounts[1].account_id.clone();
			let activity = s.account_activity.remove(&second).unwrap();

			(first, second, activity)
		});

		w.update(ui_frame::draw_current_frame);

		assert!(w.debug_bounds("menu-overview-usage").is_none());

		let compact_header = w.debug_bounds("menu-overview-header").expect("menu header");
		let account_changed = || AccountProfileResult::Unavailable {
			error: AccountProfileErrorDto::AccountChanged,
			email: AccountProfileEmailDto::Redacted,
			plan_type: None,
		};

		shell.update(w, |s, cx| {
			let mut snapshot = second_activity.snapshot.clone();

			snapshot.result = Some(account_changed());

			s.record_account_activity(snapshot);
			cx.notify();
		});

		w.update(ui_frame::draw_current_frame);

		assert!(w.debug_bounds("menu-overview-usage").is_none());

		shell.update(w, |s, cx| {
			s.account_activity.insert(second.clone(), second_activity);
			cx.notify();
		});
		w.update(ui_frame::draw_current_frame);

		assert_eq!(w.debug_bounds("menu-overview-header"), Some(compact_header));
		assert!(w.debug_bounds("menu-overview-usage").is_none());

		panel.update(w, |p, cx| {
			p.did_close();
			p.rows.toggle(&first, cx.background_executor().now());
			p.set_available_height(1_000., cx);
		});
		w.update(ui_frame::draw_current_frame);

		let ready_header = w.debug_bounds("menu-overview-header").expect("menu header");

		assert!(ready_header.size.height > compact_header.size.height);
		assert!(w.debug_bounds("menu-overview-usage").is_some());

		w.executor().advance_clock(Duration::from_millis(400));
		w.update(ui_frame::draw_frame);

		assert_eq!(w.debug_bounds("menu-overview-header"), Some(ready_header));

		verify_usage_updates_and_empty_history(shell, w, account_changed);
	}

	fn verify_usage_updates_and_empty_history(
		shell: gpui::Entity<Shell>,
		w: &mut gpui::VisualTestContext,
		account_changed: impl Fn() -> AccountProfileResult,
	) {
		let overview = bars(w, "menu-overview-usage");
		let account = bars(w, "menu-account-usage");
		let (low, high) = if MenuColors::fallback().detail_colors().is_light() {
			(0.36, 0.86)
		} else {
			(0.30, 0.65)
		};

		for values in [&overview, &account] {
			assert_eq!(values.len(), DAYS);
			assert_eq!(
				values.iter().filter(|v| v.1 == 1. && (v.2 - low).abs() < 0.001).count(),
				34
			);
		}

		// The aggregate peaks on Nov 29 (7,000); the selected account peaks on Dec 3 (4,000).
		assert_eq!(overview[31].1, 16.);
		assert!(overview[35].1 < overview[31].1 && overview[35].2 < overview[31].2);
		assert_eq!((account[31].1, account[35].1), (8., 16.));
		assert!(
			(account[31].2 - (low + high) / 2.).abs() < 0.001
				&& (account[35].2 - high).abs() < 0.001
		);

		let refreshed = shell.update(w, |s, cx| {
			let mut refreshed = Vec::new();

			for row in &mut s.accounts.accounts {
				row.account_revision.0 += 1;

				let mut snapshot = s.account_activity[&row.account_id].snapshot.clone();

				snapshot.selected_revision = Some(row.account_revision);

				let Some(AccountProfileResult::Current(profile)) = &mut snapshot.result else {
					panic!("current fixture");
				};

				profile.account_revision = row.account_revision;

				refreshed.push(snapshot);
			}

			s.refresh_expanded_activity(false);
			cx.notify();

			refreshed
		});

		w.update(ui_frame::draw_current_frame);

		assert_eq!(bars(w, "menu-overview-usage"), overview);
		assert_eq!(bars(w, "menu-account-usage"), account);

		let mut unavailable = refreshed[1].clone();

		unavailable.result = Some(account_changed());

		shell.update(w, |s, cx| {
			s.record_account_activity(unavailable);
			s.record_account_activity(refreshed[0].clone());
			cx.notify();
		});
		w.update(ui_frame::draw_current_frame);

		assert_eq!(bars(w, "menu-overview-usage"), overview);
		assert_eq!(bars(w, "menu-account-usage"), account);

		shell.update(w, |s, cx| {
			s.record_account_activity(refreshed[1].clone());

			for activity in s.account_activity.values_mut() {
				if let Some(AccountProfileResult::Current(profile)) = &mut activity.snapshot.result
				{
					profile.daily_usage.clear();

					activity.captured_at += Duration::from_secs(1);
				}
			}

			cx.notify();
		});

		w.update(ui_frame::draw_current_frame);
		w.executor().advance_clock(Duration::from_millis(400));
		w.update(ui_frame::draw_frame);

		assert!(w.debug_bounds("menu-overview-usage").is_none());
		assert!(w.debug_bounds("menu-account-usage").is_none());
	}
}
