//! Route each account message to exactly one control on the current surface.
#[cfg(test)] mod tests;
use super::{
	State, account_needs_login, activity::Receipt, label, login::account_readiness_status, note,
	service::account_rejection_label, warning_for,
};
use crate::{
	feedback::{Feedback, Tone},
	overlay::{self, Overlay},
};
use decodex_protocol::{
	AccountCommandRejectionDto, AccountDto, AccountLifecycleReadinessDto as Readiness,
	DeferredCodexAccountSwitchState as Switch, ResetCardOperationResult as Reset,
};
use nsh_core::prelude::{
	AccessibilityRole, Accessible, Element, Interactive, IntoElement, ParentElement, Styled, View,
	px, rgb, rgba, signal, text, view,
};

pub(crate) fn global_notice(s: &State) -> Option<Feedback> {
	if s.target.as_ref().is_some_and(|id| s.accounts.iter().any(|r| &r.account_id == id)) {
		return None;
	}
	s.message.clone()
}

pub(crate) fn row_notice(s: &State, row: &AccountDto) -> Option<Feedback> {
	account_notice(s, row).or_else(|| {
		// Disabled accounts are not part of the next activity refresh. Preserve
		// operation and sign-in feedback without advertising an impossible retry.
		if row.enabled { warning_for(row, s.details.get(&row.account_id)) } else { None }
	})
}

// An account operation, sign-in problem or reset receipt takes precedence on both surfaces.
fn account_notice(s: &State, row: &AccountDto) -> Option<Feedback> {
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
		_ => None,
	}
}

pub(super) fn activity_retry_available(s: &State) -> bool {
	s.load == super::Load::Ready
		&& s.accounts.iter().any(|row| {
			row.enabled
				&& row.unsettled_operation.is_none()
				&& s.details.get(&row.account_id).is_some_and(|d| d.can_retry_activity(row))
				&& account_notice(s, row).is_none()
		})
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
		.tooltip(overlay::trigger_hint(message.text.clone(), move || shown.get()))
		.rounded(px(4.))
		.hover(|s| s.bg(rgba(super::tint())))
		.focus_visible(|s| s.bg(rgba(0x719ada60)))
		.child(glyph(message.tone));
	overlay::popover(shown).trigger(trigger).child(
		Overlay::Panel
			.view()
			.max_w(px(230.))
			.p(px(10.))
			.child(label(message.text).text_size(px(11.5)).line_height(px(16.)).selectable(true)),
	)
}
