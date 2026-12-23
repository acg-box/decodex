//! One value drives the quota percentage and bar during a confirmed reset.
use std::time::{Duration, Instant};
#[cfg(not(target_os = "macos"))] use std::{ffi::CStr, mem::MaybeUninit};

use gpui::{
	AnyElement, App, FontWeight, IntoElement, Pixels, RenderOnce, Rgba, Role, SharedString, Window,
	prelude::{
		InteractiveElement as _, ParentElement as _, StatefulInteractiveElement as _, Styled as _,
	},
};
#[cfg(not(target_os = "macos"))] use libc::{c_char, time_t, tm};
#[cfg(target_os = "macos")]
use objc2_foundation::{NSDate, NSDateFormatter, NSLocale, NSString, NSTimeZone};

use crate::{
	shell::{agent_surface, agent_surface::usage_estimates},
	ui_motion::{self, HoverHint as _},
	ui_theme::{self, ColorScheme, ERROR, SETTINGS_HELP_SIZE, TEXT_MUTED, WARNING, typography},
};
use decodex_protocol::{
	AccountCreditsDto, AccountQuotaStateDto, AccountQuotaWindowDto, EntityRevision,
};

pub(super) const FILL_DURATION: Duration = Duration::from_millis(850);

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
	pub(super) reset_date: Option<SharedString>,
	pub(super) reset_width: Pixels,
	pub(super) secondary: Rgba,
	pub(super) track: Rgba,
	pub(super) healthy: Rgba,
	pub(super) warning: Rgba,
	pub(super) critical: Rgba,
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

		if !reduced
			&& animated.is_some()
			&& self
				.fill
				.as_ref()
				.is_some_and(|fill| now.saturating_duration_since(fill.started) < FILL_DURATION)
		{
			ui_motion::request_frame(window, cx);
		}

		let style = self.menu.clone().unwrap_or_else(|| MenuMeterStyle {
			reset_date: Some(
				match self.quota.result {
					AccountQuotaStateDto::Current { resets_at_unix_micros, .. } =>
						local_date_time(resets_at_unix_micros / 1_000_000),
					_ => None,
				}
				.unwrap_or_else(|| "—".into())
				.into(),
			),
			reset_width: typography::text_size(132.),
			secondary: ui_theme::rgb(TEXT_MUTED),
			track: ui_theme::rgb(TEXT_MUTED).opacity(0.18),
			healthy: ColorScheme::current().usage_chart_ink(),
			warning: ui_theme::rgb(WARNING),
			critical: ui_theme::rgb(ERROR),
		});
		let compact = self.menu.is_some();
		#[cfg(any(test, target_os = "macos"))]
		let observed = if compact {
			observed.map(|remaining| {
				// Reset fills already have their own confirmed time course.
				super::menubar_panel::menu_value(
					self.label,
					remaining,
					Duration::from_millis(460),
					animated.is_some(),
					window,
					cx,
				)
			})
		} else {
			observed
		};

		quota_row(self.label, observed, style, compact)
	}
}

