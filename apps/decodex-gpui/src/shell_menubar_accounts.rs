//! Account information requested by the status panel while it is visible.
use super::{
	ConnectionView, Destination, Shell,
	account_identity::{EmailScope, Emails},
	agent_surface::usage_estimates::currency,
};
#[path = "conversation_estimates.rs"] mod conversation_estimates;
use decodex_protocol::{
	AccountClient, AccountDto, AccountSelectionModeDto, ClientProfile, CodexAuthProjectionResult,
	EntityId, EntityRevision,
};
use gpui::{Context, Task};
use std::time::{Duration, Instant};
use tokio::runtime::Builder;

const PRIVACY_KEY: &str = "decodex.operator.accountPrivacy";

#[derive(Default)]
pub(super) struct MenuAccounts {
	pub(super) visible: bool,
	pub(super) emails: Emails,
	source: Option<(ClientProfile, u64)>,
	read: Option<Task<()>>,
	estimates: Vec<MenuEstimate>,
	more: bool,
	projection: Option<(EntityId, EntityRevision)>,
	projection_read: Option<ProjectionRead>,
}

struct ProjectionRead {
	account: EntityId,
	revision: EntityRevision,
	routing: EntityRevision,
	started: Instant,
	pending: bool,
	_task: Task<()>,
}

pub(super) struct MenuEstimate {
	pub(super) title: String,
	pub(super) account: Option<EntityId>,
	pub(super) amount: String,
	pub(super) api_estimate_hint: Option<&'static str>,
}

