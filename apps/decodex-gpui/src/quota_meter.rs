//! One value drives the quota percentage and bar during a confirmed reset.
use std::{
	sync::Arc,
	time::{Duration, Instant},
};

use gpui::{
	AnyElement, App, FontFeatures, IntoElement, RenderOnce, Window,
	prelude::{InteractiveElement as _, ParentElement as _, Styled as _},
};
#[cfg(not(target_os = "macos"))] use libc::{c_char, time_t, tm};
#[cfg(target_os = "macos")]
use objc2_foundation::{NSDate, NSDateFormatter, NSLocale, NSString, NSTimeZone};
#[cfg(not(target_os = "macos"))] use std::{ffi::CStr, mem::MaybeUninit};

use crate::{
	shell::{WB_TEXT_FAINT, agent_surface::usage_estimates::currency},
	ui_motion,
	ui_theme::{self, ERROR, FONT_FAMILY, SUCCESS, WARNING},
};
use decodex_protocol::{
	AccountCreditsDto, AccountQuotaStateDto, AccountQuotaWindowDto, EntityRevision,
};

pub(super) const FILL_DURATION: Duration = Duration::from_millis(850);

pub(super) fn credit_summary(
	credits: Option<&AccountCreditsDto>,
	color: gpui::Rgba,
) -> Option<impl IntoElement> {
	let (balance, equivalent) = credit_labels(credits)?;
	let row = |label, value| {
		gpui::div().flex().justify_between().gap(gpui::px(4.)).child(label).child(value)
	};

	Some(
		gpui::div()
			.debug_selector(|| "account-credit-balance".into())
			.flex()
			.flex_col()
			.text_size(gpui::px(11.))
			.line_height(gpui::px(14.))
			.text_color(color)
			.child(row("Credits", balance))
			.child(
				row("GPT-6.2 Sol Standard equivalent", equivalent)
					.debug_selector(|| "account-credit-equivalent".into()),
			),
	)
}

fn credit_labels(credits: Option<&AccountCreditsDto>) -> Option<(String, String)> {
	let credits = credits?;
	let magnitude = u64::try_from(credits.balance_micros?).ok()?;
	let (amount, usd_micros) = if let Some(decimal) = credits.balance_decimal.as_deref() {
		if decimal.starts_with('-') {
			return None;
		}

		// The precise amount is between this many credit micros and the next whole micro.
		(decimal.to_owned(), (magnitude + 1).div_ceil(25))
	} else {
		if magnitude == 0 {
			return None;
		}

		let whole = magnitude / 1_000_000;
		let fractional = magnitude % 1_000_000;
		let amount = if fractional == 0 {
			whole.to_string()
		} else {
			let fractional = format!("{fractional:06}");

			format!("{whole}.{}", fractional.trim_end_matches('0'))
		};

		(amount, magnitude.div_ceil(25))
	};

	// OpenAI's published Standard Codex rates for GPT-6.2 Sol pair 50 credits
	// with $2 per million input tokens. Cached input and output use the same
	// $0.04 per credit ratio. Use it as a usage equivalent, like model cost.
	// https://learn.chatgpt.com/docs/pricing#token-rates
	let usd = currency(usd_micros);
	let equivalent = if usd.starts_with('<') { usd } else { format!("≈ {usd}") };

	Some((amount, equivalent))
}

#[derive(Clone)]
pub(super) struct ResetFill {
	pub(super) revision: EntityRevision,
	pub(super) initial: [AccountQuotaWindowDto; 2],
	pub(super) started: Instant,
	pub(super) confirmed_at_micros: i64,
}
impl ResetFill {
	pub(super) fn remaining(
		&self,
		quota: AccountQuotaWindowDto,
		now: Instant,
		reduced: bool,
	) -> Option<f32> {
		if quota.result == AccountQuotaStateDto::NotApplicable {
			return None;
		}

		let initial =
			self.initial.iter().find(|window| window.duration_minutes == quota.duration_minutes)?;
		let from = remaining(*initial)?;
		let elapsed = now.saturating_duration_since(self.started);

		if (reduced || elapsed >= FILL_DURATION)
			&& quota.observed_at_unix_micros.is_some_and(|at| at > self.confirmed_at_micros)
		{
			return None;
		}

		Some(if reduced { 100.0 } else { fill_value(from, elapsed) })
	}
}