pub(super) fn credit_summary(
	credits: Option<&AccountCreditsDto>,
	color: Rgba,
) -> Option<impl IntoElement> {
	let amount = credit_label(credits)?;

	Some(
		gpui::div()
			.debug_selector(|| "account-credit-balance".into())
			.flex()
			.justify_between()
			.gap(gpui::px(4.))
			.text_size(typography::text_size(11.))
			.line_height(typography::text_size(14.))
			.text_color(color)
			.child("Credits")
			.child(
				gpui::div()
					.debug_selector(|| "account-credit-amount".into())
					.whitespace_nowrap()
					.child(amount),
			),
	)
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

#[cfg(target_os = "macos")]
pub(super) fn local_date_time(seconds: i64) -> Option<String> {
	format_local_date_time(seconds, &NSLocale::autoupdatingCurrentLocale(), None)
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

fn credit_label(credits: Option<&AccountCreditsDto>) -> Option<String> {
	let credits = credits?;
	let magnitude = u64::try_from(credits.balance_micros?).ok()?;
	let decimal = credits.balance_decimal.as_deref();

	if decimal.is_some_and(|value| value.starts_with('-')) || (magnitude == 0 && decimal.is_none())
	{
		return None;
	}

	let count = (magnitude + 500_000) / 1_000_000;
	let amount = if count == 0 { "< 1".into() } else { agent_surface::grouped_count(count) };
	// Published Standard Codex rates imply an approximate usage value of $0.04 per credit.
	// A positive sub-micro remainder takes the USD value up to the next USD micro when needed.
	// https://learn.chatgpt.com/docs/pricing#token-rates
	let usd = usage_estimates::currency((magnitude + u64::from(decimal.is_some())).div_ceil(25));
	let equivalent = if usd.starts_with('<') { usd } else { format!("≈ {usd}") };

	Some(format!("{amount} ({equivalent})"))
}

fn quota_row(
	label: &'static str,
	observed: Option<f32>,
	style: MenuMeterStyle,
	compact: bool,
) -> impl IntoElement {
	let value = observed.unwrap_or_default().clamp(0., 100.);
	let percentage = if observed.is_some() { format!("{value:.0}%") } else { "—".into() };
	let period = match label {
		"7d" => "7-day",
		"5h" => "5-hour",
		_ => label,
	};
	let mut hint = if observed.is_some() {
		format!("{percentage} of the {period} quota remains.")
	} else {
		format!("The {period} quota is unavailable.")
	};

	if let Some(date) = &style.reset_date
		&& date.as_ref() != "—"
	{
		hint.push_str(&format!(" It resets on {date}."));
	}

	let color = match observed.map(quota_tone) {
		Some("healthy") => style.healthy,
		Some("warning") => style.warning,
		Some("critical") => style.critical,
		_ => style.secondary,
	};

	gpui::div()
		.id(SharedString::from(format!("quota-meter-{label}")))
		.role(Role::Meter)
		.aria_label(format!("Remaining {period} quota"))
		.aria_value(hint.clone())
		.status_hint(hint)
		.w_full()
		.h(typography::control_height(if compact { 15. } else { 18. }))
		.flex()
		.items_center()
		.whitespace_nowrap()
		.gap(gpui::px(if compact { 4. } else { 8. }))
		.font_family(typography::text_family())
		.text_size(typography::text_size(if compact { 10.4 } else { SETTINGS_HELP_SIZE }))
		.line_height(typography::text_size(13.))
		.text_color(style.secondary)
		.font_features(ui_theme::tabular_figures())
		.child(gpui::div().w(typography::text_size(17.)).flex_none().child(label))
		.child(
			gpui::div().h(gpui::px(5.)).flex_1().min_w_0().rounded_full().bg(style.track).child(
				gpui::div()
					.debug_selector(move || {
						if compact {
							format!("menu-quota-{label}-fill")
						} else {
							format!("quota-{label}-fill")
						}
					})
					.w(gpui::relative(value / 100.))
					.h_full()
					.rounded_full()
					.bg(color.opacity(0.84)),
			),
		)
		.child(
			gpui::div()
				.w(typography::text_size(31.))
				.flex_none()
				.text_right()
				.font_weight(FontWeight::MEDIUM)
				.text_color(color)
				.child(percentage),
		)
		.children(style.reset_date.map(|date| {
			gpui::div()
				.w(style.reset_width)
				.max_w(gpui::relative(0.55))
				.flex_none()
				.truncate()
				.text_right()
				.debug_selector(move || {
					if compact {
						format!("menu-quota-reset-{label}")
					} else {
						format!("quota-reset-{label}")
					}
				})
				.child(date)
		}))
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

fn quota_tone(remaining: f32) -> &'static str {
	if remaining > 50. {
		"healthy"
	} else if remaining > 20. {
		"warning"
	} else {
		"critical"
	}
}

#[cfg(test)]
mod tests {
	#[cfg(target_os = "macos")]
	mod hour_cycle_tests {

		#[cfg(target_os = "macos")]
		use crate::shell::quota_meter::{self, NSLocale, NSString, NSTimeZone};

		#[test]
		fn reset_dates_respect_twelve_and_twenty_four_hour_locales() {
			let zone = NSTimeZone::timeZoneForSecondsFromGMT(0);
			let twelve =
				NSLocale::localeWithLocaleIdentifier(&NSString::from_str("en_US@hours=h12"));
			let twenty_four =
				NSLocale::localeWithLocaleIdentifier(&NSString::from_str("en_GB@hours=h23"));
			let twelve =
				quota_meter::format_local_date_time(1_704_121_440, &twelve, Some(&zone)).unwrap();
			let twenty_four =
				quota_meter::format_local_date_time(1_704_121_440, &twenty_four, Some(&zone))
					.unwrap();

			assert!(twelve.contains("3:04") && twelve.contains("PM"), "{twelve}");
			assert!(twenty_four.contains("15:04") && !twenty_four.contains("PM"), "{twenty_four}");
		}

		#[test]
		fn single_digit_days_use_a_digit_width_space_without_changing_locale_text() {
			let zone = NSTimeZone::timeZoneForSecondsFromGMT(0);

			for identifier in ["en_US@hours=h12", "en_GB@hours=h23", "pt_BR"] {
				let locale = NSLocale::localeWithLocaleIdentifier(&NSString::from_str(identifier));
				let single =
					quota_meter::format_local_date_time(1_793_804_640, &locale, Some(&zone))
						.unwrap();
				let double =
					quota_meter::format_local_date_time(1_794_323_040, &locale, Some(&zone))
						.unwrap();

				assert!(single.contains("\u{2007}4"), "{single}");
				assert!(!double.contains('\u{2007}'), "{double}");
				assert_eq!(single.chars().count(), double.chars().count(), "{single} / {double}");

				if identifier == "pt_BR" {
					assert!(
						single.contains(" de "),
						"quoted Portuguese date text must remain literal"
					);
				}
			}
		}
	}

	use std::time::{Duration, Instant};

	use gpui::prelude::{IntoElement, ParentElement as _, Styled as _};

	use crate::{
		shell::quota_meter::{self, FILL_DURATION, ResetFill},
		ui_frame::{self},
		ui_theme,
	};
	use decodex_protocol::{
		AccountCreditsDto, AccountQuotaStateDto, AccountQuotaWindowDto, EntityRevision,
	};

	#[test]
	fn credit_label_rounds_the_count_and_estimates_usd_from_the_full_positive_balance() {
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
			assert_eq!(quota_meter::credit_label(input.as_ref()), None);
		}
		for (credits, label) in [
			(credits(Some(12_500_000), None, false), "13 (≈ $0.50)"),
			(credits(Some(50_123_456), None, true), "50 (≈ $2.00)"),
			(credits(Some(1), None, false), "< 1 (< $0.01)"),
			(credits(Some(1_234_123_456), Some("1234.12345678"), false), "1,234 (≈ $49.36)"),
			(credits(Some(0), Some("0.00000001"), false), "< 1 (< $0.01)"),
			(credits(Some(249_975), Some("0.24997501"), false), "< 1 (≈ $0.01)"),
		] {
			assert_eq!(quota_meter::credit_label(Some(&credits)).as_deref(), Some(label));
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
		struct Usage(u8);

		impl gpui::Render for Usage {
			fn render(
				&mut self,
				_: &mut gpui::Window,
				_: &mut gpui::Context<Self>,
			) -> impl IntoElement {
				let ink = ui_theme::rgb(0xffffff);

				gpui::div().w(gpui::px(185.)).child(quota_meter::menu_meter(
					"5h",
					quota(self.0, 1),
					None,
					quota_meter::MenuMeterStyle {
						reset_date: None,
						reset_width: gpui::px(0.),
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

		w.update(ui_frame::draw_current_frame);

		let width = |w: &mut gpui::VisualTestContext| {
			w.debug_bounds("menu-quota-5h-fill").unwrap().size.width
		};
		let full = width(w);

		meter.update(w, |m, cx| {
			m.0 = 80;

			cx.notify();
		});

		w.update(ui_frame::draw_current_frame);

		assert_eq!(width(w), full);

		w.executor().advance_clock(Duration::from_millis(230));
		w.update(ui_frame::draw_frame);

		let half = width(w);
		let final_width = full * 0.2;

		assert!(half > final_width && half < full);

		meter.update(w, |m, cx| {
			m.0 = 0;

			cx.notify();
		});

		w.update(ui_frame::draw_current_frame);

		assert_eq!(width(w), half);

		w.executor().advance_clock(Duration::from_millis(470));
		w.update(ui_frame::draw_frame);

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
