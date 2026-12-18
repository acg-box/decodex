//! Account information shared by the status panel and Accounts settings.
use std::time::{Duration, Instant};

use gpui::{Context, Task};
use tokio::{runtime::Builder, time};

use crate::{
	shell::{
		ConnectionView, Destination, Shell,
		account_identity::{EmailScope, Emails},
	},
	ui_preferences,
};
use decodex_protocol::{
	AccountClient, AccountDto, ClientProfile, CodexAuthProjectionResult, Cursor,
	DeferredCodexAccountSwitchState, EntityId,
};

const PRIVACY_KEY: &str = "decodex.operator.accountPrivacy";
const PROJECTION_REFRESH: Duration = Duration::from_secs(30);
const PROJECTION_PENDING_REFRESH: Duration = Duration::from_secs(1);
const PROJECTION_SETTLE: Duration = Duration::from_millis(250);

#[derive(Default)]
pub(super) struct MenuAccounts {
	pub(super) visible: bool,
	pub(super) overview_prepared_for: Option<u64>,
	pub(super) emails: Emails,
	source: Option<(ClientProfile, u64)>,
	projection: CodexProjection,
}

#[derive(Default)]
struct CodexProjection {
	account: Option<EntityId>,
	checked: Option<Instant>,
	read: Option<Task<()>>,
	last_switch_event: Option<Cursor>,
}
impl CodexProjection {
	fn apply(&mut self, result: CodexAuthProjectionResult) -> bool {
		let account = match result {
			CodexAuthProjectionResult::Current { account_id, .. } => Some(account_id),
			CodexAuthProjectionResult::Unmanaged => None,
			CodexAuthProjectionResult::Unavailable => return false,
		};
		let changed = self.account != account;

		self.account = account;

		changed
	}
}

impl Shell {
	pub(crate) fn set_menu_accounts_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
		if self.menu_accounts.visible == visible {
			return;
		}

		self.menu_accounts.visible = visible;

		self.update_controller_poll_visibility();

		if visible {
			self.reset_cards.recheck_menu_warnings();
			self.set_account_views_active(true, cx);

			self.menu_accounts.emails.visible =
				ui_preferences::string(PRIVACY_KEY, None).as_deref() == Some("visible");
		} else {
			self.menu_accounts.emails = Emails::default();

			if self.pending_account_logout.take().is_some() {
				self.account_status_target = None;
				self.account_status = None;
			}

			self.reset_cards.cancel_confirmation();

			if !self.settings_open() || self.settings_selected != Destination::Accounts {
				self.set_account_views_active(false, cx);
			}
		}

