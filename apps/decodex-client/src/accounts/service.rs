//! Account reads and effects stay on the local service. The view owns only transient UI state.
use std::{
	collections::{HashMap, HashSet},
	sync::Arc,
	time::{Duration, Instant},
};

use futures_util::{StreamExt as _, stream};
use nsh_core::prelude::{self, Owner, Signal, Stored};
use tokio::sync::Notify;

use crate::{
	accounts::{
		activity,
		activity::Receipt,
		cards::{Confirmation, Submission},
		notice,
	},
	feedback::{Feedback, Tone},
	menu,
};
use decodex_protocol::{
	AccountClient, AccountCommandRejectionDto, AccountCommandResponse, AccountDto,
	AccountLoginStatus, AccountProfileEmailDto, AccountProfileResult, AccountRoutingControlDto,
	AccountsResult, ClientFailure, ClientProfile, CodexAuthProjectionResult, CommandError,
	CommandPayload, DeferredCodexAccountSwitchDto, DeferredCodexAccountSwitchState,
	DesktopSettingsDto, EntityId, EntityRevision, IdempotencyKey, ResetCardClient,
	ResetCardDescriptorDto, ResetCardInventoryResult, ResetCardOperationResult, Sha256Digest,
};

type AccountSnapshot = (
	Result<AccountsResult, ClientFailure>,
	Result<CodexAuthProjectionResult, ClientFailure>,
	Result<Option<DeferredCodexAccountSwitchDto>, ClientFailure>,
	Result<decodex_protocol::DesktopSettingsResult, ClientFailure>,
);

pub(crate) const IDENTITY_ERROR: &str = "Could not start the account change. Try again.";

#[derive(Clone, PartialEq)]
pub(crate) enum Review {
	Remove,
	Replace { source: String, confirmation: Sha256Digest },
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum Surface {
	Settings,
	Menu,
}

/// A lost reply does not justify a second request. Match a later service read instead.
#[derive(Clone, PartialEq)]
pub(crate) enum UnconfirmedSwitch {
	Requested { target: EntityId, key: IdempotencyKey },
	Cancelled(IdempotencyKey),
}
impl UnconfirmedSwitch {
	fn confirmed(&self, state: &State) -> bool {
		match self {
			Self::Requested { target, key } =>
				state.pending.as_ref().is_some_and(|pending| {
					&pending.account_id == target && &pending.request_id == key
				}) || state.current.as_ref().is_some_and(|(id, rev)| {
					id == target
						&& state
							.accounts
							.iter()
							.any(|a| &a.account_id == id && a.account_revision == *rev)
				}),
			Self::Cancelled(key) =>
				state.switches_available
					&& state.pending.as_ref().is_none_or(|p| &p.request_id != key),
		}
	}
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ListError {
	Offline,
	Stale,
	Unavailable,
	Refused,
}
impl ListError {
	fn read_failed(error: ClientFailure, cached: bool) -> Self {
		match error {
			ClientFailure::ProtocolViolation | ClientFailure::ProtocolMalformed => Self::Refused,
			ClientFailure::ProtocolTimeout | ClientFailure::ProtocolBackpressure if cached =>
				Self::Stale,
			ClientFailure::ProtocolTimeout | ClientFailure::ProtocolBackpressure =>
				Self::Unavailable,
			_ => Self::Offline,
		}
	}
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Load {
	#[default]
	Loading,
	Ready,
	Failed(ListError),
}

#[derive(Clone, Default, PartialEq)]
pub(crate) struct Details {
	pub profile: Option<AccountProfileResult>,
	pub activity_read_failed: bool,
	pub cards: Option<ResetCardInventoryResult>,
	pub receipt: Receipt,
	pub waiting_since: Option<Instant>,
	pub submission: Option<Submission>,
	pub refused: Option<ResetCardDescriptorDto>,
}

#[derive(Clone, Default, PartialEq)]
pub(crate) struct State {
	pub load: Load,
	pub busy: bool,
	pub readback: bool,
	pub login: Option<AccountLoginStatus>,
	pub cancelling: bool,
	pub message: Option<Feedback>,
	pub target: Option<EntityId>,
	pub accounts: Vec<AccountDto>,
	pub weekly: Option<DesktopSettingsDto>,
	pub routing: Option<AccountRoutingControlDto>,
	pub current: Option<(EntityId, EntityRevision)>,
	pub pending: Option<DeferredCodexAccountSwitchDto>,
	pub switches_available: bool,
	pub unconfirmed_switch: Option<UnconfirmedSwitch>,
	pub emails: Option<Surface>,
	pub expanded: HashSet<EntityId>,
	pub details: HashMap<EntityId, Details>,
	pub review_deadline: Option<Instant>,
	pub review: Option<(EntityId, EntityRevision, Review)>,
	pub show_login_choices: bool,
	pub opening_menu: bool,
}
impl State {
	// Deferred switches and card receipts can settle before a quota observation changes.
	fn needs_refresh(&self) -> bool {
		self.pending.as_ref().is_some_and(|p| {
			matches!(
				p.state,
				DeferredCodexAccountSwitchState::Waiting
					| DeferredCodexAccountSwitchState::Applying
			)
		}) || self.details.iter().any(|(id, d)| {
			d.checking_reset()
				|| matches!(d.receipt.state(), Some(ResetCardOperationResult::Prepared))
				|| self.expanded.contains(id)
					&& (d.warming(Instant::now()) || d.observing_activity())
		})
	}

