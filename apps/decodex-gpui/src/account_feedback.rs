//! Account feedback stays beside the affected account and shares the form notice style.
use gpui::{
	self, App, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce, SharedString,
	Window,
};

use crate::{
	account_profile,
	shell::{self, Shell},
	ui_feedback::{self, Feedback, Tone},
	ui_theme::{ERROR, INFO, SUCCESS, TEXT_MUTED, WARNING},
};
use decodex_protocol::{AccountDto, AccountLifecycleReadinessDto, AccountObservedStateDto};

#[derive(IntoElement)]
pub(super) struct AccountFeedback {
	pub id: SharedString,
	pub selector: String,
	pub text: String,
	pub color: u32,
}
impl RenderOnce for AccountFeedback {
	fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
		let mut feedback = Feedback::neutral(self.text);

		feedback.tone = match self.color {
			ERROR => Tone::Error,
			INFO => Tone::Info,
			SUCCESS => Tone::Success,
			TEXT_MUTED => Tone::Neutral,
			_ => Tone::Warning,
		};

		gpui::div().id(self.id).children(ui_feedback::inline_feedback(self.selector, "", &feedback))
	}
}

pub(super) fn for_account(shell: &Shell, account: &AccountDto) -> Option<(String, u32)> {
	if shell::account_needs_login(account) {
		return Some(("Sign in again.".into(), ERROR));
	}

	if let Some(error) = shell
		.account_activity
		.get(&account.account_id)
		.and_then(|activity| activity.current(account))
		.and_then(|snapshot| snapshot.result.as_ref())
		.and_then(account_profile::refresh_warning)
	{
		return Some(if account_profile::requires_login(error) {
			("Sign in again to update activity.".into(), ERROR)
		} else {
			("Could not update activity.".into(), WARNING)
		});
	}

	match account.lifecycle_readiness {
		AccountLifecycleReadinessDto::StoreUnavailable =>
			Some(("Could not access saved sign-ins. Open Diagnostics.".into(), WARNING)),
		AccountLifecycleReadinessDto::StoreMismatch =>
			Some(("Saved sign-in changed. Sign in again.".into(), ERROR)),
		AccountLifecycleReadinessDto::ProviderMismatch =>
			Some(("Saved sign-in belongs to a different account. Sign in again.".into(), ERROR)),
		AccountLifecycleReadinessDto::OperationUnsettled =>
			Some(("Updating account…".into(), INFO)),
		_ => match account.observed_state {
			AccountObservedStateDto::PluginUnready =>
				Some(("Account provider unavailable. Open Diagnostics.".into(), WARNING)),
			AccountObservedStateDto::Unavailable => Some(("Account unavailable.".into(), ERROR)),
			_ => None,
		},
	}
}

#[cfg(test)]
mod tests {
	use gpui::{self, TestAppContext};

	use crate::{
		client_lifecycle::ConnectionView,
		shell::{Destination, Shell, account_feedback, account_feedback::shell},
		ui_theme::{ERROR, WARNING},
	};
	use decodex_protocol::{
		AccountCommandRejectionDto, AccountLifecycleReadinessDto, AccountObservedStateDto,
		AccountProfileEmailDto, AccountProfileErrorDto, AccountProfileResult, EntityRevision,
		WireText,
	};