		self.synchronize_accounts();
		self.poll_menu_accounts(cx);
		cx.notify();
	}

	pub(super) fn menu_email_visible(&self) -> bool {
		self.menu_accounts.emails.visible
	}

	pub(super) fn menu_account_identity(&self, account: &AccountDto) -> String {
		self.menu_accounts.emails.get(account).unwrap_or_else(|| account.alias.as_str().to_owned())
	}

	pub(super) fn toggle_menu_email(&mut self, cx: &mut Context<Self>) {
		self.menu_accounts.emails.toggle();

		let visible = self.menu_email_visible();

		ui_preferences::string(PRIVACY_KEY, Some(if visible { "visible" } else { "hidden" }));

		self.poll_menu_accounts(cx);
		cx.notify();
	}

	pub(super) fn is_current_codex_account(&self, account: &AccountDto) -> bool {
		self.menu_accounts.projection.account.as_ref() == Some(&account.account_id)
	}

	pub(super) fn invalidate_codex_projection(&mut self) {
		self.menu_accounts.projection.read = None;
		self.menu_accounts.projection.checked = None;
	}

	fn refresh_codex_projection(&mut self, cx: &mut Context<Self>) {
		if self.accounts.pending_codex_switch.is_some() {
			// Keep the last confirmed marker in place while the service switches.
			self.invalidate_codex_projection();

			return;
		}

		let projection = &mut self.menu_accounts.projection;
		let Some((profile, generation)) = self.menu_accounts.source.clone() else { return };
		let observed_switch = self.accounts.codex_switch_event;
		let switch_event_changed = projection.last_switch_event != observed_switch;

		projection.last_switch_event = observed_switch;

		if let Some(proof) = self.accounts.confirmed_codex_account.as_ref()
			&& proof.confirmed_at.elapsed() < PROJECTION_REFRESH
			&& projection.checked.is_none_or(|checked| checked < proof.confirmed_at)
		{
			projection.read = None;
			projection.checked = Some(proof.confirmed_at);
			projection.account = Some(proof.account_id.clone());

			cx.notify();

			return;
		}

		if switch_event_changed {
			projection.read = None;
			projection.checked = None;
		}

		let interval = if self.accounts.deferred_codex_switch.as_ref().is_some_and(|pending| {
			matches!(
				pending.state,
				DeferredCodexAccountSwitchState::Waiting
					| DeferredCodexAccountSwitchState::Applying
			)
		}) {
			PROJECTION_PENDING_REFRESH
		} else {
			PROJECTION_REFRESH
		};

		if projection.read.is_some()
			|| projection.checked.is_some_and(|checked| checked.elapsed() < interval)
		{
			return;
		}

		let started = Instant::now();

		projection.checked = Some(started);
		projection.read = Some(cx.spawn(async move |shell, cx| {
			let result = cx.background_executor().spawn(async move {
				let runtime = Builder::new_current_thread().enable_all().build().ok()?;

				runtime.block_on(async {
					let client = AccountClient::new(profile);
					// When a switch just finished, read its completed sign-in after its queue state.
					let pending = client.deferred_codex_account_switch().await.ok();
					let auth = client.codex_auth_projection().await.ok();
					let auth = if auth == Some(CodexAuthProjectionResult::Unavailable) {
						// The passive reader verifies stability across two observations.
						time::sleep(PROJECTION_SETTLE).await;

						client.codex_auth_projection().await.ok()
					} else {
						auth
					};

					Some((pending, auth))
				})
			}).await;
			let _ = shell.update(cx, |shell, cx| {
				let projection = &mut shell.menu_accounts.projection;

				if projection.checked != Some(started)
					|| !matches!(shell.connection, ConnectionView::Online { generation: current, .. } if current == generation)
				{
					return;
				}

				projection.read = None;

				let Some((pending, auth)) = result else { return };
				let completed = shell.accounts.deferred_codex_switch.is_some()
					&& matches!(pending, Some(None));
				let current = match &auth {
					Some(CodexAuthProjectionResult::Current { account_id, .. }) => Some(account_id),
					_ => None,
				};
				let Some(switch_changed) = shell.accounts_controller.apply_deferred_codex_account_switch(
					generation, observed_switch, pending, current,
				) else {
					projection.checked = None;

					return;
				};

				if completed && matches!(auth, None | Some(CodexAuthProjectionResult::Unavailable)) {
					projection.checked = None;
				}

				let auth_changed = auth.is_some_and(|auth| projection.apply(auth));

				if switch_changed {
					shell.synchronize_accounts();
				}
				if auth_changed || switch_changed {
					cx.notify();
				}
			});
		}));
	}

	pub(super) fn poll_menu_accounts(&mut self, cx: &mut Context<Self>) {
		let accounts_visible = self.menu_accounts.visible
			|| (self.settings_open() && self.settings_selected == Destination::Accounts);

		if !accounts_visible && !self.settings.read(cx).prepares_menu_bar_accounts() {
			self.invalidate_codex_projection();

			return;
		}

		let generation = match self.connection {
			ConnectionView::Online { generation, .. } if !self.accounts.accounts.is_empty() =>
				Some(generation),
			_ => None,
		};
		let changed =
			self.menu_accounts.source.as_ref().map(|(profile, generation)| (profile, *generation))
				!= self.reset_cards.profile.as_ref().zip(generation);

		if changed {
			let visible = self.menu_accounts.emails.visible;

			self.menu_accounts.emails = Emails::default();
			self.menu_accounts.emails.visible = visible;
			self.menu_accounts.source = self.reset_cards.profile.clone().zip(generation);
			self.menu_accounts.projection = CodexProjection::default();

			cx.notify();
		}
		if self.menu_accounts.visible && generation.is_some() {
			self.refresh_visible_emails(EmailScope::Menu, cx);
		}
		// Prime one sign-in read for the first menu frame. Continued observation needs a visible
		// row.
		if accounts_visible || self.menu_accounts.projection.checked.is_none() {
			self.refresh_codex_projection(cx);
		}
	}
}