impl Shell {
	pub(crate) fn set_menu_accounts_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
		if self.menu_accounts.visible == visible {
			return;
		}
		self.menu_accounts.visible = visible;
		self.update_controller_poll_visibility();
		if visible {
			self.accounts_controller.activate();
			self.menu_accounts.emails.visible =
				crate::ui_preferences::string(PRIVACY_KEY, None).as_deref() == Some("visible");
		} else {
			self.menu_accounts.emails = Emails::default();
			self.menu_accounts.projection_read = None;
			self.menu_accounts.projection = None;
			self.menu_accounts.read = None;
			if self.pending_account_logout.take().is_some() {
				self.account_status_target = None;
				self.account_status = None;
			}
			self.reset_cards.cancel_confirmation();
			if !self.settings_open() || self.settings_selected != Destination::Accounts {
				self.accounts_controller.deactivate();
			}
		}
		self.synchronize_accounts();
		self.poll_menu_accounts(cx);
		cx.notify();
	}

	pub(super) fn menu_estimates(&self) -> &[MenuEstimate] {
		&self.menu_accounts.estimates
	}

	pub(super) fn menu_more_estimates(&self) -> bool {
		self.menu_accounts.more
	}

	pub(super) fn menu_email_visible(&self) -> bool {
		self.menu_accounts.emails.visible
	}

	pub(super) fn menu_account_identity(&self, account: &AccountDto) -> String {
		self.menu_accounts.emails.get(account).unwrap_or_else(|| account.alias.as_str().to_owned())
	}

	pub(super) fn menu_estimate_account_label(&self, id: &EntityId) -> String {
		let Some((index, account)) =
			self.accounts.accounts.iter().enumerate().find(|(_, a)| &a.account_id == id)
		else {
			return "Source account unavailable".into();
		};
		self.menu_accounts.emails.get(account).unwrap_or_else(|| format!("Account {}", index + 1))
	}

	pub(super) fn toggle_menu_email(&mut self, cx: &mut Context<Self>) {
		self.menu_accounts.emails.toggle();
		let visible = self.menu_email_visible();
		crate::ui_preferences::string(
			PRIVACY_KEY,
			Some(if visible { "visible" } else { "hidden" }),
		);
		self.poll_menu_accounts(cx);
		cx.notify();
	}

	pub(super) fn menu_account_pinned(&self, account: &AccountDto) -> bool {
		let Some(routing) = self.accounts.routing.as_ref() else {
			return false;
		};
		let fixed =
			matches!(&routing.mode,AccountSelectionModeDto::Fixed(id) if id==&account.account_id);
		fixed
			&& self.menu_accounts.projection.as_ref().is_some_and(|(id, revision)| {
				// Keep the last confirmed indicator while controls are disabled. The
				// route may renew this account's credentials before it commits.
				id == &account.account_id
					&& (*revision == account.account_revision || self.accounts.controls_busy())
			})
	}

	pub(super) fn menu_account_projection_pending(&self, account: &AccountDto) -> bool {
		self.menu_accounts.projection_read.as_ref().is_some_and(|read| {
			read.pending
				&& read.account == account.account_id
				&& read.revision == account.account_revision
				&& self.accounts.routing.as_ref().is_some_and(|routing| {
					routing.revision == read.routing
						&& matches!(&routing.mode, AccountSelectionModeDto::Fixed(id) if id == &read.account)
				})
		})
	}

	fn refresh_menu_projection(&mut self, cx: &mut Context<Self>) {
		if self.accounts.controls_busy() {
			// A read during a route change can observe the shared sign-in mid-update.
			self.menu_accounts.projection_read = None;
			return;
		}
		let fixed = self.accounts.routing.as_ref().and_then(|routing| {
			let AccountSelectionModeDto::Fixed(id) = &routing.mode else {
				return None;
			};
			let row = self.accounts.accounts.iter().find(|a| &a.account_id == id)?;
			Some((id, row.account_revision, routing.revision))
		});
		let Some(((account, revision, routing), (profile, generation))) =
			fixed.zip(self.menu_accounts.source.as_ref())
		else {
			self.menu_accounts.projection_read = None;
			self.menu_accounts.projection = None;
			return;
		};
		if self.menu_accounts.projection_read.as_ref().is_some_and(|r| {
			&r.account == account
				&& r.revision == revision
				&& r.routing == routing
				&& r.started.elapsed() < Duration::from_secs(30)
		}) {
			return;
		}
		let account = account.clone();
		let profile = profile.clone();
		let generation = *generation;
		let read = cx.spawn(async move |shell, cx| {
			let result = cx
				.background_executor()
				.spawn(async move {
					let runtime = Builder::new_current_thread().enable_all().build().ok()?;
					runtime.block_on(AccountClient::new(profile).codex_auth_projection()).ok()
				})
				.await;
			let _ = shell.update(cx, |shell, cx| {
				if !matches!(shell.connection, ConnectionView::Online { generation: current, .. } if current == generation)
				{
					shell.menu_accounts.projection_read = None;
					return;
				}
				if shell.accounts.controls_busy() {
					shell.menu_accounts.projection_read = None;
					return;
				}
				if let Some(read) = &mut shell.menu_accounts.projection_read {
					read.pending = false;
				}
				shell.menu_accounts.projection = match result {
					Some(CodexAuthProjectionResult::Current {
						account_id,
						account_revision,
						..
					}) => Some((account_id, account_revision)),
					_ => None,
				};
				cx.notify();
			});
		});
		self.menu_accounts.projection_read = Some(ProjectionRead {
			account,
			revision,
			routing,
			started: Instant::now(),
			pending: true,
			_task: read,
		});
	}

	pub(super) fn poll_menu_accounts(&mut self, cx: &mut Context<Self>) {
		if !self.menu_accounts.visible {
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
			self.menu_accounts.read = None;
			self.menu_accounts.estimates.clear();
			self.menu_accounts.more = false;
			self.menu_accounts.source = self.reset_cards.profile.clone().zip(generation);
			self.menu_accounts.projection = None;
			self.menu_accounts.projection_read = None;
			cx.notify();
		}
		if generation.is_some() {
			self.refresh_visible_emails(EmailScope::Menu, cx);
		}
		self.refresh_menu_projection(cx);
		// On reopen, keep the last estimates for this connection while the read runs.
		if self.menu_accounts.read.is_some() {
			return;
		}
		let Some((profile, generation)) = self.menu_accounts.source.clone() else { return };
		let query_profile = profile.clone();
		self.menu_accounts.read = Some(cx.spawn(async move |shell, cx| {
			let estimates = cx
				.background_executor()
				.spawn(async move {
					let runtime = Builder::new_current_thread().enable_all().build().ok()?;
					runtime.block_on(conversation_estimates::read(query_profile)).ok()
				})
				.await;
			let _ = shell.update(cx, |shell, cx| {
				if shell.menu_accounts.source.as_ref() != Some(&(profile, generation)) {
					return;
				}
				let Some(estimates) = estimates.filter(|estimates| estimates.available) else {
					shell.menu_accounts.estimates.clear();
					shell.menu_accounts.more = false;
					cx.notify();
					return;
				};
				shell.menu_accounts.more = estimates.more_available;
				shell.menu_accounts.estimates = estimates
					.rows
					.into_iter()
					.filter_map(|row| {
						let amount = if let Some(native) = row.native_usd_micros {
							currency(native)
						} else {
							format!(
								"≈ {}{}",
								currency(row.usd_micros?),
								if row.partial { "+" } else { "" }
							)
						};
						Some(MenuEstimate {
							title: row.title,
							account: row.account_id,
							amount,
							api_estimate_hint: row.api_equivalent.then_some(if row.partial {
								"Estimated from API text-token prices. Some usage could not be priced."
							} else {
								"Estimated from API text-token prices."
							}),
						})
					})
					.collect();
				cx.notify();
			});
		}));
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use gpui::TestAppContext;

	#[gpui::test]
	fn estimate_disclosure_reverses_without_moving_the_toggle(cx: &mut TestAppContext) {
		use super::super::menubar_panel::MenuBarPanel;
		use crate::ui_frame::{draw_current_frame, draw_frame};
		use gpui::px;
		use std::{cell::Cell, rc::Rc};
		let (shell, window) =
			cx.add_window_view(|w, cx| Shell::new(w, cx, ConnectionView::Stopped));
		shell.update(window, |s, _| {
			s.menu_accounts.visible = true;
			s.menu_accounts.estimates.push(MenuEstimate {
				title: "Fixture conversation".into(),
				account: None,
				amount: "$0.01".into(),
				api_estimate_hint: None,
			});
		});
		let height = Rc::new(Cell::new(px(0.)));
		let measured = height.clone();
		let canvas = Rc::new(Cell::new(None));
		let allocation = canvas.clone();
		let (_, window) = cx.add_window_view(|_, cx| {
			MenuBarPanel::new(shell.downgrade(), cx).with_layout(Rc::new(move |_, layout| {
				measured.set(layout.size.height);
				allocation.set(Some(layout.window_size(allocation.get())));
			}))
		});
		window.update(draw_current_frame);
		let collapsed = height.get();
		let toggle = window.debug_bounds("menu-estimates").unwrap();
		window.simulate_click(toggle.center(), Default::default());
		window.update(draw_current_frame);
		window.executor().advance_clock(Duration::from_millis(65));
		window.update(draw_frame);
		let opening = height.get();
		let reserved = canvas.get().unwrap();
		assert!(reserved.height > opening, "the native window already fits the expanded content");
		assert!(opening > collapsed, "the menu expands across frames");
		assert_eq!(window.debug_bounds("menu-estimates"), Some(toggle));
		window.simulate_click(toggle.center(), Default::default());
		window.update(draw_current_frame);
		assert!((height.get() - opening).abs() <= px(1.));
		window.executor().advance_clock(Duration::from_millis(65));
		window.update(draw_frame);
		assert!(height.get() > collapsed && height.get() < opening);
		assert_eq!(canvas.get(), Some(reserved), "reversing preserves the drawable");
		window.executor().advance_clock(Duration::from_millis(200));
		window.update(draw_frame);
		assert_eq!(height.get(), collapsed);
		assert_eq!(canvas.get().unwrap().height, collapsed);
		assert_eq!(window.debug_bounds("menu-estimates"), Some(toggle));
	}

	#[gpui::test]
	fn pin_requires_the_shared_sign_in_at_the_routed_revision(cx: &mut TestAppContext) {
		let (shell, window) =
			cx.add_window_view(|w, cx| Shell::new(w, cx, ConnectionView::Stopped));
		shell.update(window, |s, cx| {
			s.set_menu_accounts_visible(true, cx);
			s.visual_accounts_and_health();
			let first = s.accounts.accounts[0].clone();
			let second = s.accounts.accounts[1].clone();
			s.accounts.routing.as_mut().unwrap().mode =
				AccountSelectionModeDto::Fixed(first.account_id.clone());
			assert!(!s.menu_account_pinned(&first));
			s.menu_accounts.projection = Some((first.account_id.clone(), first.account_revision));
			assert!(s.menu_account_pinned(&first));
			assert!(!s.menu_account_pinned(&second));
			s.accounts.command = crate::accounts::AccountCommandState::AwaitingResult;
			s.refresh_menu_projection(cx);
			assert!(s.menu_account_pinned(&first), "routing preserves the confirmed pin");
			let mut renewed = first.clone();
			renewed.account_revision.0 += 1;
			assert!(s.menu_account_pinned(&renewed), "renewal during routing keeps the indicator");
			s.accounts.command = crate::accounts::AccountCommandState::Idle;
			assert!(!s.menu_account_pinned(&renewed), "once enabled, the pin requires exact proof");
			let routing = s.accounts.routing.as_mut().unwrap();
			routing.mode = AccountSelectionModeDto::Fixed(second.account_id.clone());
			routing.revision.0 += 1;
			s.menu_accounts.projection_read = Some(ProjectionRead {
				account: second.account_id.clone(),
				revision: second.account_revision,
				routing: routing.revision,
				started: Instant::now(),
				pending: true,
				_task: Task::ready(()),
			});
			assert!(!s.menu_account_pinned(&first));
			assert!(!s.menu_account_projection_pending(&first));
			assert!(!s.menu_account_pinned(&second));
			assert!(s.menu_account_projection_pending(&second));
			s.menu_accounts.projection_read.as_mut().unwrap().pending = false;
			s.menu_accounts.projection = Some((second.account_id.clone(), second.account_revision));
			assert!(s.menu_account_pinned(&second));
			assert!(!s.menu_account_projection_pending(&second));
			let mut revised = second;
			revised.account_revision.0 += 1;
			assert!(!s.menu_account_pinned(&revised));

			assert_eq!(s.menu_estimate_account_label(&first.account_id), "Account 1");
			assert_eq!(s.menu_account_identity(&first), first.alias.as_str());
			s.toggle_menu_email(cx);
			assert!(s.menu_email_visible());
			assert!(!s.account_emails.visible);
			s.set_menu_accounts_visible(false, cx);
			assert!(!s.menu_email_visible());
			assert!(s.menu_accounts.projection.is_none());
			assert!(s.menu_accounts.read.is_none());
		});
	}
}