	fn hide_emails(&mut self) {
		self.emails = None;
		self.show_login_choices = false;
		self.review = None;

		for details in self.details.values_mut() {
			if let Some(activity) = &mut details.profile {
				let email = match activity {
					AccountProfileResult::Cached { profile, .. }
					| AccountProfileResult::Current(profile) => &mut profile.email,
					AccountProfileResult::Unavailable { email, .. } => email,
				};

				*email = AccountProfileEmailDto::Redacted;
			}
		}
	}

	pub fn review_for(&self, row: &AccountDto) -> Option<&Review> {
		if self.review_deadline.is_some_and(|deadline| Instant::now() >= deadline) {
			return None;
		}

		self.review
			.as_ref()
			.filter(|(id, rev, _)| id == &row.account_id && *rev == row.account_revision)
			.map(|(_, _, review)| review)
	}

	pub fn switch_for(&self, id: &EntityId) -> Option<DeferredCodexAccountSwitchState> {
		self.pending.as_ref().filter(|p| &p.account_id == id).map(|p| p.state)
	}
}

/// Listeners can be replaced while an effect is running. Keep the tasks on the panel's owner.
#[derive(Clone, Copy)]
pub(crate) struct Controller {
	owner: Owner,
	pub profile: Stored<ClientProfile>,
	pub state: Signal<State>,
	pub(super) armed: Signal<Option<Confirmation>>,
	pub(super) refreshing_activity: Signal<bool>,
	refresh_activity: Stored<Arc<Notify>>,
	generation: Stored<u64>,
}
impl Controller {
	pub(super) fn bind(profile: ClientProfile) -> Self {
		let this = Self {
			owner: Owner::current(),
			profile: prelude::stored(profile),
			state: prelude::signal(State::default()),
			armed: prelude::signal(None),
			refreshing_activity: prelude::signal(false),
			refresh_activity: prelude::stored(Arc::new(Notify::new())),
			generation: prelude::stored(0),
		};

		this.observe_cards();

		this
	}

	pub fn new(profile: ClientProfile) -> Self {
		let this = Self::bind(profile);

		this.reload();

		this.run(async move {
			let mut latest = 0;
			let mut last_change = Instant::now();

			loop {
				let client = AccountClient::new(this.profile.get());
				// Reuse the same long poll. The daemon normally updates every 15 seconds.
				let refresh = last_change.elapsed() >= Duration::from_secs(30)
					&& !this.refreshing_activity.get_untracked()
					&& this.state.with_untracked(|state| {
						!state.accounts.is_empty()
							&& !state.busy
							&& !state.needs_refresh()
							&& menu::activity_visible(!state.expanded.is_empty())
					});

				if refresh {
					last_change = Instant::now();
				}

				let requested = this.refresh_activity.get();
				let observed = crate::background(async move {
					observe_activity(
						&requested,
						refresh,
						client.wait_for_observation(latest),
						client.request_observation_refresh(latest),
					)
					.await
				})
				.await;

				if !matches!(observed, Ok((false, _))) {
					this.refreshing_activity.set(false);

					last_change = Instant::now();
				}

				match observed {
					Ok((_, Ok(notification))) => {
						if notification.generation != latest {
							last_change = Instant::now();
						}

						latest = notification.generation;

						this.reload();
					},
					_ => {
						prelude::timer(Duration::from_secs(3)).await;

						this.reload();
					},
				}
			}
		});

		this
	}