#[derive(Clone)]
pub(super) struct MenuMeterStyle {
	pub(super) reset_date: Option<gpui::SharedString>,
	pub(super) reset_width: gpui::Pixels,
	pub(super) secondary: gpui::Rgba,
	pub(super) track: gpui::Rgba,
	pub(super) healthy: gpui::Rgba,
	pub(super) warning: gpui::Rgba,
	pub(super) critical: gpui::Rgba,
}

#[derive(IntoElement)]
pub(super) struct QuotaMeter {
	menu: Option<MenuMeterStyle>,
	pub(super) label: &'static str,
	pub(super) quota: AccountQuotaWindowDto,
	pub(super) fill: Option<ResetFill>,
}
impl RenderOnce for QuotaMeter {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let now = Instant::now();
		#[cfg(any(test, target_os = "macos"))]
		if self.menu.is_some()
			&& let Some(fill) = &self.fill
			&& let Some(left) =
				FILL_DURATION.checked_sub(now.saturating_duration_since(fill.started))
		{
			ui_motion::begin_interaction_for(left);
		}
		let reduced = ui_motion::reduced();
		let animated = self.fill.as_ref().and_then(|fill| fill.remaining(self.quota, now, reduced));
		let observed = animated.or_else(|| remaining(self.quota));
		let value = observed.unwrap_or(0.0).clamp(0.0, 100.0);

		if !reduced
			&& animated.is_some()
			&& self
				.fill
				.as_ref()
				.is_some_and(|fill| now.saturating_duration_since(fill.started) < FILL_DURATION)
		{
			ui_motion::request_frame(window, cx);
		}

		#[cfg(any(test, target_os = "macos"))]
		if let Some(menu) = self.menu {
			let visible = observed.map(|remaining| {
				// Reset fills already have their own confirmed time course.
				super::menubar_panel::menu_value(
					self.label,
					remaining,
					Duration::from_millis(460),
					animated.is_some(),
					window,
					cx,
				)
			});
			return menu_row(self.label, visible, menu).into_any_element();
		}
		let color = if observed.is_some() { quota_color(value) } else { WB_TEXT_FAINT };

		gpui::div()
			.w_full()
			.min_w_0()
			.flex()
			.items_center()
			.gap(gpui::px(8.))
			.font_family(FONT_FAMILY)
			.text_size(gpui::px(ui_theme::SETTINGS_HELP_SIZE))
			.line_height(gpui::px(14.))
			.text_color(ui_theme::rgb(ui_theme::TEXT_MUTED))
			.child(gpui::div().w(gpui::px(18.)).flex_none().child(self.label))
			.child(
				gpui::div()
					.h(gpui::px(3.))
					.flex_1()
					.min_w_0()
					.rounded_full()
					.bg(ui_theme::rgba(0xffffff0c))
					.opacity(if observed.is_some() { 1. } else { 0. })
					.child(
						gpui::div()
							.h_full()
							.w(gpui::relative(value / 100.))
							.rounded_full()
							.bg(ui_theme::rgb(color)),
					),
			)
			.child(
				gpui::div()
					.w(gpui::px(34.))
					.flex_none()
					.text_right()
					.text_color(ui_theme::rgb(color))
					.child(observed.map(|_| format!("{value:.0}%")).unwrap_or_else(|| "—".into())),
			)
			.child(
				gpui::div()
					.w(gpui::px(132.))
					.flex_none()
					.text_right()
					.text_ellipsis()
					.debug_selector(move || format!("quota-reset-{}", self.label))
					.font_features(FontFeatures(Arc::new(vec![("tnum".into(), 1)])))
					.child(match self.quota.result {
						AccountQuotaStateDto::Current { resets_at_unix_micros, .. } =>
							reset_time(resets_at_unix_micros).unwrap_or_else(|| "—".into()),
						AccountQuotaStateDto::NotApplicable => "N/A".into(),
						_ => "—".into(),
					}),
			)
			.into_any_element()
	}
}

