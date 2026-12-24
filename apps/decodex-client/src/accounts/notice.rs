//! Route each account message to exactly one control on the current surface.
#[cfg(test)] mod tests;
use super::{
	State, account_needs_login, activity::Receipt, compact_card, hint, label,
	login::account_readiness_status, note, service::account_rejection_label, warning_for,
};
use crate::feedback::{Feedback, Tone};
use decodex_protocol::{
	AccountCommandRejectionDto, AccountDto, AccountLifecycleReadinessDto as Readiness,
	DeferredCodexAccountSwitchState as Switch, ResetCardOperationResult as Reset,
};
use nsh_base::{popover, tooltip};
use nsh_core::prelude::{
	AccessibilityRole, Accessible, Align, Element, Interactive, IntoElement, ParentElement,
	Placement, SharedString, Styled, View, px, rgb, rgba, signal, text, view,
};

pub(crate) fn global_notice(s: &State) -> Option<Feedback> {
	if s.target.as_ref().is_some_and(|id| s.accounts.iter().any(|r| &r.account_id == id)) {
		return None;
	}
	s.message.clone()
}

pub(crate) fn row_notice(s: &State, row: &AccountDto) -> Option<Feedback> {
	use Tone::{Error, Info, Warning};
	let id = &row.account_id;
	if s.target.as_ref() == Some(id)
		&& let Some(message) = &s.message
	{
		return Some(message.clone());
	}
	if let Some(pending) = s.switch_for(id) {
		return Some(match pending {
			Switch::Waiting => Feedback::new(
				Info,
				"Waiting for ChatGPT and Codex to quit. Select the arrows to cancel.",
			),
			Switch::Applying => Feedback::new(Info, "Switching Codex account…"),
			Switch::Blocked { reason: AccountCommandRejectionDto::AuthSourceAccountUnknown } =>
				Feedback::new(Error, "Select the arrows to review the current Codex sign-in."),
			Switch::Blocked { reason } => Feedback::new(Error, account_rejection_label(reason)),
		});
	}
	if account_needs_login(row) {
		return Some(Feedback::new(
			Error,
			if row.unsettled_operation.is_some() {
				account_readiness_status(row)
			} else {
				"Sign in again."
			},
		));
	}
	let details = s.details.get(id);
	if !s.expanded.contains(id)
		&& let Some(d) = details
	{
		match d.receipt {
			Receipt::Known(_, Reset::Prepared) =>
				return Some(Feedback::new(Info, "The reset request is pending.")),
			Receipt::Unconfirmed | Receipt::Known(_, Reset::EffectAmbiguous) =>
				return Some(Feedback::new(
					Warning,
					"The reset is unconfirmed. Check this account before using another card.",
				)),
			_ => {},
		}
	}
	match row.lifecycle_readiness {
		Readiness::StoreUnavailable =>
			Some(Feedback::new(Warning, "Could not access saved sign-ins. Open Diagnostics.")),
		Readiness::StoreMismatch =>
			Some(Feedback::new(Error, "The saved sign-in changed. Sign in again.")),
		Readiness::ProviderMismatch => Some(Feedback::new(
			Error,
			"The saved sign-in belongs to a different account. Sign in again.",
		)),
		Readiness::OperationUnsettled => Some(Feedback::new(Info, "Updating account…")),
		Readiness::CallbackCapabilityUnready =>
			Some(Feedback::new(Warning, "Conversation routing is unavailable.")),
		_ => warning_for(row, details),
	}
}

fn glyph(tone: Tone) -> impl IntoElement {
	let color = move || tone.color();
	match tone {
		Tone::Info => text("ⓘ").text_size(px(13.)).text_color(move || rgb(color())).into_element(),
		Tone::Success => crate::icon("confirm", 13., color),
		Tone::Warning => crate::icon("account-warning-amber", 13., color),
		Tone::Error => crate::icon("account-warning", 13., color),
	}
}

pub(super) fn inline(message: Feedback) -> View {
	let tone = message.tone;
	view()
		.flex_row()
		.min_w_0()
		.items_start()
		.gap(px(5.))
		.role(AccessibilityRole::Status)
		.child(
			view()
				.flex_none()
				.w(px(13.))
				.h(px(16.5))
				.items_center()
				.justify_center()
				.child(glyph(tone)),
		)
		.child(
			note(message.text)
				.flex_1()
				.min_w_0()
				.text_color(move || rgb(tone.color()))
				.selectable(true),
		)
}

pub(super) fn menu_notice(message: Feedback) -> impl IntoElement {
	let shown = signal(false);
	let fade = || (!crate::settings::reduced_motion()).then(|| SharedString::from("opacity-0"));
	let trigger = view()
		.w(px(20.))
		.h(px(24.))
		.flex_none()
		.items_center()
		.justify_center()
		.role(AccessibilityRole::Button)
		.label("Account status")
		.accessibility_description(message.text.clone())
		.focusable(true)
		.cursor_pointer()
		.tooltip(
			tooltip().open(move || shown.get().then_some(false)).child(hint(message.text.clone())),
		)
		.rounded(px(4.))
		.hover(|s| s.bg(rgba(super::tint())))
		.focus_visible(|s| s.bg(rgba(0x719ada60)))
		.child(glyph(message.tone));
	popover()
		.placement(Placement::Bottom)
		.align(Align::End)
		.offset(px(4.))
		.margin(px(6.))
		.on_open(move || shown.set(true))
		.on_close(move || shown.set(false))
		.popup_class(|| {
			(!crate::settings::reduced_motion())
				.then(|| SharedString::from("transition-opacity duration-150 ease-out"))
		})
		.popup_starting_class(fade)
		.popup_ending_class(fade)
		.trigger(trigger)
		.child(compact_card(
			view()
				.max_w(px(230.))
				.p(px(8.))
				.border(px(0.5))
				.border_color(|| rgba(if crate::dark() { 0xffffff30 } else { 0x17132026 }))
				.shadow_md()
				.child(
					label(message.text).text_size(px(11.5)).line_height(px(16.)).selectable(true),
				),
			10.,
		))
}