	pub(super) fn retry_activity(self) {
		if self.refreshing_activity.get_untracked()
			|| !self.state.with_untracked(|s| !s.busy && notice::activity_retry_available(s))
		{
			return;
		}

		self.refreshing_activity.set(true);
		self.refresh_activity.with(|requested| requested.notify_one());
	}

	pub fn run(self, task: impl Future<Output = ()> + 'static) {
		self.owner.run(|| {
			drop(prelude::spawn(task));
		});
	}

	fn advance(self) -> u64 {
		self.generation.with(|n| {
			*n += 1;

			*n
		})
	}

	pub fn begin(self, message: &str, target: Option<&EntityId>) -> bool {
		if self.state.with_untracked(|s| s.busy || s.load != Load::Ready) {
			return false;
		}

		// Invalidate every outstanding list and profile read before admitting a mutation.
		self.advance();

		self.state.update(|s| {
			s.busy = true;
			s.unconfirmed_switch = None;
			s.show_login_choices = false;
			s.review = None;
			s.target = target.cloned();
			s.message = Some(Feedback::new(Tone::Info, message));
		});

		true
	}

	pub fn finish(self, message: Option<Feedback>) {
		self.state.update(|s| {
			s.readback = true;
			s.cancelling = false;
			s.login = None;
			s.message = message;
		});

		self.reload();
	}

	pub fn review(self, row: &AccountDto, review: Review) {
		let lifetime = Duration::from_secs(5);
		let deadline =
			(!matches!(review, Review::Replace { .. })).then(|| Instant::now() + lifetime);

		self.state.update(|s| {
			s.review_deadline = deadline;
			s.review = Some((row.account_id.clone(), row.account_revision, review));
			s.message = None;
		});

		if deadline.is_some() {
			self.run(async move {
				prelude::timer(lifetime).await;

				self.state.update(|s| {
					if s.review_deadline == deadline {
						s.review = None;
					}
				});
			});
		}
	}

	pub(super) fn toggle_emails(self, surface: Surface) {
		if self.state.with_untracked(|s| s.emails == Some(surface)) {
			self.hide_emails();
		} else {
			self.state.update(|s| s.emails = Some(surface));

			self.reload();
		}
	}

	pub fn hide_emails(self) {
		if !self.owner.is_live() {
			return;
		}

		let visible = self.state.with_untracked(|s| s.emails.is_some());

		if visible {
			self.advance();
		}

		self.armed.set(None);
		self.state.update(State::hide_emails);

		if visible {
			self.reload();
		}
	}

	pub fn reload(self) {
		if self.state.with_untracked(|s| s.busy && !s.readback) {
			return;
		}

		let generation = self.advance();
		let profile = self.profile.get();

		self.run(async move {
			let client = AccountClient::new(profile.clone());
			let result = crate::background(async move {
				// Once a deferred request disappears, both the sign-in and account revisions
				// must come from after that change. A live request keeps the next refresh armed.
				let pending = client.deferred_codex_account_switch().await;
				let (accounts, current, weekly) = tokio::join!(
					client.list(),
					client.codex_auth_projection(),
					client.desktop_settings()
				);

				(accounts, current, pending, weekly)
			})
			.await;

			if !self.apply_snapshot(generation, result) {
				return;
			}

			self.reload_details(profile, generation).await;

			if self.generation.get() == generation
				&& self.state.with_untracked(State::needs_refresh)
			{
				prelude::timer(Duration::from_secs(2)).await;

				if self.generation.get() == generation {
					self.reload();
				}
			}
		});
	}