#[cfg(test)]
mod tests {
	use std::{fs, os::unix::fs::PermissionsExt as _};

	use gpui::TestAppContext;

	use crate::{
		accounts::{AccountCommandState, ConfirmedCodexAccount},
		shell::{
			menubar_accounts::{
				ClientProfile, CodexAuthProjectionResult, CodexProjection, ConnectionView,
				DeferredCodexAccountSwitchState, Duration, EntityId, Instant, Shell,
			},
			menubar_panel::MenuBarPanel,
		},
		ui_theme::{
			ColorScheme, ColorTheme,
			appearance::{Appearance, Theme},
		},
	};
	use decodex_protocol::{DeferredCodexAccountSwitchDto, IdempotencyKey};

	#[test]
	fn unavailable_projection_keeps_the_last_confirmed_account() {
		let account = EntityId::new("70000000-0000-4000-8000-000000000001").unwrap();
		let mut projection =
			CodexProjection { account: Some(account.clone()), ..Default::default() };

		projection.apply(CodexAuthProjectionResult::Unavailable);

		assert_eq!(projection.account.as_ref(), Some(&account));

		projection.apply(CodexAuthProjectionResult::Unmanaged);

		assert!(projection.account.is_none());
	}

	fn has_switch_fill(
		window: &mut gpui::VisualTestContext,
		selector: &'static str,
		opacity: f32,
	) -> bool {
		let bounds = window.debug_bounds(selector).expect("Codex account action");
		let ink = ColorScheme::new(Theme::current(), ColorTheme::Decodex).usage_chart_ink();
		let fill = gpui::Hsla::from(ink.opacity(opacity));

		window.update(|window, _| {
			let center = bounds.scale(window.scale_factor()).center();

			window.painted_quads().into_iter().any(|quad| {
				quad.bounds.contains(&center) && quad.background.as_solid() == Some(fill)
			})
		})
	}

	#[gpui::test]
	fn menu_keeps_the_current_codex_account_until_a_switch_is_confirmed(cx: &mut TestAppContext) {
		let temporary = tempfile::tempdir().unwrap();
		let root = temporary.path().canonicalize().unwrap().join(".decodex");

		fs::create_dir(&root).unwrap();
		fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();

		let config = root.join("config.toml");

		fs::write(
			&config,
			r#"version = 1
active_profile = "fixture"
cache = {}
[profiles.fixture]
kind = "remote"
host = "fixture.example.test"
port = 49152
expected_server_identity = "b223b6da-1c31-472e-a723-df6cb58e399e"
"#,
		)
		.unwrap();
		fs::set_permissions(&config, fs::Permissions::from_mode(0o600)).unwrap();

		let source = ClientProfile::load(&root, None).unwrap();
		let (shell, _) = cx.add_window_view(|w, cx| Shell::new(w, cx, ConnectionView::Stopped));
		let (panel, window) = cx.add_window_view(|_, cx| MenuBarPanel::new(shell.downgrade(), cx));
		let (first, second) = shell.update(window, |s, cx| {
			s.visual_accounts_and_health();

			s.menu_accounts.visible = true;
			s.menu_accounts.source = Some((source, 1));
			s.connection = ConnectionView::Online { generation: 1, applied: None };

			let first = s.accounts.accounts[0].clone();
			let second = s.accounts.accounts[1].clone();

			s.menu_accounts.projection.account = Some(first.account_id.clone());

			cx.notify();

			(first, second)
		});

		window.update(crate::ui_frame::draw_current_frame);
		window.executor().advance_clock(Duration::from_millis(300));
		window.update(crate::ui_frame::draw_frame);

		verify_selected_menu_account(shell, panel, window, first, second);
	}