	#[gpui::test]
	fn account_problems_are_visible_beside_their_owner_without_opening_a_popup(
		cx: &mut TestAppContext,
	) {
		let (shell, visual) =
			cx.add_window_view(|window, cx| Shell::new(window, cx, ConnectionView::Stopped));

		shell.update(visual, |s, cx| {
			s.visual_accounts_and_health();

			s.accounts.accounts[0].observed_state = AccountObservedStateDto::AuthFailed;
			s.accounts.rejection = Some(AccountCommandRejectionDto::CodexIsRunning);
			s.settings_selected = Destination::Accounts;

			s.show_overlay(crate::shell::WorkspaceOverlay::Settings, cx);
			cx.notify();
		});

		visual.update(|w, cx| {
			w.resize(gpui::size(gpui::px(1_440.), gpui::px(1_000.)));
			w.draw(cx).clear(cx);
		});

		let warning =
			visual.debug_bounds("account-login-warning-0").expect("visible account explanation");
		let row = visual.debug_bounds("account-card-0").expect("account card");

		assert!(warning.top() >= row.top() && warning.bottom() <= row.bottom());
		assert!(visual.debug_bounds("account-global-warning").is_some());
		assert!(visual.debug_bounds("account-login-warning-0-popover").is_none());

		shell.read_with(visual, |s, _| {
			assert!(s.expanded_accounts.is_empty());
			assert_eq!(s.accounts.rejection, Some(AccountCommandRejectionDto::CodexIsRunning));
		});
	}

	#[gpui::test]
	fn activity_warning_waits_for_a_failed_observation(cx: &mut TestAppContext) {
		let (shell, visual) =
			cx.add_window_view(|window, cx| Shell::new(window, cx, ConnectionView::Stopped));

		shell.update(visual, |s, _| {
			s.visual_accounts_and_health();

			let mut account = s.accounts.accounts[0].clone();
			let activity = s.account_activity.get_mut(&account.account_id).unwrap();
			let Some(AccountProfileResult::Current(profile)) = activity.snapshot.result.take()
			else {
				panic!("expected a cached profile fixture");
			};

			account.observed_state = AccountObservedStateDto::Unknown;
			activity.snapshot.result = Some(AccountProfileResult::Cached {
				profile,
				refresh_error: AccountProfileErrorDto::ObservationPending,
			});

			assert!(activity.read_due(activity.captured_at + std::time::Duration::from_secs(2)));
			assert_eq!(account_feedback::for_account(s, &account), None);

			for error in [
				AccountProfileErrorDto::ObservationPending,
				AccountProfileErrorDto::ProviderUnavailable,
			] {
				let activity = s.account_activity.get_mut(&account.account_id).unwrap();

				activity.snapshot.result = Some(AccountProfileResult::Unavailable {
					error,
					email: AccountProfileEmailDto::Redacted,
					plan_type: None,
				});

				let warning = (error == AccountProfileErrorDto::ProviderUnavailable)
					.then(|| ("Could not update activity.".into(), WARNING));

				assert_eq!(account_feedback::for_account(s, &account), warning);
			}
		});
	}

	#[gpui::test]
	fn activity_warning_requires_the_current_account_revision(cx: &mut TestAppContext) {
		let (shell, visual) =
			cx.add_window_view(|window, cx| Shell::new(window, cx, ConnectionView::Stopped));

		shell.update(visual, |s, _| {
			s.visual_accounts_and_health();

			let mut account = s.accounts.accounts[0].clone();
			let activity = s.account_activity.get_mut(&account.account_id).unwrap();

			activity.snapshot.result = Some(AccountProfileResult::Unavailable {
				error: AccountProfileErrorDto::Unauthorized,
				email: AccountProfileEmailDto::Redacted,
				plan_type: None,
			});

			assert_eq!(
				account_feedback::for_account(s, &account),
				Some(("Sign in again to update activity.".into(), ERROR))
			);

			account.account_revision = EntityRevision(account.account_revision.0 + 1);

			assert_eq!(
				account_feedback::for_account(s, &account),
				None,
				"a previous revision cannot require the current account to sign in again"
			);

			account.observed_state = AccountObservedStateDto::AuthFailed;

			assert_eq!(
				account_feedback::for_account(s, &account),
				Some(("Sign in again.".into(), ERROR))
			);
		});
	}