pub(super) fn meter(
	label: &'static str,
	quota: AccountQuotaWindowDto,
	fill: Option<ResetFill>,
) -> AnyElement {
	QuotaMeter { label, quota, fill, menu: None }.into_any_element()
}

pub(super) fn menu_meter(
	label: &'static str,
	quota: AccountQuotaWindowDto,
	fill: Option<ResetFill>,
	style: MenuMeterStyle,
) -> AnyElement {
	QuotaMeter { label, quota, fill, menu: Some(style) }.into_any_element()
}

fn menu_row(label: &'static str, observed: Option<f32>, style: MenuMeterStyle) -> gpui::Div {
	let value = observed.unwrap_or_default().clamp(0., 100.);
	let color = match observed.map(quota_tone) {
		Some("healthy") => style.healthy,
		Some("warning") => style.warning,
		Some("critical") => style.critical,
		_ => style.secondary,
	};
	gpui::div()
		.w_full()
		.h(gpui::px(15.))
		.flex()
		.items_center()
		.gap(gpui::px(4.))
		.font_family(FONT_FAMILY)
		.text_size(gpui::px(10.4))
		.line_height(gpui::px(13.))
		.text_color(style.secondary)
		.font_features(ui_theme::tabular_figures())
		.child(gpui::div().w(gpui::px(17.)).flex_none().child(label))
		.child(
			gpui::div().h(gpui::px(5.)).flex_1().min_w_0().rounded_full().bg(style.track).child(
				gpui::div()
					.debug_selector(move || format!("menu-quota-{label}-fill"))
					.w(gpui::relative(value / 100.))
					.h_full()
					.rounded_full()
					.bg(color.opacity(0.84)),
			),
		)
		.child(
			gpui::div()
				.w(gpui::px(31.))
				.flex_none()
				.text_right()
				.font_weight(gpui::FontWeight::MEDIUM)
				.text_color(color)
				.child(if observed.is_some() { format!("{value:.0}%") } else { "—".into() }),
		)
		.children(style.reset_date.map(|date| {
			gpui::div()
				.w(style.reset_width)
				.flex_none()
				.whitespace_nowrap()
				.text_right()
				.child(date)
		}))
}

#[cfg(target_os = "macos")]
pub(super) fn local_date_time(seconds: i64) -> Option<String> {
	format_local_date_time(seconds, &NSLocale::autoupdatingCurrentLocale(), None)
}

#[cfg(target_os = "macos")]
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

#[cfg(not(target_os = "macos"))]
pub(super) fn local_date_time(seconds: i64) -> Option<String> {
	let seconds: time_t = seconds;
	let mut local = MaybeUninit::<tm>::uninit();
	let mut output = [0 as c_char; 64];

	// libc applies the host time zone, including the offset at the reset date.
	unsafe {
		if libc::localtime_r(&seconds, local.as_mut_ptr()).is_null() {
			return None;
		}
		if libc::strftime(
			output.as_mut_ptr(),
			output.len(),
			c"%b %d %H:%M".as_ptr(),
			local.as_ptr(),
		) == 0
		{
			return None;
		}

		Some(CStr::from_ptr(output.as_ptr()).to_string_lossy().into_owned())
	}
}

fn fill_value(from: f32, elapsed: Duration) -> f32 {
	let progress = (elapsed.as_secs_f32() / FILL_DURATION.as_secs_f32()).clamp(0.0, 1.0);
	let eased = 1.0 - (1.0 - progress).powi(3);

	from + (100.0 - from) * eased
}

fn remaining(quota: AccountQuotaWindowDto) -> Option<f32> {
	match quota.result {
		AccountQuotaStateDto::Current { used_percent, .. } => Some(100.0 - f32::from(used_percent)),
		_ => None,
	}
}

// Keep the framework-specific colors here; the shared fixture checks the quota bands.
fn quota_color(remaining: f32) -> u32 {
	match quota_tone(remaining) {
		"critical" => ERROR,
		"warning" => WARNING,
		_ => SUCCESS,
	}
}

fn quota_tone(remaining: f32) -> &'static str {
	if remaining > 50. {
		"healthy"
	} else if remaining > 20. {
		"warning"
	} else {
		"critical"
	}
}