	fn apply_snapshot(self, generation: u64, result: Result<AccountSnapshot, String>) -> bool {
		if self.generation.get() != generation {
			return false;
		}

		let Ok((Ok(AccountsResult::Available { mut accounts, routing }), current, pending, weekly)) =
			result
		else {
			self.state.update(|s| {
				s.load = Load::Failed(match result {
					Ok((Err(error), ..)) => ListError::read_failed(error, !s.accounts.is_empty()),
					_ => ListError::Unavailable,
				});
				s.readback = false;
				s.busy = false;
				s.current = None;
				s.review = None;
				s.emails = None;

				s.details.clear();
			});

			return false;
		};

		if let Some(order) = &routing {
			accounts.sort_by_key(|a| order.order.iter().position(|id| id == &a.account_id));
		}

		self.state.update(|s| {
			s.load = Load::Ready;
			s.readback = false;
			s.busy = false;
			s.current = match current {
				Ok(CodexAuthProjectionResult::Current { account_id, account_revision, .. }) =>
					Some((account_id, account_revision)),
				_ => None,
			};
			s.switches_available = pending.is_ok();
			s.pending = pending.ok().flatten();
			s.weekly = match weekly {
				Ok(decodex_protocol::DesktopSettingsResult::Available(settings)) => Some(settings),
				_ => None,
			};
			s.routing = routing;

			s.expanded.retain(|id| accounts.iter().any(|a| &a.account_id == id));

			s.details.retain(|id, _| {
				let before = s.accounts.iter().find(|a| &a.account_id == id);

				before.is_some_and(|old| {
					accounts
						.iter()
						.any(|a| &a.account_id == id && a.account_revision == old.account_revision)
				})
			});

			if let Some((id, revision, _)) = &s.review
				&& !accounts.iter().any(|a| &a.account_id == id && a.account_revision == *revision)
			{
				s.review = None;
			}

			s.accounts = accounts;

			if s.unconfirmed_switch.as_ref().is_some_and(|command| command.confirmed(s)) {
				s.unconfirmed_switch = None;
				s.message = None;
			}
		});

		true
	}

	async fn reload_details(self, profile: ClientProfile, generation: u64) {
		let snapshot = self.state.get_untracked();
		let details = crate::background(async move {
			// Recover pending requests even when all rows start closed.
			let saved = activity::saved_resets();
			let accounts = snapshot.accounts.into_iter().map(|a| {
				let journal = saved.as_ref();
				let previous = snapshot.details.get(&a.account_id);
				let expanded = snapshot.expanded.contains(&a.account_id)
					|| previous.is_some_and(Details::checking_reset);
				let check_latest = expanded
					|| previous.is_some_and(|d| {
						matches!(d.receipt.state(), Some(ResetCardOperationResult::Prepared))
					});
				let profile = profile.clone();

				async move {
					let id = &a.account_id;
					let client = AccountClient::new(profile.clone());
					let cards = ResetCardClient::new(profile.clone());
					let (activity, inventory, (receipt, key)) = tokio::join!(
						client.profile(id.clone(), snapshot.emails.is_some()),
						async { if expanded { cards.list(id.clone()).await.ok() } else { None } },
						activity::previous_reset(&profile, id, journal, check_latest)
					);
					let mut next = Details { cards: inventory, receipt, ..Default::default() };

					next.read_activity(&a, activity, previous);

					(a.account_id, next, key)
				}
			});

			stream::iter(accounts).buffer_unordered(4).collect::<Vec<_>>().await
		})
		.await;

		if self.generation.get() == generation
			&& let Ok(details) = details
		{
			self.state.update(|s| {
				s.opening_menu = false;

				let now = Instant::now();

				for (id, mut next, key) in details {
					let previous = s.details.get(&id);

					next.observe(previous, now);
					next.reconcile(previous, key.as_ref(), now);
					s.details.insert(id, next);
				}
			});
		}
	}

