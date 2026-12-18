//! Explicit, in-memory email reveal for the account list.
use std::collections::HashMap;

use gpui::Task;
use tokio::runtime::Builder;

use crate::shell::{AccountDto, AccountProfileResult, Context, EntityId, Shell};
use decodex_protocol::{AccountClient, AccountProfileEmailDto, ClientProfile, EntityRevision};

#[derive(Default)]
pub(super) struct Emails {
	pub(super) visible: bool,
	epoch: u64,
	values: HashMap<EntityId, (EntityRevision, String)>,
	task: Option<Task<()>>,
	requested: Vec<(EntityId, EntityRevision)>,
	profile: Option<ClientProfile>,
}
impl Emails {
	pub(super) fn get(&self, account: &AccountDto) -> Option<String> {
		self.visible
			.then(|| self.values.get(&account.account_id))
			.flatten()
			.filter(|(revision, _)| *revision == account.account_revision)
			.map(|(_, email)| email.clone())
	}

	pub(super) fn toggle(&mut self) {
		self.visible = !self.visible;
		self.epoch = self.epoch.wrapping_add(1);

		self.values.clear();
		self.requested.clear();

		self.profile = None;
		self.task = None;
	}
}
#[derive(Clone, Copy)]
pub(super) enum EmailScope {
	Settings,
	Menu,
}
impl EmailScope {
	fn state(self, shell: &Shell) -> &Emails {
		match self {
			Self::Settings => &shell.account_emails,
			Self::Menu => &shell.menu_accounts.emails,
		}
	}

	fn state_mut(self, shell: &mut Shell) -> &mut Emails {
		match self {
			Self::Settings => &mut shell.account_emails,
			Self::Menu => &mut shell.menu_accounts.emails,
		}
	}
}

impl Shell {
	pub(super) fn toggle_account_emails(&mut self, cx: &mut Context<Self>) {
		self.account_emails.toggle();
		self.refresh_visible_emails(EmailScope::Settings, cx);
		cx.notify();
	}

	pub(super) fn refresh_visible_emails(&mut self, scope: EmailScope, cx: &mut Context<Self>) {
		let state = scope.state(self);

		if !state.visible {
			return;
		}

		let profile = self.reset_cards.profile.as_ref();

		if state.profile.as_ref() == profile
			&& state.requested.iter().map(|(id, rev)| (id, *rev)).eq(self
				.accounts
				.accounts
				.iter()
				.map(|a| (&a.account_id, a.account_revision)))
		{
			return;
		}

		let profile = profile.cloned();
		let accounts: Vec<_> = self
			.accounts
			.accounts
			.iter()
			.map(|a| (a.account_id.clone(), a.account_revision))
			.collect();
		let state = scope.state_mut(self);

		state.task = None;
		state.epoch = state.epoch.wrapping_add(1);

		let epoch = state.epoch;

		if state.profile != profile {
			state.values.clear();
		}

		state.profile = profile.clone();
		state.requested = accounts;

		state.values.retain(|id, (revision, _)| {
			state.requested.iter().any(|(current, rev)| id == current && revision == rev)
		});

		let Some(profile) = profile else {
			return;
		};
		let missing: Vec<_> = state
			.requested
			.iter()
			.filter(|(id, _)| !state.values.contains_key(id))
			.cloned()
			.collect();

		if missing.is_empty() {
			return;
		}

		state.task = Some(cx.spawn(async move |shell, cx| {
			for (id, revision) in missing {
				let profile = profile.clone();
				let query_id = id.clone();
				let response = cx
					.background_executor()
					.spawn(async move {
						let runtime = Builder::new_current_thread().enable_all().build().ok()?;

						runtime.block_on(AccountClient::new(profile).profile(query_id, true)).ok()
					})
					.await;

				if shell
					.update(cx, |shell, cx| {
						let state = scope.state_mut(shell);

						if !state.visible || state.epoch != epoch {
							return false;
						}

						let email = match response {
							Some(
								AccountProfileResult::Current(p)
								| AccountProfileResult::Cached { profile: p, .. },
							) => Some(p.email),
							Some(AccountProfileResult::Unavailable { email, .. }) => Some(email),
							None => None,
						};

						if let Some(AccountProfileEmailDto::Visible(email)) = email {
							state.values.insert(id, (revision, email.as_str().into()));
							cx.notify();
						}

						true
					})
					.ok()
					!= Some(true)
				{
					break;
				}
			}
		}));
	}
}
#[cfg(test)]
mod tests {
	use crate::shell::account_identity::{Emails, EntityId, EntityRevision};

	#[test]
	fn hide_discards_revealed_addresses_and_invalidates_pending_reads() {
		let mut state = Emails::default();

		state.toggle();

		let epoch = state.epoch;

		state.values.insert(
			EntityId::new("account").unwrap(),
			(EntityRevision(1), "fixture@example.invalid".into()),
		);
		state.toggle();

		assert!(!state.visible);
		assert!(state.values.is_empty());
		assert_ne!(state.epoch, epoch);
	}
}