/// Match the native menu's local calendar date and 24-hour reset time.
fn reset_time(micros: i64) -> Option<String> {
	local_date_time(micros / 1_000_000)
}

#[cfg(test)]
mod tests {
	use std::time::{Duration, Instant};

	use crate::shell::quota_meter::{self, FILL_DURATION, ResetFill};
	use decodex_protocol::{
		AccountCreditsDto, AccountQuotaStateDto, AccountQuotaWindowDto, EntityRevision,
	};

	#[test]
	fn credit_labels_preserve_amount_and_estimate_only_positive_finite_balances() {
		let credits =
			|balance_micros, balance_decimal: Option<&str>, unlimited| AccountCreditsDto {
				has_credits: true,
				unlimited,
				balance_micros,
				balance_decimal: balance_decimal.map(str::to_owned),
			};

		for input in [
			None,
			Some(credits(None, None, false)),
			Some(credits(None, None, true)),
			Some(credits(Some(0), None, false)),
			Some(credits(Some(-1_250_000), None, false)),
			Some(credits(Some(-42_123_456), Some("-42.12345678"), false)),
			Some(credits(Some(0), Some("-0.00000001"), false)),
		] {
			assert_eq!(quota_meter::credit_labels(input.as_ref()), None);
		}

		for (credits, amount, equivalent) in [
			(credits(Some(12_500_000), None, false), "12.5", "≈ $0.50"),
			(credits(Some(50_123_456), None, true), "50.123456", "≈ $2.00"),
			(credits(Some(1), None, false), "0.000001", "< $0.01"),
			(credits(Some(42_123_456), Some("42.12345678"), false), "42.12345678", "≈ $1.68"),
			(credits(Some(0), Some("0.00000001"), false), "0.00000001", "< $0.01"),
			(credits(Some(249_975), Some("0.24997501"), false), "0.24997501", "≈ $0.01"),
		] {
			assert_eq!(
				quota_meter::credit_labels(Some(&credits)),
				Some((amount.into(), equivalent.into()))
			);
		}
	}

	#[test]
	fn quota_bands_match_the_menu_bar_contract() {
		let cases: serde_json::Value = serde_json::from_str(include_str!(
			"../../../tests/fixtures/account-quota-presentation.json"
		))
		.unwrap();

		for case in cases.as_array().unwrap() {
			assert_eq!(
				quota_meter::quota_tone(case["remaining"].as_f64().unwrap() as f32),
				case["tone"].as_str().unwrap()
			);
		}
	}

	fn quota(used: u8, observed: i64) -> AccountQuotaWindowDto {
		AccountQuotaWindowDto {
			duration_minutes: 300,
			observed_at_unix_micros: Some(observed),
			result: AccountQuotaStateDto::Current {
				used_percent: used,
				resets_at_unix_micros: i64::MAX,
			},
		}
	}
	#[test]
	fn percentage_and_bar_value_fill_smoothly_without_overshoot() {
		for start in [0., 36., 72., 100.] {
			assert_eq!(quota_meter::fill_value(start, Duration::ZERO), start);

			let samples: Vec<_> = (0..=100)
				.map(|step| quota_meter::fill_value(start, Duration::from_millis(step * 10)))
				.collect();

			assert!(samples.windows(2).all(|pair| pair[0] <= pair[1]));
			assert!(samples.iter().all(|value| *value >= start && *value <= 100.));
			assert_eq!(quota_meter::fill_value(start, FILL_DURATION), 100.);
		}
	}
	#[gpui::test]
	fn menu_usage_changes_start_at_the_visible_percentage_and_take_460ms(
		cx: &mut gpui::TestAppContext,
	) {
		use crate::ui_frame::{draw_current_frame, draw_frame};
		use gpui::{prelude::*, px};
		struct Usage(u8);
		impl gpui::Render for Usage {
			fn render(
				&mut self,
				_: &mut gpui::Window,
				_: &mut gpui::Context<Self>,
			) -> impl IntoElement {
				let ink = crate::ui_theme::rgb(0xffffff);
				gpui::div().w(px(185.)).child(quota_meter::menu_meter(
					"5h",
					quota(self.0, 1),
					None,
					quota_meter::MenuMeterStyle {
						reset_date: None,
						reset_width: px(0.),
						secondary: ink,
						track: ink.opacity(0.2),
						healthy: ink,
						critical: ink,
						warning: ink,
					},
				))
			}
		}
		let (meter, w) = cx.add_window_view(|_, _| Usage(0));
		w.update(draw_current_frame);
		let width = |w: &mut gpui::VisualTestContext| {
			w.debug_bounds("menu-quota-5h-fill").unwrap().size.width
		};
		let full = width(w);
		meter.update(w, |m, cx| {
			m.0 = 80;
			cx.notify();
		});
		w.update(draw_current_frame);
		assert_eq!(width(w), full);
		w.executor().advance_clock(Duration::from_millis(230));
		w.update(draw_frame);
		let half = width(w);
		let final_width = full * 0.2;
		assert!(half > final_width && half < full);
		meter.update(w, |m, cx| {
			m.0 = 0;
			cx.notify();
		});
		w.update(draw_current_frame);
		assert_eq!(width(w), half);
		w.executor().advance_clock(Duration::from_millis(470));
		w.update(draw_frame);
		assert_eq!(width(w), full);
	}