	pub fn execute(self, payload: CommandPayload, revision: Option<EntityRevision>) {
		let Ok(key) = command_key() else {
			self.state.update(|s| {
				s.target = None;
				s.message = Some(Feedback::new(Tone::Error, IDENTITY_ERROR));
			});

			return;
		};
		let target = match &payload {
			CommandPayload::SetAccountEnabled { account_id, .. }
			| CommandPayload::LogoutAccount { account_id, .. }
			| CommandPayload::SwitchCodexAccount { account_id, .. }
			| CommandPayload::DeferCodexAccountSwitch { account_id }
			| CommandPayload::CancelDeferredCodexAccountSwitch { account_id, .. } => Some(account_id),
			_ => None,
		};

		if !self.begin("Updating accounts…", target) {
			return;
		}

		let unconfirmed = match &payload {
			CommandPayload::DeferCodexAccountSwitch { account_id } =>
				Some(UnconfirmedSwitch::Requested { target: account_id.clone(), key: key.clone() }),
			CommandPayload::CancelDeferredCodexAccountSwitch { request_id, .. } =>
				Some(UnconfirmedSwitch::Cancelled(request_id.clone())),
			_ => None,
		};
		let target = match &payload {
			CommandPayload::SwitchCodexAccount { account_id, .. } => Some(account_id.clone()),
			_ => None,
		};
		let client = AccountClient::new(self.profile.get());

		self.run(async move {
			let result =
				crate::background(async move { client.execute(payload, revision, key).await })
					.await;
			let message = match result {
				Ok(Ok(AccountCommandResponse::Applied { .. })) => None,
				Ok(Ok(AccountCommandResponse::Rejected {
					error:
						CommandError::SharedLoginReplacementRequired { source_label, confirmation },
				})) => {
					if let Some(row) = self
						.state
						.get_untracked()
						.accounts
						.iter()
						.find(|a| Some(&a.account_id) == target.as_ref())
					{
						self.review(
							row,
							Review::Replace {
								source: source_label.as_str().to_owned(),
								confirmation,
							},
						);
					}

					None
				},
				Ok(Ok(AccountCommandResponse::Rejected {
					error: CommandError::AccountCommandRejected { rejection, .. },
				})) => Some(Feedback::new(Tone::Error, account_rejection_label(rejection))),
				Ok(Ok(AccountCommandResponse::Rejected { .. })) => Some(Feedback::new(
					Tone::Error,
					"The account changed. Check the current account before trying again.",
				)),
				Ok(Err(_)) => Some(Feedback::new(
					Tone::Error,
					"Could not send the change. Check the local service and try again.",
				)),
				_ => {
					self.state.update(|s| s.unconfirmed_switch = unconfirmed);

					Some(Feedback::new(
						Tone::Warning,
						"The change is unconfirmed. Check Accounts before trying again.",
					))
				},
			};

			self.finish(message);
		});
	}

	pub fn move_to(self, from: &EntityId, to: &EntityId, revision: EntityRevision) {
		let Some(mut routing) = self.state.with_untracked(|s| s.routing.clone()) else { return };

		if routing.revision != revision || from == to {
			return;
		}

		let Some(source) = routing.order.iter().position(|id| id == from) else { return };
		let Some(target) = routing.order.iter().position(|id| id == to) else { return };
		let moved = routing.order.remove(source);

		routing.order.insert(target, moved);
		self.execute(CommandPayload::SetAccountOrder { order: routing.order }, Some(revision));
	}

	pub fn toggle_switch(self, account_id: EntityId) {
		let pending = self.state.with_untracked(|s| s.pending.clone());

		if let Some(payload) = switch_command(account_id, pending) {
			self.execute(payload, None);
		}
	}
}

pub(crate) fn identity() -> Result<EntityId, &'static str> {
	EntityId::new(crate::request_id()).map_err(|_| IDENTITY_ERROR)
}

pub(crate) fn command_key() -> Result<IdempotencyKey, &'static str> {
	IdempotencyKey::new(format!("accounts/{}", identity()?.as_str())).map_err(|_| IDENTITY_ERROR)
}

pub(crate) fn account_rejection_label(rejection: AccountCommandRejectionDto) -> &'static str {
	match rejection {
		AccountCommandRejectionDto::UnsupportedPlan =>
			"The previous account change was declined. Try again.",
		AccountCommandRejectionDto::CodexIsRunning => "Quit ChatGPT or Codex, then switch again.",
		AccountCommandRejectionDto::OperationUnsettled =>
			"An account change is in progress. Try again shortly.",
		AccountCommandRejectionDto::AccountDisabled => "Enable this account first.",
		AccountCommandRejectionDto::CredentialMissing => "No saved sign-in. Sign in again.",
		AccountCommandRejectionDto::CredentialNeedsLogin => "Sign in again.",
		AccountCommandRejectionDto::CredentialRefreshRejected =>
			"Sign-in refresh rejected. Sign in again.",
		AccountCommandRejectionDto::CredentialRefreshUnavailable =>
			"Sign-in refresh unavailable. Try later.",
		AccountCommandRejectionDto::AuthSourceAccountUnknown =>
			"Import the current Codex sign-in before switching accounts.",
		AccountCommandRejectionDto::AuthCredentialConflict =>
			"The current Codex sign-in differs from the saved one. Reconnect the current account before switching.",
		AccountCommandRejectionDto::AuthFileUnreadable => "Could not read Codex sign-in.",
		AccountCommandRejectionDto::AuthFileChanged => "Codex sign-in changed. Switch again.",
		AccountCommandRejectionDto::AuthWriteFailed => "Could not save the Codex sign-in.",
		AccountCommandRejectionDto::AuthReadbackMismatch =>
			"Codex sign-in mismatch after switching.",
		_ => "Account change rejected. Reopen Accounts before retrying.",
	}
}