	fn verify_selected_menu_account(
		shell: gpui::Entity<Shell>,
		panel: gpui::Entity<MenuBarPanel>,
		window: &mut gpui::VisualTestContext,
		first: decodex_protocol::AccountDto,
		second: decodex_protocol::AccountDto,
	) {
		let first_selector = "menu-codex-switch-70000000-0000-4000-8000-000000000001";
		let second_selector = "menu-codex-switch-70000000-0000-4000-8000-000000000002";
		let action = window.debug_bounds(second_selector).expect("Codex account action");

		assert!(has_switch_fill(window, first_selector, 0.12));
		assert!(!has_switch_fill(window, second_selector, 0.12));
		assert!(!has_switch_fill(window, second_selector, 0.06));

		shell.update(window, |s, cx| {
			s.accounts.command = AccountCommandState::AwaitingResult;
			s.accounts.pending_codex_switch = Some(second.account_id.clone());

			assert!(s.is_current_codex_account(&first));
			assert!(!s.is_current_codex_account(&second));
			assert!(s.codex_switch_control(&second).pending);

			cx.notify();
		});

		window.update(crate::ui_frame::draw_current_frame);
		window.executor().advance_clock(Duration::from_millis(200));
		window.update(crate::ui_frame::draw_frame);

		assert_eq!(window.debug_bounds(second_selector), Some(action));
		assert!(has_switch_fill(window, first_selector, 0.12));
		assert!(!has_switch_fill(window, second_selector, 0.12));
		assert!(has_switch_fill(window, second_selector, 0.06));

		shell.update(window, |s, cx| {
			s.accounts.command = AccountCommandState::Accepted;
			s.accounts.pending_codex_switch = None;
			s.accounts.deferred_codex_switch = Some(DeferredCodexAccountSwitchDto {
				request_id: IdempotencyKey::new("waiting-switch").unwrap(),
				account_id: second.account_id.clone(),
				state: DeferredCodexAccountSwitchState::Waiting,
			});

			let control = s.codex_switch_control(&second);

			assert!(control.cancellable);
			assert!(control.enabled);
			assert!(!s.accounts.controls_busy());

			cx.notify();
		});

		window.update(crate::ui_frame::draw_current_frame);
		window.executor().advance_clock(Duration::from_millis(200));
		window.update(crate::ui_frame::draw_frame);

		assert_eq!(window.debug_bounds(second_selector), Some(action));
		assert!(has_switch_fill(window, first_selector, 0.12));
		assert!(!has_switch_fill(window, second_selector, 0.12));
		assert!(has_switch_fill(window, second_selector, 0.06));

		shell.update(window, |s, cx| {
			s.accounts.command = AccountCommandState::Accepted;
			s.accounts.pending_codex_switch = None;
			s.accounts.deferred_codex_switch = None;
			s.accounts.confirmed_codex_account = Some(ConfirmedCodexAccount {
				account_id: second.account_id.clone(),
				account_revision: second.account_revision,
				confirmed_at: Instant::now(),
			});

			s.refresh_codex_projection(cx);

			assert!(!s.is_current_codex_account(&first));
			assert!(s.is_current_codex_account(&second));
			assert!(s.menu_accounts.projection.read.is_none());
		});

		window.update(crate::ui_frame::draw_current_frame);
		window.executor().advance_clock(Duration::from_millis(200));
		window.update(crate::ui_frame::draw_frame);

		assert_eq!(window.debug_bounds(second_selector), Some(action));

		for (appearance, theme) in
			[(Appearance::Light, Theme::Light), (Appearance::Dark, Theme::Dark)]
		{
			window.update(|_, cx| appearance.apply(cx));
			// Test windows do not receive the native appearance-change callback.
			panel.update(window, |panel, cx| {
				panel.set_available_height(1_000., cx);
				cx.notify();
			});
			window.update(crate::ui_frame::draw_current_frame);

			assert_eq!(Theme::current(), theme);
			assert!(!has_switch_fill(window, first_selector, 0.12));
			assert!(!has_switch_fill(window, first_selector, 0.06));
			assert!(has_switch_fill(window, second_selector, 0.12));
			assert!(!has_switch_fill(window, second_selector, 0.06));
		}
	}
}
