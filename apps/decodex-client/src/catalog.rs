//! Shared geometry for the native conversation, archive and schedule catalogs.
use nsh_core::prelude::{
	self, AccessibilityRole, AccessibilityState, Accessible as _, Bounds, Element as _,
	FluentBuilder as _, FontWeight, Interactive as _, IntoElement, ParentElement as _, Points,
	Signal, Styled as _, Text, View,
};
#[cfg(test)] use time::Duration;
use time::{OffsetDateTime, UtcOffset};

use crate::settings::{self};

pub(crate) fn frame(wide: Signal<bool>) -> View {
	prelude::view()
		.size_full()
		.min_h_0()
		.min_w_0()
		.overflow_hidden()
		.p(prelude::px(16.))
		.gap(prelude::px(12.))
		.on_layout(move |b: &Bounds<Points>| wide.set(b.size.width.0 >= 760.))
}

pub(crate) fn panes(list: Option<View>, detail: Option<View>) -> View {
	let split = list.is_some() && detail.is_some();
	let pane = || prelude::view().h_full().min_w_0().min_h_0();

	prelude::view()
		.w_full()
		.flex_1()
		.min_h_0()
		.min_w_0()
		.flex_row()
		.overflow_hidden()
		.when_some(list, |v, list| {
			let container =
				if split { pane().flex_none().w(prelude::relative(0.36)) } else { pane().flex_1() };

			v.child(container.child(list))
		})
		.when_some(detail, |v, detail| {
			v.child(
				pane()
					.flex_1()
					.when(split, |p| {
						p.ml(prelude::px(12.))
							.border_l(prelude::px(1.))
							.border_color(prelude::rgb(settings::muted()).alpha(0.12))
							.pl(prelude::px(12.))
					})
					.child(detail),
			)
		})
}

pub(crate) fn section(title: impl Into<String>) -> Text {
	prelude::text(title.into())
		.text_size(prelude::px(10.5))
		.line_height(prelude::px(16.))
		.font_weight(FontWeight::MEDIUM)
		.text_color(|| prelude::rgb(settings::muted()))
		.px(prelude::px(8.))
		.py(prelude::px(4.))
		.number_of_lines(1)
}

pub(crate) fn heading(icon: impl IntoElement, title: &'static str) -> View {
	prelude::view()
		.flex_none()
		.flex_row()
		.items_center()
		.min_h(|| prelude::px(settings::control_size(24.)))
		.gap(prelude::px(8.))
		.child(icon)
		.child(
			prelude::text(title)
				.text_size(prelude::px(12.5))
				.font_weight(FontWeight::MEDIUM)
				.text_color(|| prelude::rgb(settings::ink())),
		)
}

pub(crate) fn article(wide: bool, title: impl Into<String>) -> Text {
	prelude::text(title.into())
		.text_size(prelude::px(14.5))
		.line_height(prelude::px(22.))
		.font_weight(FontWeight::SEMIBOLD)
		.text_color(|| prelude::rgb(settings::ink()))
		.pt(prelude::px(8.))
		.pb(prelude::px(4.))
		.selectable(true)
		.when(wide, |v| v.pl(prelude::px(8.)).pr(prelude::px(28.)))
}

pub(crate) fn row(label: impl Into<String>, selected: bool, action: impl Fn() + 'static) -> View {
	prelude::view()
		.role(AccessibilityRole::Button)
		.focusable(true)
		.cursor_pointer()
		.label(label.into())
		.accessibility_state(AccessibilityState { selected, ..Default::default() })
		.w_full()
		.min_w_0()
		.flex_none()
		.px(prelude::px(8.))
		.gap(prelude::px(4.))
		.rounded(prelude::px(4.))
		.transition_colors()
		.duration(|| if settings::reduced_motion() { 0. } else { 150_f32 })
		.ease_out()
		.when(selected, |v| v.bg(|| prelude::rgba(settings::palette().selection_fill)))
		.hover(|s| s.bg(|| prelude::rgba(settings::palette().hover_fill())))
		.focus_visible(|s| s.bg(|| prelude::rgba(settings::palette().hover_fill())))
		.active(|s| s.bg(|| prelude::rgba(settings::palette().pressed_fill())))
		.on_press(action)
}

pub(crate) fn reply_end(micros: i64, detailed: bool) -> Option<String> {
	let (date, suffix) = local_date(micros)?;
	let now = OffsetDateTime::now_utc();
	let today =
		if suffix.is_empty() { now.to_offset(UtcOffset::local_offset_at(now).ok()?) } else { now };

	Some(reply_end_label(date, today, detailed, suffix))
}

pub(crate) fn day(micros: i64) -> String {
	local_parts(micros).map_or_else(|| "—".into(), |(day, _)| day)
}

pub(crate) fn timestamp(micros: i64) -> String {
	local_parts(micros).map_or_else(|| "—".into(), |(day, clock)| format!("{day} {clock}"))
}

fn local_date(micros: i64) -> Option<(OffsetDateTime, &'static str)> {
	let Ok(utc) = OffsetDateTime::from_unix_timestamp_nanos(i128::from(micros) * 1_000) else {
		return None;
	};
	let (date, suffix) = match UtcOffset::local_offset_at(utc) {
		Ok(zone) => (utc.to_offset(zone), ""),
		Err(_) => (utc, " UTC"),
	};

	Some((date, suffix))
}

fn month_name(date: OffsetDateTime) -> &'static str {
	["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]
		[usize::from(u8::from(date.month())) - 1]
}

fn reply_end_label(
	end: OffsetDateTime,
	today: OffsetDateTime,
	detailed: bool,
	suffix: &str,
) -> String {
	let clock = format!("{:02}:{:02}{suffix}", end.hour(), end.minute());
	let month = month_name(end);

	if end.year() != today.year() {
		let date = format!("{month} {}, {}", end.day(), end.year());

		if detailed { format!("{date} {clock}") } else { date }
	} else if detailed || end.date() != today.date() {
		format!("{month} {} {clock}", end.day())
	} else {
		clock
	}
}

fn local_parts(micros: i64) -> Option<(String, String)> {
	let (date, suffix) = local_date(micros)?;
	let month = month_name(date);

	Some((
		format!("{month} {}, {}", date.day(), date.year()),
		format!("{:02}:{:02}{suffix}", date.hour(), date.minute()),
	))
}

#[test]
fn reply_end_uses_calendar_days_instead_of_age_in_hours() {
	let end = OffsetDateTime::from_unix_timestamp(1_704_067_140).unwrap();
	let next_year = end + Duration::minutes(2);
	let yesterday = end - Duration::days(1);

	assert_eq!(reply_end_label(end, end, false, ""), "23:59");
	assert_eq!(reply_end_label(end, end, true, ""), "Dec 31 23:59");
	assert_eq!(reply_end_label(yesterday, end, false, ""), "Dec 30 23:59");
	assert_eq!(reply_end_label(end, next_year, false, ""), "Dec 31, 2023");
	assert_eq!(reply_end_label(end, next_year, true, " UTC"), "Dec 31, 2023 23:59 UTC");
}