fn switch_command(
	account_id: EntityId,
	pending: Option<DeferredCodexAccountSwitchDto>,
) -> Option<CommandPayload> {
	Some(match pending {
		Some(p) if p.state == DeferredCodexAccountSwitchState::Applying => return None,
		Some(p) if p.account_id == account_id => match p.state {
			DeferredCodexAccountSwitchState::Waiting =>
				CommandPayload::CancelDeferredCodexAccountSwitch {
					account_id,
					request_id: p.request_id,
				},
			DeferredCodexAccountSwitchState::Blocked {
				reason: AccountCommandRejectionDto::AuthSourceAccountUnknown,
			} => CommandPayload::SwitchCodexAccount { account_id, replace_shared_login: None },
			_ => CommandPayload::DeferCodexAccountSwitch { account_id },
		},
		_ => CommandPayload::DeferCodexAccountSwitch { account_id },
	})
}

// A manual retry wakes an idle observation or joins a scheduled refresh. Only
// an explicit request owns the busy state on the two account surfaces.
async fn observe_activity<T>(
	requested: &Notify,
	automatic: bool,
	wait: impl Future<Output = T>,
	refresh: impl Future<Output = T>,
) -> (bool, T) {
	tokio::pin!(refresh);

	tokio::select! {
		biased;

		() = requested.notified() => (true, refresh.await),
		result = &mut refresh, if automatic => (false, result),
		result = wait, if !automatic => (false, result),
	}
}

#[cfg(test)]
mod tests {
	use std::{cell::Cell, future};

	use nsh_core::{
		ApproxTextEngine, Core, MountBatch, MountItem,
		element::Root,
		prelude::{self, Accessible as _, Interactive as _, ParentElement as _},
	};
	use tokio::sync::oneshot;

	use crate::accounts::{
		self,
		activity::Receipt,
		cards::checks,
		service::{
			self, AccountCommandRejectionDto, AccountProfileResult, AccountSnapshot,
			AccountsResult, ClientProfile, CodexAuthProjectionResult, CommandPayload, Controller,
			DeferredCodexAccountSwitchDto, DeferredCodexAccountSwitchState, Details, EntityId,
			EntityRevision, IdempotencyKey, ListError, Notify, ResetCardOperationResult,
			Sha256Digest, State, Surface, UnconfirmedSwitch,
		},
	};
	use decodex_core::{DecodexClientConfig, DecodexRoot};
	use decodex_protocol::{
		AccountProfileEmailDto, AccountProfileErrorDto, ClientFailure, DesktopSettingsResult,
		WireText,
	};

	#[test]
	fn account_read_errors_distinguish_reconnecting_from_retrying_the_list() {
		for cached in [true, false] {
			assert_eq!(
				ListError::read_failed(ClientFailure::ProtocolDisconnected, cached),
				ListError::Offline
			);
			assert_eq!(
				ListError::read_failed(ClientFailure::ProtocolMalformed, cached),
				ListError::Refused
			);
		}

		assert_eq!(ListError::read_failed(ClientFailure::ProtocolTimeout, true), ListError::Stale);
		assert_eq!(
			ListError::read_failed(ClientFailure::ProtocolTimeout, false),
			ListError::Unavailable
		);
	}