	#[gpui::test]
	fn account_controls_and_usage_do_not_depend_on_the_plan(cx: &mut TestAppContext) {
		let (shell, visual) =
			cx.add_window_view(|window, cx| Shell::new(window, cx, ConnectionView::Stopped));

		shell.update(visual, |s, cx| {
			s.visual_accounts_and_health();

			s.settings_selected = Destination::Accounts;

			s.show_overlay(crate::shell::WorkspaceOverlay::Settings, cx);
		});

		for plan in [Some("free"), Some("enterprise"), Some("future-plan"), None] {
			shell.update(visual, |s, cx| {
				let account = &s.accounts.accounts[0];
				let activity = s.account_activity.get_mut(&account.account_id).unwrap();
				let Some(AccountProfileResult::Current(profile)) = &mut activity.snapshot.result
				else {
					panic!("expected a current profile")
				};

				profile.plan_type = plan.map(|p| WireText::new(p).unwrap());

				assert_eq!(account_feedback::for_account(s, account), None);

				cx.notify();
			});

			visual.update(crate::ui_frame::draw_current_frame);

			for id in ["account-quota-0", "account-codex-switch-0", "account-enabled-0"] {
				assert!(visual.debug_bounds(id).is_some(), "{plan:?} {id}");
			}

			assert!(visual.debug_bounds("account-login-0").is_none(), "{plan:?}");
		}
	}

	#[gpui::test]
	fn command_failure_is_scoped_to_the_account_that_requested_it(cx: &mut TestAppContext) {
		let (shell, visual) =
			cx.add_window_view(|window, cx| Shell::new(window, cx, ConnectionView::Stopped));

		shell.update(visual, |s, cx| {
			s.visual_accounts_and_health();

			for account in &mut s.accounts.accounts {
				account.observed_state = AccountObservedStateDto::Available;
				account.lifecycle_readiness = AccountLifecycleReadinessDto::Ready;
			}

			s.accounts.rejection = None;
			s.account_status = Some("This account could not be changed.".into());
			s.account_status_target = Some(s.accounts.accounts[0].account_id.clone());
			s.settings_selected = Destination::Accounts;

			s.show_overlay(crate::shell::WorkspaceOverlay::Settings, cx);
			cx.notify();
		});

		visual.update(|w, cx| {
			w.resize(gpui::size(gpui::px(1_440.), gpui::px(1_000.)));
			w.draw(cx).clear(cx);
		});

		assert!(visual.debug_bounds("account-warning-0").is_some());
		assert!(visual.debug_bounds("account-warning-1").is_none());
		assert!(visual.debug_bounds("account-global-warning").is_none());
	}

	#[gpui::test]
	fn failed_sign_in_remains_visible_at_its_controls(cx: &mut TestAppContext) {
		let (shell, visual) =
			cx.add_window_view(|window, cx| Shell::new(window, cx, ConnectionView::Stopped));

		shell.update(visual, |s, cx| {
			s.visual_accounts_and_health();

			s.settings_selected = Destination::Accounts;

			s.show_overlay(crate::shell::WorkspaceOverlay::Settings, cx);

			s.account_login_status = Some(decodex_protocol::AccountLoginStatus {
				session_id: decodex_protocol::EntityId::new("80000000-0000-4000-8000-000000000001")
					.unwrap(),
				state: decodex_protocol::AccountLoginState::Failed,
				prompt: None,
				authorization_url: None,
				failure: Some(decodex_protocol::AccountLoginFailure::LoginTimedOut),
				resolved_account_id: None,
			});

			cx.notify();
		});

		visual.update(|w, cx| {
			w.resize(gpui::size(gpui::px(1_440.), gpui::px(1_000.)));
			w.draw(cx).clear(cx);
		});

		assert!(visual.debug_bounds("account-login-feedback").is_some());

		shell.read_with(visual, |s, _| {
			let feedback = shell::account_login_feedback(s).unwrap();

			assert_eq!(feedback.tone, crate::ui_feedback::Tone::Error);
			assert!(feedback.contains("expired"));
			assert!(!feedback.contains("LoginTimedOut"));
		});
	}
}
