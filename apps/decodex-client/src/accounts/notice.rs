//! Route each account message to exactly one control on the current surface.
use Tone::{Error, Info, Warning};
use nsh_core::prelude::{
	self, AccessibilityRole, Accessible, Element, Interactive, IntoElement, ParentElement, Styled,
	View,
};

use crate::{
	accounts::{self, Load, State, activity::Receipt, login, service},
	feedback::{Feedback, Tone},
	overlay::{self, Overlay},
};
use decodex_protocol::{
	AccountCommandRejectionDto, AccountDto, AccountLifecycleReadinessDto,
	DeferredCodexAccountSwitchState, ResetCardOperationResult,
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
		if row.enabled { accounts::warning_for(row, s.details.get(&row.account_id)) } else { None }
	})
}

pub(super) fn activity_retry_available(s: &State) -> bool {
	s.load == Load::Ready
		&& s.accounts.iter().any(|row| {
			row.enabled
				&& row.unsettled_operation.is_none()
				&& s.details.get(&row.account_id).is_some_and(|d| d.can_retry_activity(row))
				&& account_notice(s, row).is_none()
		})
}

pub(super) fn inline(message: Feedback) -> View {
	let tone = message.tone;

	prelude::view()
		.flex_row()
		.min_w_0()
		.items_start()
		.gap(prelude::px(5.))
		.role(AccessibilityRole::Status)
		.child(
			prelude::view()
				.flex_none()
				.w(prelude::px(13.))
				.h(prelude::px(16.5))
				.items_center()
				.justify_center()
				.child(glyph(tone)),
		)
		.child(
			accounts::note(message.text)
				.flex_1()
				.min_w_0()
				.text_color(move || prelude::rgb(tone.color()))
				.selectable(true),
		)
}

pub(super) fn menu_notice(message: Feedback) -> impl IntoElement {
	let shown = prelude::signal(false);
	let trigger = prelude::view()
		.w(prelude::px(20.))
		.h(prelude::px(24.))
		.flex_none()
		.items_center()
		.justify_center()
		.role(AccessibilityRole::Button)
		.label("Account status")
		.accessibility_description(message.text.clone())
		.focusable(true)
		.cursor_pointer()
		.tooltip(overlay::trigger_hint(message.text.clone(), move || shown.get()))
		.rounded(prelude::px(4.))
		.hover(|s| s.bg(prelude::rgba(super::tint())))
		.focus_visible(|s| s.bg(prelude::rgba(0x719ada60)))
		.child(glyph(message.tone));

	overlay::popover(shown).trigger(trigger).child(
		Overlay::Panel.view().max_w(prelude::px(230.)).p(prelude::px(10.)).child(
			accounts::label(message.text)
				.text_size(prelude::px(11.5))
				.line_height(prelude::px(16.))
				.selectable(true),
		),
	)
}

// An account operation, sign-in problem or reset receipt takes precedence on both surfaces.
fn account_notice(s: &State, row: &AccountDto) -> Option<Feedback> {
	let id = &row.account_id;

	if s.target.as_ref() == Some(id)
		&& let Some(message) = &s.message
	{
		return Some(message.clone());
	}

	if let Some(pending) = s.switch_for(id) {
		return Some(match pending {
			DeferredCodexAccountSwitchState::Waiting => Feedback::new(
				Info,
				"Waiting for ChatGPT and Codex to quit. Select the arrows to cancel.",
			),
			DeferredCodexAccountSwitchState::Applying =>
				Feedback::new(Info, "Switching Codex account…"),
			DeferredCodexAccountSwitchState::Blocked {
				reason: AccountCommandRejectionDto::AuthSourceAccountUnknown,
			} => Feedback::new(Error, "Select the arrows to review the current Codex sign-in."),
			DeferredCodexAccountSwitchState::Blocked { reason } =>
				Feedback::new(Error, service::account_rejection_label(reason)),
		});
	}

	if login::account_needs_login(row) {
		return Some(Feedback::new(
			Error,
			if row.unsettled_operation.is_some() {
				login::account_readiness_status(row)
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
			Receipt::Known(_, ResetCardOperationResult::Prepared) =>
				return Some(Feedback::new(Info, "The reset request is pending.")),
			Receipt::Unconfirmed | Receipt::Known(_, ResetCardOperationResult::EffectAmbiguous) =>
				return Some(Feedback::new(
					Warning,
					"The reset is unconfirmed. Check this account before using another card.",
				)),
			_ => {},
		}
	}

	match row.lifecycle_readiness {
		AccountLifecycleReadinessDto::StoreUnavailable =>
			Some(Feedback::new(Warning, "Could not access saved sign-ins. Open Diagnostics.")),
		AccountLifecycleReadinessDto::StoreMismatch =>
			Some(Feedback::new(Error, "The saved sign-in changed. Sign in again.")),
		AccountLifecycleReadinessDto::ProviderMismatch => Some(Feedback::new(
			Error,
			"The saved sign-in belongs to a different account. Sign in again.",
		)),
		AccountLifecycleReadinessDto::OperationUnsettled =>
			Some(Feedback::new(Info, "Updating account…")),
		AccountLifecycleReadinessDto::CallbackCapabilityUnready =>
			Some(Feedback::new(Warning, "Conversation routing is unavailable.")),
		_ => None,
	}
}

fn glyph(tone: Tone) -> impl IntoElement {
	let color = move || tone.color();

	match tone {
		Tone::Info => prelude::text("ⓘ")
			.text_size(prelude::px(13.))
			.text_color(move || prelude::rgb(color()))
			.into_element(),
		Tone::Success => crate::icon("confirm", 13., color),
		Tone::Warning => crate::icon("account-warning-amber", 13., color),
		Tone::Error => crate::icon("account-warning", 13., color),
	}
}

#[cfg(test)] mod tests;