	#[test]
	fn closing_a_surface_also_clears_email_from_unavailable_profiles() {
		let id = EntityId::new("10000000-0000-4000-8000-000000000001").expect("account");
		let mut state = State { emails: Some(Surface::Menu), ..Default::default() };
		let detail = Details {
			profile: Some(AccountProfileResult::Unavailable {
				error: AccountProfileErrorDto::ObservationPending,
				email: AccountProfileEmailDto::Visible(
					WireText::new("test@example.invalid").expect("email"),
				),
				plan_type: None,
			}),
			..Default::default()
		};

		state.details.insert(id.clone(), detail);
		state.hide_emails();

		assert!(state.emails.is_none());
		assert!(matches!(
			state.details[&id].profile,
			Some(AccountProfileResult::Unavailable { email: AccountProfileEmailDto::Redacted, .. })
		));
	}

	#[test]
	fn a_pending_reset_keeps_checking_after_the_row_closes() {
		let id = EntityId::new("north").unwrap();
		let card = decodex_protocol::ResetCardDescriptorDto::new(1, 2).unwrap();
		let mut state = State::default();

		state.details.insert(
			id.clone(),
			Details {
				receipt: Receipt::Known(card, ResetCardOperationResult::Prepared),
				..Default::default()
			},
		);

		assert!(state.expanded.is_empty());
		assert!(state.needs_refresh());

		state.details.get_mut(&id).unwrap().receipt = Receipt::Idle;

		assert!(!state.needs_refresh());
	}

	#[test]
	fn the_open_menu_replaces_waiting_with_the_confirmed_account_and_ignores_late_reads() {
		fn snapshot(
			pending: Option<DeferredCodexAccountSwitchState>,
			revision: Option<u64>,
		) -> AccountSnapshot {
			let (mut row, _) = checks::inventory(0);
			let pending = pending.map(|state| DeferredCodexAccountSwitchDto {
				account_id: row.account_id.clone(),
				request_id: IdempotencyKey::new("switch").unwrap(),
				state,
			});
			let current = match revision {
				Some(revision) => {
					row.account_revision = EntityRevision(revision);

					CodexAuthProjectionResult::Current {
						account_id: row.account_id.clone(),
						account_revision: row.account_revision,
						projection_digest: Sha256Digest::new("a".repeat(64)).unwrap(),
					}
				},
				None => CodexAuthProjectionResult::Unavailable,
			};

			(
				Ok(AccountsResult::Available { accounts: vec![row], routing: None }),
				Ok(current),
				Ok(pending),
				Ok(DesktopSettingsResult::Unavailable),
			)
		}

		#[prelude::component]
		fn OpenMenu() -> impl prelude::IntoElement {
			let home = tempfile::TempDir::new_in("/private/tmp").unwrap();
			let root = DecodexRoot::from_home(home.path()).unwrap();

			DecodexClientConfig::load_or_initialize_local(&root.paths()).unwrap();

			let c = Controller::bind(ClientProfile::load(root.as_path(), None).unwrap());

			prelude::cleanup(move || drop(home));

			assert!(c.apply_snapshot(
				c.advance(),
				Ok(snapshot(Some(DeferredCodexAccountSwitchState::Waiting), None))
			));
			assert!(c.state.with_untracked(State::needs_refresh));

			let earlier = c.advance();

			prelude::view()
				.child(accounts::rows(c, true))
				.child(prelude::view().label("Complete").on_press(move || {
					assert!(c.apply_snapshot(c.advance(), Ok(snapshot(None, Some(2)))));
					assert!(!c.apply_snapshot(
						earlier,
						Ok(snapshot(Some(DeferredCodexAccountSwitchState::Applying), None))
					));
					assert!(!c.state.with_untracked(State::needs_refresh));
				}))
				.child(prelude::view().label("Reject").on_press(move || {
					let blocked = DeferredCodexAccountSwitchState::Blocked {
						reason: AccountCommandRejectionDto::AuthWriteFailed,
					};

					assert!(c.apply_snapshot(c.advance(), Ok(snapshot(Some(blocked), None))));
					assert!(!c.state.with_untracked(State::needs_refresh));
					assert!(c.state.with_untracked(|s| s.current.is_none()));
				}))
		}

		let mut core =
			Core::new(ApproxTextEngine, prelude::size(prelude::px(288.), prelude::px(420.)));

		core.mount_root(&Root::of::<OpenMenu>());

		let button = |batch: &MountBatch, label: &str| {
			batch.items.iter().find_map(|item| match item {
				MountItem::ViewProps { id, props }
					if props.accessibility.label.as_deref() == Some(label) =>
					Some(*id),
				_ => None,
			})
		};
		let first = core.commit().unwrap();

		assert!(button(&first, "Cancel Codex account switch").is_some());

		let mut send = |name| {
			let id = button(&first, name).unwrap();

			assert!(core.component_event(
				id,
				prelude::EventKind::Press,
				&prelude::EventPayload::None
			));

			core.commit().unwrap()
		};
		let settled = send("Complete");

		assert!(button(&settled, "Current Codex account").is_some());
		assert!(button(&settled, "Cancel Codex account switch").is_none());

		let rejected = send("Reject");

		assert!(button(&rejected, "Account status").is_some());
		assert!(button(&rejected, "Switch Codex to this account").is_some());
	}