	#[test]
	fn stale_observations_do_not_snap_back_and_fresh_usage_takes_over_after_animation() {
		let started = Instant::now();
		let fill = ResetFill {
			revision: EntityRevision(1),
			initial: [quota(64, 1), quota(28, 1)],
			started,
			confirmed_at_micros: 10,
		};

		assert_eq!(fill.remaining(quota(0, 11), started, false), Some(36.));
		assert_eq!(fill.remaining(quota(64, 1), started + FILL_DURATION, false), Some(100.));
		assert_eq!(fill.remaining(quota(1, 11), started + FILL_DURATION, false), None);
		assert_eq!(quota_meter::remaining(quota(1, 11)), Some(99.));
		assert_eq!(fill.remaining(quota(64, 1), started, true), Some(100.));
		assert_eq!(fill.remaining(quota(1, 11), started, true), None);

		let not_applicable =
			AccountQuotaWindowDto { result: AccountQuotaStateDto::NotApplicable, ..quota(64, 1) };

		assert_eq!(fill.remaining(not_applicable, started, false), None);
	}
}

#[cfg(all(test, target_os = "macos"))]
mod hour_cycle_tests {
	use super::*;

	#[test]
	fn reset_dates_respect_twelve_and_twenty_four_hour_locales() {
		let zone = NSTimeZone::timeZoneForSecondsFromGMT(0);
		let twelve = NSLocale::localeWithLocaleIdentifier(&NSString::from_str("en_US@hours=h12"));
		let twenty_four =
			NSLocale::localeWithLocaleIdentifier(&NSString::from_str("en_GB@hours=h23"));
		let twelve = format_local_date_time(1_704_121_440, &twelve, Some(&zone)).unwrap();
		let twenty_four = format_local_date_time(1_704_121_440, &twenty_four, Some(&zone)).unwrap();
		assert!(twelve.contains("3:04") && twelve.contains("PM"), "{twelve}");
		assert!(twenty_four.contains("15:04") && !twenty_four.contains("PM"), "{twenty_four}");
	}

	#[test]
	fn single_digit_days_use_a_digit_width_space_without_changing_locale_text() {
		let zone = NSTimeZone::timeZoneForSecondsFromGMT(0);
		for identifier in ["en_US@hours=h12", "en_GB@hours=h23", "pt_BR"] {
			let locale = NSLocale::localeWithLocaleIdentifier(&NSString::from_str(identifier));
			let single = format_local_date_time(1_793_804_640, &locale, Some(&zone)).unwrap();
			let double = format_local_date_time(1_794_323_040, &locale, Some(&zone)).unwrap();
			assert!(single.contains("\u{2007}4"), "{single}");
			assert!(!double.contains('\u{2007}'), "{double}");
			assert_eq!(single.chars().count(), double.chars().count(), "{single} / {double}");
			if identifier == "pt_BR" {
				assert!(single.contains(" de "), "quoted Portuguese date text must remain literal");
			}
		}
	}
}
