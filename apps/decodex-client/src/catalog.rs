//! Shared geometry for the native conversation, archive and schedule catalogs.
use crate::settings::{accent_fill, control_size, ink, muted, reduced_motion, tint};
use nsh_core::prelude::{
	AccessibilityRole, AccessibilityState, Accessible, Bounds, Element, FluentBuilder, FontWeight,
	Interactive, IntoElement, ParentElement, Points, Signal, Styled, Text, View, px, relative, rgb,
	rgba, text, view,
};

pub(crate) fn frame(wide: Signal<bool>) -> View {
	view()
		.size_full()
		.min_h_0()
		.min_w_0()
		.overflow_hidden()
		.p(px(16.))
		.gap(px(12.))
		.on_layout(move |b: &Bounds<Points>| wide.set(b.size.width.0 >= 760.))
}

pub(crate) fn panes(list: Option<View>, detail: Option<View>) -> View {
	let split = list.is_some() && detail.is_some();
	let pane = || view().h_full().min_w_0().min_h_0();
	view()
		.w_full()
		.flex_1()
		.min_h_0()
		.min_w_0()
		.flex_row()
		.overflow_hidden()
		.when_some(list, |v, list| {
			let container =
				if split { pane().flex_none().w(relative(0.36)) } else { pane().flex_1() };
			v.child(container.child(list))
		})
		.when_some(detail, |v, detail| {
			v.child(
				pane()
					.flex_1()
					.when(split, |p| {
						p.ml(px(12.))
							.border_l(px(1.))
							.border_color(rgb(muted()).alpha(0.12))
							.pl(px(12.))
					})
					.child(detail),
			)
		})
}

pub(crate) fn section(title: impl Into<String>) -> Text {
	text(title.into())
		.text_size(px(10.5))
		.line_height(px(16.))
		.font_weight(FontWeight::MEDIUM)
		.text_color(|| rgb(muted()))
		.px(px(8.))
		.py(px(4.))
		.number_of_lines(1)
}

pub(crate) fn heading(icon: impl IntoElement, title: &'static str) -> View {
	view()
		.flex_none()
		.flex_row()
		.items_center()
		.min_h(|| px(control_size(24.)))
		.gap(px(8.))
		.child(icon)
		.child(
			text(title)
				.text_size(px(12.5))
				.font_weight(FontWeight::MEDIUM)
				.text_color(|| rgb(ink())),
		)
}

pub(crate) fn article(wide: bool, title: impl Into<String>) -> Text {
	text(title.into())
		.text_size(px(14.5))
		.line_height(px(22.))
		.font_weight(FontWeight::SEMIBOLD)
		.text_color(|| rgb(ink()))
		.pt(px(8.))
		.pb(px(4.))
		.selectable(true)
		.when(wide, |v| v.pl(px(8.)).pr(px(28.)))
}

pub(crate) fn row(label: impl Into<String>, selected: bool, action: impl Fn() + 'static) -> View {
	view()
		.role(AccessibilityRole::Button)
		.focusable(true)
		.cursor_pointer()
		.label(label.into())
		.accessibility_state(AccessibilityState { selected, ..Default::default() })
		.w_full()
		.min_w_0()
		.flex_none()
		.px(px(8.))
		.gap(px(4.))
		.rounded(px(4.))
		.transition_colors()
		.duration(|| if reduced_motion() { 0. } else { 150_f32 })
		.ease_out()
		.when(selected, |v| v.bg(rgba(accent_fill(0x49))))
		.hover(|s| s.bg(rgba(if selected { accent_fill(0x5a) } else { tint() })))
		.focus_visible(|s| s.bg(rgba(accent_fill(0x50))))
		.on_press(action)
}

use time::{OffsetDateTime, UtcOffset};
fn local_parts(micros: i64) -> Option<(String, String)> {
	let Ok(utc) = OffsetDateTime::from_unix_timestamp_nanos(i128::from(micros) * 1000) else {
		return None;
	};
	let (date, suffix) = match UtcOffset::local_offset_at(utc) {
		Ok(zone) => (utc.to_offset(zone), ""),
		Err(_) => (utc, " UTC"),
	};
	let month =
		["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]
			[usize::from(u8::from(date.month())) - 1];
	Some((
		format!("{month} {}, {}", date.day(), date.year()),
		format!("{:02}:{:02}{suffix}", date.hour(), date.minute()),
	))
}
pub(crate) fn day(micros: i64) -> String {
	local_parts(micros).map_or_else(|| "—".into(), |(day, _)| day)
}
pub(crate) fn timestamp(micros: i64) -> String {
	local_parts(micros).map_or_else(|| "—".into(), |(day, clock)| format!("{day} {clock}"))
}