	#[test]
	fn switching_can_only_cancel_the_exact_waiting_request() {
		let request_id = IdempotencyKey::new("test-switch").expect("request key");
		let id = EntityId::new("10000000-0000-4000-8000-000000000001").expect("target");
		let other = EntityId::new("10000000-0000-4000-8000-000000000002").expect("other");
		let switch = |state| {
			Some(DeferredCodexAccountSwitchDto {
				request_id: request_id.clone(),
				account_id: id.clone(),
				state,
			})
		};
		let waiting = switch(DeferredCodexAccountSwitchState::Waiting);
		let mut state =
			State { pending: waiting.clone(), switches_available: true, ..Default::default() };
		let receipt = UnconfirmedSwitch::Requested { target: id.clone(), key: request_id.clone() };
		let cancel = UnconfirmedSwitch::Cancelled(request_id.clone());

		assert!(receipt.confirmed(&state));
		assert!(!cancel.confirmed(&state));

		state.pending = None;

		assert!(!receipt.confirmed(&state));
		assert!(cancel.confirmed(&state));

		state.switches_available = false;

		assert!(!cancel.confirmed(&state));
		assert!(matches!(service::switch_command(id.clone(), waiting.clone()), Some(
            CommandPayload::CancelDeferredCodexAccountSwitch { request_id: exact, account_id }
        ) if exact == request_id && account_id == id));
		assert!(
			matches!(service::switch_command(other.clone(), waiting), Some(CommandPayload::DeferCodexAccountSwitch { account_id }) if account_id == other)
		);
		assert!(
			service::switch_command(other, switch(DeferredCodexAccountSwitchState::Applying))
				.is_none()
		);

		let review = switch(DeferredCodexAccountSwitchState::Blocked {
			reason: AccountCommandRejectionDto::AuthSourceAccountUnknown,
		});

		assert!(matches!(
			service::switch_command(id, review),
			Some(CommandPayload::SwitchCodexAccount { replace_shared_login: None, .. })
		));
	}

	#[tokio::test]
	async fn a_retry_wakes_the_wait_and_shares_a_refresh_already_in_progress() {
		let request = Notify::new();

		for automatic in [false, true] {
			let started = Cell::new(0);
			let (send, receive) = oneshot::channel();
			let refresh = async {
				started.set(started.get() + 1);

				receive.await.unwrap()
			};
			let observation =
				service::observe_activity(&request, automatic, future::pending(), refresh);

			tokio::pin!(observation);

			assert!(futures_util::poll!(&mut observation).is_pending());
			assert_eq!(started.get(), i32::from(automatic));

			request.notify_one();
			send.send(12).unwrap();

			assert_eq!(observation.await, (true, 12));
			assert_eq!(started.get(), 1);
		}

		assert_eq!(
			service::observe_activity(&request, false, async { 13 }, future::pending()).await,
			(false, 13)
		);
	}
}
