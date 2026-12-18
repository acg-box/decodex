//! Presentation-neutral ownership of the bounded GPUI account-pool surface.

use std::{
	process,
	sync::{
		Arc, Mutex, MutexGuard, PoisonError,
		atomic::{AtomicU64, Ordering},
	},
	time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use sha2::{Digest, Sha256};
use tokio::sync::Notify;

use decodex_protocol::{
	AccountCommandRejectionDto, AccountDto, AccountRoutingControlDto, AccountSelectionModeDto,
	AccountsResult, CURRENT_VERSION, CausationId, ClientCommandId, CommandEnvelope, CommandError,
	CommandOutcome, CommandPayload, CommandReceipt, CommandResultEnvelope, CorrelationId, Cursor,
	DeferredCodexAccountSwitchDto, DeferredCodexAccountSwitchState, EntityId, EntityRevision,
	EventEnvelope, EventPayload, IdempotencyKey, QueryEnvelope, QueryId, QueryPayload,
	QueryResultEnvelope, QueryResultPayload, ReceiptDisposition, ResultPayload, ServerId,
	Sha256Digest, WireText,
};

const CODEX_SWITCH_TIMEOUT: Duration = Duration::from_secs(30);

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SharedLoginReplacement {
	pub(crate) target: EntityId,
	pub(crate) source_label: WireText,
	pub(crate) confirmation: Sha256Digest,
}

/// The service confirmed the shared Codex sign-in for this account.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ConfirmedCodexAccount {
	pub(crate) account_id: EntityId,
	pub(crate) account_revision: EntityRevision,
	pub(crate) confirmed_at: Instant,
}

/// Current bounded state rendered by the Accounts destination.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct AccountsSnapshot {
	pub(crate) load: AccountsLoadState,
	pub(crate) command: AccountCommandState,
	pub(crate) accounts: Vec<AccountDto>,
	pub(crate) routing: Option<AccountRoutingControlDto>,
	pub(crate) rejection: Option<AccountCommandRejectionDto>,
	pub(crate) replacement: Option<SharedLoginReplacement>,
	pub(crate) can_manage: bool,
	pub(crate) can_switch_codex: bool,
	pub(crate) codex_switch_success_alias: Option<String>,
	pub(crate) confirmed_codex_account: Option<ConfirmedCodexAccount>,
	pub(crate) pending_codex_switch: Option<EntityId>,
	pub(crate) deferred_codex_switch: Option<DeferredCodexAccountSwitchDto>,
	pub(crate) codex_switch_event: Option<Cursor>,
}
impl AccountsSnapshot {
	pub(crate) fn codex_switch_pending(&self, account_id: &EntityId) -> bool {
		self.pending_codex_switch.as_ref() == Some(account_id)
	}

	pub(crate) fn deferred_switch_for(
		&self,
		account_id: &EntityId,
	) -> Option<&DeferredCodexAccountSwitchState> {
		self.deferred_codex_switch
			.as_ref()
			.filter(|pending| &pending.account_id == account_id)
			.map(|pending| &pending.state)
	}

	/// Short-lived serialization/readback is not a loss of account capability.
	pub(crate) fn controls_busy(&self) -> bool {
		matches!(self.command, AccountCommandState::Sending | AccountCommandState::AwaitingResult)
			|| (self.load == AccountsLoadState::Loading
				&& !self.accounts.is_empty()
				&& !matches!(
					self.command,
					AccountCommandState::OutcomeUnknown
						| AccountCommandState::CodexSwitchUnconfirmed
						| AccountCommandState::Refused
				))
	}
}

/// Cloneable account-pool controller. It owns no transport or credential authority.
#[derive(Clone)]
pub(crate) struct AccountsController {
	inner: Arc<AccountsInner>,
}
impl AccountsController {
	pub(crate) fn production() -> Self {
		Self {
			inner: Arc::new(AccountsInner {
				state: Mutex::new(State::new()),
				notify: Notify::new(),
			}),
		}
	}

	pub(crate) fn activate(&self) {
		let mut state = self.lock();

		if state.active {
			return;
		}

		state.active = true;
		state.ever_activated = true;

		let queued = state.queue_list();

		if state.session.is_none() {
			state.load = AccountsLoadState::Offline;
		}

		drop(state);

		if queued {
			self.inner.notify.notify_one();
		}
	}

	pub(crate) fn deactivate(&self) {
		self.lock().active = false;
	}

	pub(crate) fn refresh(&self) -> bool {
		let mut state = self.lock();
		let queued = state.active && state.queue_list();

		drop(state);

		if queued {
			self.inner.notify.notify_one();
		}

		queued
	}

	pub(crate) fn refresh_observed_accounts(&self) {
		let mut state = self.lock();
		let was_ready = state.load == AccountsLoadState::Ready;

		if state.active
			&& state.pending_command.is_none()
			&& state.in_flight_command.is_none()
			&& state.command != AccountCommandState::OutcomeUnknown
			&& state.queue_list()
		{
			if was_ready {
				state.load = AccountsLoadState::Ready;
			}

			self.inner.notify.notify_one();
		}
	}

	pub(crate) fn snapshot(&self) -> AccountsSnapshot {
		let mut state = self.lock();

		state.expire_codex_switch(Instant::now());

		state.snapshot()
	}

	pub(crate) fn set_enabled(
		&self,
		account_id: &EntityId,
		enabled: bool,
	) -> Result<(), AccountInputError> {
		let mut state = self.lock();
		let account = state
			.accounts
			.iter()
			.find(|account| &account.account_id == account_id)
			.ok_or(AccountInputError::AccountMissing)?;
		let revision = account.account_revision;

		if account.enabled == enabled {
			return Ok(());
		}

		state.queue_command(
			CommandPayload::SetAccountEnabled { account_id: account_id.clone(), enabled },
			Some(revision),
		)?;

		drop(state);

		self.inner.notify.notify_one();

		Ok(())
	}

	pub(crate) fn switch_codex_account(
		&self,
		account_id: &EntityId,
		replace_shared_login: Option<Sha256Digest>,
	) -> Result<(), AccountInputError> {
		let mut state = self.lock();

		if !state.accounts.iter().any(|account| &account.account_id == account_id) {
			return Err(AccountInputError::AccountMissing);
		}

		state.queue_command(
			CommandPayload::SwitchCodexAccount {
				account_id: account_id.clone(),
				replace_shared_login,
			},
			None,
		)?;

		drop(state);

		self.inner.notify.notify_one();

		Ok(())
	}

	pub(crate) fn toggle_deferred_codex_account_switch(
		&self,
		account_id: &EntityId,
	) -> Result<(), AccountInputError> {
		let mut state = self.lock();

		if !state.accounts.iter().any(|account| &account.account_id == account_id) {
			return Err(AccountInputError::AccountMissing);
		}

		let payload = match state.deferred_codex_switch.as_ref() {
			Some(pending) if pending.state == DeferredCodexAccountSwitchState::Applying =>
				return Err(AccountInputError::Busy),
			Some(pending) if &pending.account_id == account_id => match &pending.state {
				DeferredCodexAccountSwitchState::Waiting =>
					CommandPayload::CancelDeferredCodexAccountSwitch {
						account_id: account_id.clone(),
						request_id: pending.request_id.clone(),
					},
				DeferredCodexAccountSwitchState::Blocked {
					reason: AccountCommandRejectionDto::AuthSourceAccountUnknown,
				} => CommandPayload::SwitchCodexAccount {
					account_id: account_id.clone(),
					replace_shared_login: None,
				},
				_ => CommandPayload::DeferCodexAccountSwitch { account_id: account_id.clone() },
			},
			_ => CommandPayload::DeferCodexAccountSwitch { account_id: account_id.clone() },
		};

		state.queue_command(payload, None)?;

		drop(state);

		self.inner.notify.notify_one();

		Ok(())
	}

	/// Resolve an ordered projection read. Outer `None` means the intent query failed.
	pub(crate) fn apply_deferred_codex_account_switch(
		&self,
		generation: u64,
		observed_event: Option<Cursor>,
		pending: Option<Option<DeferredCodexAccountSwitchDto>>,
		current: Option<&EntityId>,
	) -> Option<bool> {
		let mut state = self.lock();

		if state.session.as_ref().is_none_or(|session| session.generation != generation)
			|| state.codex_switch_event != observed_event
			|| state.switch_target().is_some()
		{
			return None;
		}

		let confirmed = state.unconfirmed_deferred_switch.as_ref().is_some_and(|request| {
			let observed = pending.as_ref().and_then(Option::as_ref);

			match request {
				UnconfirmedDeferredSwitch::Requested { request_id, target } =>
					observed.is_some_and(|request| {
						&request.request_id == request_id && &request.account_id == target
					}) || current == Some(target),
				UnconfirmedDeferredSwitch::Cancelled { request_id } =>
					pending.is_some()
						&& observed.is_none_or(|request| &request.request_id != request_id),
			}
		});

		if confirmed {
			state.unconfirmed_deferred_switch = None;
			state.command = AccountCommandState::Accepted;
		}

		if let Some(pending) = pending
			&& state.deferred_codex_switch != pending
		{
			state.deferred_codex_switch = pending;

			return Some(true);
		}

		Some(confirmed)
	}

	pub(crate) fn cancel_shared_login_replacement(&self) {
		let mut state = self.lock();

		if state.replacement.take().is_some() {
			state.command = AccountCommandState::Idle;
		}
	}

	pub(crate) fn logout(&self, account_id: &EntityId) -> Result<(), AccountInputError> {
		let mut state = self.lock();
		let revision = state
			.accounts
			.iter()
			.find(|account| &account.account_id == account_id)
			.map(|account| account.account_revision)
			.ok_or(AccountInputError::AccountMissing)?;
		let operation_id = EntityId::new(canonical_uuid_v4()?)
			.map_err(|_| AccountInputError::IdentityUnavailable)?;

		state.queue_command(
			CommandPayload::LogoutAccount { operation_id, account_id: account_id.clone() },
			Some(revision),
		)?;

		drop(state);

		self.inner.notify.notify_one();

		Ok(())
	}

	pub(crate) fn move_account(
		&self,
		account_id: &EntityId,
		offset: isize,
	) -> Result<(), AccountInputError> {
		let mut state = self.lock();
		let (routing_revision, mut order) = state
			.routing
			.as_ref()
			.map(|routing| (routing.revision, routing.order.clone()))
			.ok_or(AccountInputError::RoutingUnavailable)?;
		let index = order
			.iter()
			.position(|current| current == account_id)
			.ok_or(AccountInputError::AccountMissing)?;
		let Some(target) = index.checked_add_signed(offset) else {
			return Ok(());
		};

		if target >= order.len() {
			return Ok(());
		}

		let moved = order.remove(index);

		order.insert(target, moved);
		state.queue_command(CommandPayload::SetAccountOrder { order }, Some(routing_revision))?;

		drop(state);

		self.inner.notify.notify_one();

		Ok(())
	}

	pub(crate) fn bind_session(&self, generation: u64, server_id: ServerId) {
		let binding = SessionBinding { generation, server_id };
		let mut state = self.lock();

		if state.session.as_ref() == Some(&binding) {
			return;
		}

		state.replacement = None;
		state.confirmed_codex_account = None;
		state.deferred_codex_switch = None;
		state.codex_switch_event = None;

		state.latch_in_flight_outcome_unknown();
		state.reset_query();

		state.session = Some(binding);

		let command_queued = state.pending_command.is_some();
		let query_queued = state.active && state.queue_list();

		if !state.active {
			state.load = if state.ever_activated {
				AccountsLoadState::Stale
			} else {
				AccountsLoadState::NeverRequested
			};
		}

		drop(state);

		if command_queued || query_queued {
			self.inner.notify.notify_one();
		}
	}

	pub(crate) fn session_ended(&self, generation: u64) {
		let mut state = self.lock();

		if !state.session.as_ref().is_some_and(|binding| binding.generation == generation) {
			return;
		}

		state.latch_in_flight_outcome_unknown();

		state.codex_switch_deadline = None;

		if state.pending_command.take().is_some()
			&& state.command != AccountCommandState::OutcomeUnknown
		{
			state.command = AccountCommandState::Refused;
		}

		state.reset_query();

		state.replacement = None;
		state.confirmed_codex_account = None;
		state.codex_switch_event = None;
		state.session = None;
		state.load = if state.ever_activated {
			AccountsLoadState::Offline
		} else {
			AccountsLoadState::NeverRequested
		};
	}

	pub(crate) async fn next_dispatch(
		&self,
		generation: u64,
		server_id: &ServerId,
	) -> AccountDispatch {
		loop {
			let notified = self.inner.notify.notified();

			if let Some(dispatch) = self.try_take_dispatch(generation, server_id) {
				return dispatch;
			}

			notified.await;
		}
	}

	fn try_take_dispatch(&self, generation: u64, server_id: &ServerId) -> Option<AccountDispatch> {
		let binding = SessionBinding { generation, server_id: server_id.clone() };
		let mut state = self.lock();

		if state.session.as_ref() != Some(&binding) {
			return None;
		}
		if state.in_flight_command.is_none()
			&& let Some(envelope) = state.pending_command.take()
		{
			state.in_flight_command = Some(InFlightCommand { envelope: envelope.clone(), binding });

			return Some(AccountDispatch::Command(envelope));
		}
		if state.in_flight_query.is_none()
			&& let Some(envelope) = state.pending_query.take()
		{
			state.in_flight_query =
				Some(InFlightQuery { query_id: envelope.query_id.clone(), binding });

			return Some(AccountDispatch::Query(envelope));
		}

		None
	}

	pub(crate) fn command_send_failed(&self, dispatch: &AccountDispatch) {
		let Some(command) = dispatch.command() else {
			return;
		};
		let mut state = self.lock();

		if state.in_flight_command.as_ref().is_some_and(|in_flight| {
			in_flight.envelope.client_command_id == command.client_command_id
		}) {
			state.latch_in_flight_outcome_unknown();
		}
	}

	pub(crate) fn command_sent(&self, dispatch: &AccountDispatch) {
		let Some(command) = dispatch.command() else {
			return;
		};
		let mut state = self.lock();

		if state.in_flight_command.as_ref().is_some_and(|in_flight| {
			in_flight.envelope.client_command_id == command.client_command_id
		}) {
			state.command = AccountCommandState::AwaitingResult;
		}
	}

	pub(crate) fn apply_event(&self, event: &EventEnvelope) {
		let mut state = self.lock();

		match &event.payload {
			EventPayload::AccountChanged { account }
				if account.account_id == event.entity_id
					&& account.account_revision == event.entity_revision =>
			{
				state.upsert_account((**account).clone());
			},
			EventPayload::AccountLoggedOut { account_id, tombstone_revision }
				if account_id == &event.entity_id
					&& tombstone_revision == &event.entity_revision =>
			{
				state.accounts.retain(|account| account.account_id != *account_id);
			},
			EventPayload::AccountRoutingChanged { routing }
				if routing.revision == event.entity_revision =>
			{
				state.routing = Some(routing.clone());

				state.sort_accounts();
			},
			EventPayload::AccountRouted { account, routing, .. }
				if matches!(&routing.mode, AccountSelectionModeDto::Fixed(selected) if selected == &account.account_id)
					&& routing.revision == event.entity_revision =>
			{
				state.upsert_account((**account).clone());

				state.routing = Some(routing.clone());

				state.sort_accounts();
			},
			EventPayload::CodexAccountSwitched { account, .. }
				if account.account_id == event.entity_id
					&& account.account_revision == event.entity_revision =>
			{
				state.upsert_account((**account).clone());

				state.codex_switch_event = Some(event.cursor);

				// A broadcast can be historical. A different account needs fresh
				// sign-in readback even when its credential revision did not change.
				if state
					.confirmed_codex_account
					.as_ref()
					.is_some_and(|proof| proof.account_id != account.account_id)
				{
					state.confirmed_codex_account = None;
				}
			},
			EventPayload::DeferredCodexAccountSwitchChanged { .. } => {
				state.codex_switch_event = Some(event.cursor);
			},
			_ => {},
		}
	}

	pub(crate) fn route_query_result(
		&self,
		generation: u64,
		server_id: &ServerId,
		result: &QueryResultEnvelope,
	) -> AccountRouteOutcome {
		let mut state = self.lock();
		let Some(in_flight) = state.in_flight_query.as_ref() else {
			return AccountRouteOutcome::Unmatched;
		};

		if in_flight.query_id != result.query_id {
			return AccountRouteOutcome::Unmatched;
		}

		let expected = SessionBinding { generation, server_id: server_id.clone() };

		if in_flight.binding != expected
			|| state.session.as_ref() != Some(&expected)
			|| result.version != CURRENT_VERSION
			|| result.server_id != *server_id
		{
			state.in_flight_query = None;
			state.load = AccountsLoadState::Refused;

			return AccountRouteOutcome::Refused;
		}

		state.in_flight_query = None;

		match &result.payload {
			QueryResultPayload::Accounts(AccountsResult::Available { accounts, routing }) => {
				state.accounts = accounts.clone();
				state.routing = routing.clone();

				state.sort_accounts();

				state.load = AccountsLoadState::Ready;

				AccountRouteOutcome::Fresh
			},
			QueryResultPayload::Accounts(AccountsResult::Unavailable) => {
				state.load = AccountsLoadState::Unavailable;

				AccountRouteOutcome::Fresh
			},
			_ => {
				state.load = AccountsLoadState::Refused;

				AccountRouteOutcome::Refused
			},
		}
	}

	pub(crate) fn route_receipt(
		&self,
		generation: u64,
		server_id: &ServerId,
		receipt: &CommandReceipt,
	) -> AccountRouteOutcome {
		let mut state = self.lock();
		let Some(in_flight) = state.in_flight_command.as_ref() else {
			return AccountRouteOutcome::Unmatched;
		};

		if in_flight.envelope.client_command_id != receipt.client_command_id {
			return AccountRouteOutcome::Unmatched;
		}

		let expected = SessionBinding { generation, server_id: server_id.clone() };

		if in_flight.binding != expected
			|| state.session.as_ref() != Some(&expected)
			|| receipt.version != CURRENT_VERSION
			|| receipt.server_id != *server_id
			|| receipt.idempotency_key != in_flight.envelope.idempotency_key
		{
			state.latch_in_flight_outcome_unknown();

			return AccountRouteOutcome::Refused;
		}

		match receipt.disposition {
			ReceiptDisposition::Executed | ReceiptDisposition::Duplicate => {
				state.command = AccountCommandState::AwaitingResult;
			},
			ReceiptDisposition::Refused => {
				state.in_flight_command = None;
				state.codex_switch_deadline = None;
				state.command = AccountCommandState::Refused;
			},
		}

		AccountRouteOutcome::Fresh
	}

	pub(crate) fn route_command_result(
		&self,
		generation: u64,
		server_id: &ServerId,
		result: &CommandResultEnvelope,
	) -> AccountRouteOutcome {
		let mut state = self.lock();
		let Some(in_flight) = state.in_flight_command.as_ref() else {
			return AccountRouteOutcome::Unmatched;
		};

		if in_flight.envelope.client_command_id != result.client_command_id {
			return AccountRouteOutcome::Unmatched;
		}

		let expected = SessionBinding { generation, server_id: server_id.clone() };

		if in_flight.binding != expected
			|| state.session.as_ref() != Some(&expected)
			|| result.version != CURRENT_VERSION
			|| result.server_id != *server_id
			|| result.idempotency_key != in_flight.envelope.idempotency_key
		{
			state.latch_in_flight_outcome_unknown();

			return AccountRouteOutcome::Refused;
		}

		let in_flight =
			state.in_flight_command.take().expect("matching account command remains in flight");

		state.codex_switch_deadline = None;

		let (outcome, query_queued) = match result.outcome {
			CommandOutcome::Succeeded => {
				state.rejection = None;

				let logout_succeeded =
					matches!(&in_flight.envelope.payload, CommandPayload::LogoutAccount { .. });

				if state.apply_success(&in_flight.envelope, result) {
					state.command = AccountCommandState::Accepted;

					let query_queued = if logout_succeeded {
						state.reset_query();

						state.queue_list()
					} else {
						false
					};

					(AccountRouteOutcome::Fresh, query_queued)
				} else {
					state.command = if codex_switch_target(&in_flight.envelope.payload).is_some() {
						state.unconfirmed_command(&in_flight.envelope)
					} else {
						AccountCommandState::Refused
					};

					(AccountRouteOutcome::Refused, false)
				}
			},
			CommandOutcome::AcceptanceUnknown => {
				state.command = state.unconfirmed_command(&in_flight.envelope);

				(AccountRouteOutcome::Fresh, false)
			},
			CommandOutcome::Rejected => {
				if let (
					CommandPayload::SwitchCodexAccount { account_id, .. },
					Some(CommandError::SharedLoginReplacementRequired {
						source_label,
						confirmation,
					}),
				) = (&in_flight.envelope.payload, &result.error)
				{
					state.replacement = Some(SharedLoginReplacement {
						target: account_id.clone(),
						source_label: source_label.clone(),
						confirmation: confirmation.clone(),
					});
				}

				state.rejection = match result.error.as_ref() {
					Some(CommandError::AccountCommandRejected { rejection, .. }) =>
						Some(*rejection),
					_ => None,
				};
				state.command = AccountCommandState::Refused;

				(AccountRouteOutcome::Fresh, false)
			},
		};

		drop(state);

		if query_queued {
			self.inner.notify.notify_one();
		}

		outcome
	}

	fn lock(&self) -> MutexGuard<'_, State> {
		self.inner.state.lock().unwrap_or_else(PoisonError::into_inner)
	}
}

struct AccountsInner {
	state: Mutex<State>,
	notify: Notify,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct SessionBinding {
	generation: u64,
	server_id: ServerId,
}

struct InFlightQuery {
	query_id: QueryId,
	binding: SessionBinding,
}

struct InFlightCommand {
	envelope: CommandEnvelope,
	binding: SessionBinding,
}

struct State {
	session: Option<SessionBinding>,
	active: bool,
	ever_activated: bool,
	next_query_sequence: u64,
	pending_query: Option<QueryEnvelope>,
	in_flight_query: Option<InFlightQuery>,
	pending_command: Option<CommandEnvelope>,
	in_flight_command: Option<InFlightCommand>,
	codex_switch_deadline: Option<Instant>,
	unconfirmed_deferred_switch: Option<UnconfirmedDeferredSwitch>,
	load: AccountsLoadState,
	command: AccountCommandState,
	accounts: Vec<AccountDto>,
	routing: Option<AccountRoutingControlDto>,
	rejection: Option<AccountCommandRejectionDto>,
	replacement: Option<SharedLoginReplacement>,
	codex_switch_success_alias: Option<String>,
	confirmed_codex_account: Option<ConfirmedCodexAccount>,
	deferred_codex_switch: Option<DeferredCodexAccountSwitchDto>,
	codex_switch_event: Option<Cursor>,
}
impl State {
	const fn new() -> Self {
		Self {
			session: None,
			active: false,
			ever_activated: false,
			next_query_sequence: 0,
			pending_query: None,
			in_flight_query: None,
			pending_command: None,
			in_flight_command: None,
			codex_switch_deadline: None,
			unconfirmed_deferred_switch: None,
			load: AccountsLoadState::NeverRequested,
			command: AccountCommandState::Idle,
			accounts: Vec::new(),
			routing: None,
			rejection: None,
			replacement: None,
			codex_switch_success_alias: None,
			confirmed_codex_account: None,
			deferred_codex_switch: None,
			codex_switch_event: None,
		}
	}

	fn snapshot(&self) -> AccountsSnapshot {
		let idle = self.session.is_some()
			&& self.load == AccountsLoadState::Ready
			&& self.pending_command.is_none()
			&& self.in_flight_command.is_none()
			&& !matches!(
				self.command,
				AccountCommandState::Sending
					| AccountCommandState::AwaitingResult
					| AccountCommandState::OutcomeUnknown
			);
		let confirmed_codex_account = self.confirmed_codex_account.as_ref().filter(|proof| {
			self.accounts.iter().any(|account| {
				account.account_id == proof.account_id
					&& account.account_revision == proof.account_revision
			})
		});

		AccountsSnapshot {
			load: self.load,
			command: self.command,
			accounts: self.accounts.clone(),
			routing: self.routing.clone(),
			rejection: self.rejection,
			replacement: self.replacement.clone(),
			can_manage: idle,
			can_switch_codex: self.session.is_some()
				&& !self.accounts.is_empty()
				&& matches!(self.load, AccountsLoadState::Ready | AccountsLoadState::Loading)
				&& self.pending_command.is_none()
				&& self.in_flight_command.is_none()
				&& !matches!(self.command, AccountCommandState::OutcomeUnknown),
			codex_switch_success_alias: self.codex_switch_success_alias.clone(),
			confirmed_codex_account: confirmed_codex_account.cloned(),
			pending_codex_switch: self.switch_target().cloned(),
			deferred_codex_switch: self.deferred_codex_switch.clone(),
			codex_switch_event: self.codex_switch_event,
		}
	}

	fn switch_target(&self) -> Option<&EntityId> {
		self.pending_command
			.as_ref()
			.or_else(|| self.in_flight_command.as_ref().map(|in_flight| &in_flight.envelope))
			.and_then(|command| codex_switch_target(&command.payload))
	}

	fn queue_list(&mut self) -> bool {
		let Some(generation) = self.session.as_ref().map(|session| session.generation) else {
			return false;
		};

		if self.pending_query.is_some() || self.in_flight_query.is_some() {
			return false;
		}

		let Some(sequence) = self.next_query_sequence.checked_add(1) else {
			self.load = AccountsLoadState::Refused;

			return false;
		};

		self.next_query_sequence = sequence;
		self.pending_query = Some(QueryEnvelope {
			version: CURRENT_VERSION,
			query_id: QueryId::new(format!("gpui-accounts/{generation}/{sequence}"))
				.expect("bounded numeric account query identity"),
			payload: QueryPayload::ListAccounts,
		});
		self.load = AccountsLoadState::Loading;

		true
	}

	fn queue_command(
		&mut self,
		payload: CommandPayload,
		expected_revision: Option<EntityRevision>,
	) -> Result<(), AccountInputError> {
		if self.session.is_none() {
			return Err(AccountInputError::Offline);
		}
		if self.pending_command.is_some()
			|| self.in_flight_command.is_some()
			|| matches!(
				self.command,
				AccountCommandState::Sending
					| AccountCommandState::AwaitingResult
					| AccountCommandState::OutcomeUnknown
			) {
			return Err(AccountInputError::Busy);
		}

		let identity = command_identity()?;

		if self.load == AccountsLoadState::Ready {
			// A background read started before the command may contain older account data.
			self.reset_query();
		}
		if matches!(payload, CommandPayload::SwitchCodexAccount { .. }) {
			self.confirmed_codex_account = None;
		}
		if codex_switch_target(&payload).is_some() {
			self.codex_switch_deadline = Some(Instant::now() + CODEX_SWITCH_TIMEOUT);
		}

		self.pending_command = Some(CommandEnvelope {
			version: CURRENT_VERSION,
			client_command_id: identity.client_command_id,
			idempotency_key: identity.idempotency_key,
			expected_revision,
			correlation_id: identity.correlation_id,
			causation_id: None::<CausationId>,
			payload,
		});
		self.codex_switch_success_alias = None;
		self.replacement = None;
		self.rejection = None;
		self.unconfirmed_deferred_switch = None;
		self.command = AccountCommandState::Sending;

		Ok(())
	}

	fn reset_query(&mut self) {
		self.pending_query = None;
		self.in_flight_query = None;
	}

	fn latch_in_flight_outcome_unknown(&mut self) {
		if let Some(command) = self.in_flight_command.take() {
			self.codex_switch_deadline = None;
			self.command = self.unconfirmed_command(&command.envelope);
		}
	}

	fn unconfirmed_command(&mut self, command: &CommandEnvelope) -> AccountCommandState {
		match &command.payload {
			CommandPayload::SwitchCodexAccount { .. } => self.confirmed_codex_account = None,
			CommandPayload::DeferCodexAccountSwitch { account_id } =>
				self.unconfirmed_deferred_switch = Some(UnconfirmedDeferredSwitch::Requested {
					request_id: command.idempotency_key.clone(),
					target: account_id.clone(),
				}),
			CommandPayload::CancelDeferredCodexAccountSwitch { request_id, .. } =>
				self.unconfirmed_deferred_switch =
					Some(UnconfirmedDeferredSwitch::Cancelled { request_id: request_id.clone() }),
			_ => return AccountCommandState::OutcomeUnknown,
		}

		AccountCommandState::CodexSwitchUnconfirmed
	}

	fn expire_codex_switch(&mut self, now: Instant) {
		if self.codex_switch_deadline.is_some_and(|deadline| deadline <= now) {
			// The service serializes switch requests and verifies sign-in readback.
			// Allow a fresh attempt, ignoring any late result for this command ID.
			self.codex_switch_deadline = None;
			self.pending_command = None;
			self.command = self
				.in_flight_command
				.take()
				.map_or(AccountCommandState::CodexSwitchUnconfirmed, |command| {
					self.unconfirmed_command(&command.envelope)
				});
		}
	}

	fn upsert_account(&mut self, mut account: AccountDto) {
		if let Some(existing) =
			self.accounts.iter_mut().find(|existing| existing.account_id == account.account_id)
		{
			if account.account_revision >= existing.account_revision {
				// Command results omit usage observations. Only a list read can replace
				// the balance for a credential revision with an unknown balance.
				if account.account_revision == existing.account_revision
					&& account.credits.is_none()
				{
					account.credits = existing.credits.take();
				}

				*existing = account;
			}
		} else {
			self.accounts.push(account);
		}

		self.sort_accounts();
	}

	fn sort_accounts(&mut self) {
		if let Some(routing) = self.routing.as_ref() {
			self.accounts.sort_by_key(|account| {
				routing
					.order
					.iter()
					.position(|account_id| account_id == &account.account_id)
					.unwrap_or(usize::MAX)
			});
		} else {
			self.accounts.sort_by(|left, right| left.alias.as_str().cmp(right.alias.as_str()));
		}
	}

	fn apply_success(&mut self, command: &CommandEnvelope, result: &CommandResultEnvelope) -> bool {
		match (&command.payload, result.payload.as_ref()) {
			(
				CommandPayload::LogoutAccount { account_id, .. },
				Some(ResultPayload::AccountLoggedOut {
					account_id: logged_out,
					tombstone_revision,
				}),
			) if account_id == logged_out
				&& result.entity_revision == Some(*tombstone_revision) =>
			{
				self.accounts.retain(|account| &account.account_id != account_id);

				true
			},
			(
				CommandPayload::SetAccountEnabled { account_id, enabled },
				Some(ResultPayload::AccountChanged { account }),
			) if &account.account_id == account_id
				&& account.enabled == *enabled
				&& result.entity_revision == Some(account.account_revision) =>
			{
				self.upsert_account((**account).clone());

				true
			},
			(
				CommandPayload::SwitchCodexAccount { account_id, .. },
				Some(ResultPayload::CodexAccountSwitched { account, .. }),
			) if account.account_id == *account_id
				&& result.entity_revision == Some(account.account_revision) =>
			{
				self.upsert_account((**account).clone());

				self.codex_switch_success_alias = Some(account.alias.as_str().to_owned());
				self.confirmed_codex_account = Some(ConfirmedCodexAccount {
					account_id: account.account_id.clone(),
					account_revision: account.account_revision,
					confirmed_at: Instant::now(),
				});

				true
			},
			(
				CommandPayload::DeferCodexAccountSwitch { account_id },
				Some(ResultPayload::DeferredCodexAccountSwitchChanged { pending: Some(pending) }),
			) if &pending.account_id == account_id
				&& pending.request_id == command.idempotency_key =>
			{
				self.deferred_codex_switch = Some(pending.clone());

				true
			},
			(
				CommandPayload::CancelDeferredCodexAccountSwitch { account_id, request_id },
				Some(ResultPayload::DeferredCodexAccountSwitchChanged { pending: None }),
			) => {
				if self.deferred_codex_switch.as_ref().is_some_and(|pending| {
					&pending.account_id == account_id && &pending.request_id == request_id
				}) {
					self.deferred_codex_switch = None;
				}

				true
			},
			(
				CommandPayload::SetAccountOrder { order },
				Some(ResultPayload::AccountRoutingChanged { routing }),
			) if &routing.order == order && result.entity_revision == Some(routing.revision) => {
				self.routing = Some(routing.clone());

				self.sort_accounts();

				true
			},
			_ => false,
		}
	}
}

struct CommandIdentity {
	client_command_id: ClientCommandId,
	idempotency_key: IdempotencyKey,
	correlation_id: CorrelationId,
}

/// Finite account-pool readback state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AccountsLoadState {
	NeverRequested,
	Loading,
	Ready,
	Offline,
	Stale,
	Unavailable,
	Refused,
}

/// Finite state for the one possibly side-effecting account command.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AccountCommandState {
	Idle,
	Sending,
	AwaitingResult,
	Accepted,
	OutcomeUnknown,
	CodexSwitchUnconfirmed,
	Refused,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AccountInputError {
	Offline,
	Busy,
	AccountMissing,
	RoutingUnavailable,
	IdentityUnavailable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AccountRouteOutcome {
	Fresh,
	Unmatched,
	Refused,
}

/// Exactly one account query or command reserved for one retained-session generation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum AccountDispatch {
	Query(QueryEnvelope),
	Command(CommandEnvelope),
}
impl AccountDispatch {
	pub(crate) fn query(&self) -> Option<&QueryEnvelope> {
		match self {
			Self::Query(envelope) => Some(envelope),
			Self::Command(_) => None,
		}
	}

	pub(crate) fn command(&self) -> Option<&CommandEnvelope> {
		match self {
			Self::Command(envelope) => Some(envelope),
			Self::Query(_) => None,
		}
	}
}

enum UnconfirmedDeferredSwitch {
	Requested { request_id: IdempotencyKey, target: EntityId },
	Cancelled { request_id: IdempotencyKey },
}

pub(crate) fn canonical_uuid_v4() -> Result<String, AccountInputError> {
	let sequence = NEXT_ID.fetch_add(1, Ordering::Relaxed);
	let nanos = SystemTime::now()
		.duration_since(UNIX_EPOCH)
		.map_err(|_| AccountInputError::IdentityUnavailable)?
		.as_nanos();
	let mut digest = Sha256::new();

	digest.update(process::id().to_be_bytes());
	digest.update(nanos.to_be_bytes());
	digest.update(sequence.to_be_bytes());

	let mut bytes: [u8; 16] =
		digest.finalize()[..16].try_into().expect("SHA-256 always contains sixteen identity bytes");

	bytes[6] = (bytes[6] & 0x0f) | 0x40;
	bytes[8] = (bytes[8] & 0x3f) | 0x80;

	Ok(format!(
		"{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
		bytes[0],
		bytes[1],
		bytes[2],
		bytes[3],
		bytes[4],
		bytes[5],
		bytes[6],
		bytes[7],
		bytes[8],
		bytes[9],
		bytes[10],
		bytes[11],
		bytes[12],
		bytes[13],
		bytes[14],
		bytes[15],
	))
}

fn codex_switch_target(payload: &CommandPayload) -> Option<&EntityId> {
	match payload {
		CommandPayload::SwitchCodexAccount { account_id, .. }
		| CommandPayload::DeferCodexAccountSwitch { account_id }
		| CommandPayload::CancelDeferredCodexAccountSwitch { account_id, .. } => Some(account_id),
		_ => None,
	}
}

fn command_identity() -> Result<CommandIdentity, AccountInputError> {
	let value = canonical_uuid_v4()?;

	Ok(CommandIdentity {
		client_command_id: ClientCommandId::new(format!("gpui-account/{value}"))
			.expect("canonical account command identity is bounded"),
		idempotency_key: IdempotencyKey::new(format!("account/{value}"))
			.expect("canonical account idempotency key is bounded"),
		correlation_id: CorrelationId::new(value)
			.expect("canonical account correlation identity is bounded"),
	})
}

#[cfg(test)]
mod tests {
	#[cfg(test)] use std::time::Instant;

	#[cfg(test)] use crate::accounts::AccountCommandState;
	use crate::accounts::{
		AccountDispatch, AccountDto, AccountInputError, AccountRouteOutcome,
		AccountRoutingControlDto, AccountSelectionModeDto, AccountsController, AccountsLoadState,
		AccountsResult, CURRENT_VERSION, CommandOutcome, CommandPayload, CommandResultEnvelope,
		CorrelationId, EntityId, EntityRevision, EventEnvelope, EventPayload, QueryPayload,
		QueryResultEnvelope, QueryResultPayload, ResultPayload, ServerId,
	};
	use decodex_protocol::{
		AccountLifecycleReadinessDto, AccountObservedStateDto, AccountQuotaStateDto,
		AccountQuotaWindowDto, CommandError, DeferredCodexAccountSwitchDto,
		DeferredCodexAccountSwitchState, Sha256Digest, WireText,
	};

	fn server() -> ServerId {
		ServerId::new("018f0f9e-7b6e-4a31-8f4c-1d2e3f405162")
			.expect("test server identity is bounded")
	}

	fn account(id: &str, alias: &str, enabled: bool, revision: u64) -> AccountDto {
		let quota = |duration_minutes| AccountQuotaWindowDto {
			duration_minutes,
			observed_at_unix_micros: None,
			result: AccountQuotaStateDto::Unknown,
		};

		AccountDto {
			account_id: EntityId::new(id).expect("test account identity is canonical"),
			alias: WireText::new(alias).expect("test alias is bounded"),
			enabled,
			account_revision: EntityRevision(revision),
			observed_state: AccountObservedStateDto::Available,
			lifecycle_readiness: AccountLifecycleReadinessDto::Ready,
			credential_binding: None,
			unsettled_operation: None,
			credits: None,
			five_hour_quota: quota(300),
			seven_day_quota: quota(10_080),
		}
	}

	#[test]
	fn observed_credit_refresh_keeps_ready_account_controls_enabled() {
		let controller = AccountsController::production();
		let server = server();
		let first = account("10000000-0000-4000-8000-000000000001", "Primary", true, 3);

		controller.bind_session(2, server.clone());

		{
			let mut state = controller.lock();

			state.active = true;
			state.load = AccountsLoadState::Ready;
			state.accounts = vec![first.clone()];
		}

		controller.refresh_observed_accounts();

		assert!(controller.snapshot().can_manage);

		let dispatch = controller.try_take_dispatch(2, &server).expect("account list refresh");
		let query = dispatch.query().expect("account list query");

		assert!(matches!(query.payload, QueryPayload::ListAccounts));

		controller.set_enabled(&first.account_id, false).unwrap();

		assert_eq!(
			controller.route_query_result(
				2,
				&server,
				&QueryResultEnvelope {
					version: CURRENT_VERSION,
					server_id: server.clone(),
					query_id: query.query_id.clone(),
					payload: QueryResultPayload::Accounts(AccountsResult::Available {
						accounts: vec![first],
						routing: None,
					}),
				},
			),
			AccountRouteOutcome::Unmatched
		);
	}

	#[test]
	fn routing_events_do_not_resolve_unrelated_account_commands() {
		for send_failed in [false, true] {
			let controller = AccountsController::production();
			let server = server();
			let first = account("10000000-0000-4000-8000-000000000001", "Primary", true, 3);

			controller.bind_session(2, server.clone());

			{
				let mut state = controller.lock();

				state.accounts = vec![first.clone()];
				state.load = AccountsLoadState::Ready;
			}

			controller.set_enabled(&first.account_id, false).unwrap();

			let dispatch = controller.try_take_dispatch(2, &server).unwrap();

			controller.command_sent(&dispatch);

			if send_failed {
				controller.command_send_failed(&dispatch);
			}

			let before = controller.snapshot().command;
			let routing = AccountRoutingControlDto {
				revision: EntityRevision(5),
				mode: AccountSelectionModeDto::Fixed(first.account_id.clone()),
				order: vec![first.account_id.clone()],
			};

			controller.apply_event(&EventEnvelope {
				version: CURRENT_VERSION,
				server_id: server,
				cursor: decodex_protocol::Cursor(1),
				channel: decodex_protocol::Channel::AccountsHealth,
				entity_id: EntityId::new("account-routing").unwrap(),
				entity_revision: routing.revision,
				correlation_id: CorrelationId::new("another-client-route").unwrap(),
				causation_id: None,
				payload: EventPayload::AccountRouted {
					account: Box::new(first.clone()),
					routing: routing.clone(),
					projection_digest: Sha256Digest::new("a".repeat(64)).unwrap(),
				},
			});

			let snapshot = controller.snapshot();

			assert_eq!(snapshot.routing, Some(routing));
			assert!(snapshot.codex_switch_success_alias.is_none());
			assert_eq!(snapshot.command, before, "broadcast is not a matching command result");
			assert!(
				snapshot.confirmed_codex_account.is_none(),
				"a replay can carry an old projection"
			);
			assert!(!snapshot.can_manage);
			assert_eq!(
				controller.switch_codex_account(&first.account_id, None),
				Err(AccountInputError::Busy)
			);
		}
	}

	#[test]
	fn activation_dispatches_one_account_list_for_the_bound_session() {
		let controller = AccountsController::production();
		let server = server();

		controller.bind_session(4, server.clone());

		assert!(controller.try_take_dispatch(4, &server).is_none());

		controller.activate();

		let dispatch = controller
			.try_take_dispatch(4, &server)
			.expect("activation queues exactly one account read");

		assert!(matches!(
			dispatch.query().map(|query| &query.payload),
			Some(QueryPayload::ListAccounts)
		));
		assert!(controller.try_take_dispatch(4, &server).is_none());
	}

	#[test]
	fn account_list_enables_revision_guarded_pool_management() {
		let controller = AccountsController::production();
		let server = server();
		let first = account("10000000-0000-4000-8000-000000000001", "Primary", true, 3);
		let second = account("10000000-0000-4000-8000-000000000002", "Reserve", true, 7);

		controller.bind_session(2, server.clone());
		controller.activate();

		let AccountDispatch::Query(query) =
			controller.try_take_dispatch(2, &server).expect("account query is reserved")
		else {
			panic!("account activation must query")
		};
		let routing = AccountRoutingControlDto {
			revision: EntityRevision(5),
			mode: AccountSelectionModeDto::Balanced,
			order: vec![first.account_id.clone(), second.account_id.clone()],
		};

		assert_eq!(
			controller.route_query_result(
				2,
				&server,
				&QueryResultEnvelope {
					version: CURRENT_VERSION,
					server_id: server.clone(),
					query_id: query.query_id,
					payload: QueryResultPayload::Accounts(AccountsResult::Available {
						accounts: vec![second.clone(), first.clone()],
						routing: Some(routing.clone()),
					}),
				},
			),
			AccountRouteOutcome::Fresh
		);

		let snapshot = controller.snapshot();

		assert!(snapshot.can_manage);
		assert_eq!(snapshot.accounts, vec![first.clone(), second.clone()]);

		controller
			.switch_codex_account(&second.account_id, None)
			.expect("ready account can switch Codex sign-in");

		let pending = controller.snapshot();

		assert!(pending.codex_switch_pending(&second.account_id));
		assert!(!pending.codex_switch_pending(&first.account_id));
		assert!(pending.confirmed_codex_account.is_none());

		let dispatch =
			controller.try_take_dispatch(2, &server).expect("sign-in switch queues one command");
		let command = dispatch.command().expect("sign-in switch dispatches a command").clone();

		assert_eq!(command.expected_revision, None);
		assert!(matches!(
			&command.payload,
			CommandPayload::SwitchCodexAccount { account_id, replace_shared_login: None } if account_id == &second.account_id
		));

		controller.command_sent(&dispatch);

		assert!(controller.snapshot().codex_switch_pending(&second.account_id));
		assert_eq!(
			controller.route_command_result(
				2,
				&server,
				&CommandResultEnvelope {
					version: CURRENT_VERSION,
					server_id: server.clone(),
					client_command_id: command.client_command_id,
					idempotency_key: command.idempotency_key,
					outcome: CommandOutcome::Succeeded,
					entity_revision: Some(second.account_revision),
					payload: Some(ResultPayload::CodexAccountSwitched {
						account: Box::new(second.clone()),
						projection_digest: Sha256Digest::new("a".repeat(64)).unwrap(),
					}),
					error: None,
				},
			),
			AccountRouteOutcome::Fresh
		);

		let routed_snapshot = controller.snapshot();

		assert_eq!(routed_snapshot.routing.as_ref(), Some(&routing));
		assert_eq!(
			routed_snapshot.codex_switch_success_alias.as_deref(),
			Some(second.alias.as_str())
		);
		assert!(!routed_snapshot.codex_switch_pending(&second.account_id));

		let proof = routed_snapshot.confirmed_codex_account.unwrap();

		assert_eq!(proof.account_id, second.account_id);
		assert_eq!(proof.account_revision, second.account_revision);

		controller.switch_codex_account(&first.account_id, None).expect("another switch can start");

		assert!(controller.snapshot().codex_switch_pending(&first.account_id));

		controller.session_ended(2);

		let disconnected = controller.snapshot();

		assert!(disconnected.confirmed_codex_account.is_none());
		assert!(!disconnected.codex_switch_pending(&first.account_id));
	}

	#[test]
	fn deferred_switch_can_be_replaced_or_cancelled_without_locking_the_roster() {
		let controller = AccountsController::production();
		let server = server();
		let first = account("10000000-0000-4000-8000-000000000001", "Primary", true, 3);
		let second = account("10000000-0000-4000-8000-000000000002", "Reserve", true, 7);

		controller.bind_session(2, server.clone());

		{
			let mut state = controller.lock();

			state.load = AccountsLoadState::Ready;
			state.accounts = vec![first.clone(), second.clone()];
		}

		let accept = |dispatch: &AccountDispatch,
		              pending: Option<DeferredCodexAccountSwitchDto>| {
			controller.command_sent(dispatch);

			let command = dispatch.command().unwrap();

			assert_eq!(
				controller.route_command_result(
					2,
					&server,
					&CommandResultEnvelope {
						version: CURRENT_VERSION,
						server_id: server.clone(),
						client_command_id: command.client_command_id.clone(),
						idempotency_key: command.idempotency_key.clone(),
						outcome: CommandOutcome::Succeeded,
						entity_revision: None,
						payload: Some(ResultPayload::DeferredCodexAccountSwitchChanged { pending }),
						error: None,
					},
				),
				AccountRouteOutcome::Fresh,
			);
		};
		let defer = |account_id: &EntityId| {
			controller.toggle_deferred_codex_account_switch(account_id).unwrap();

			let dispatch = controller.try_take_dispatch(2, &server).unwrap();
			let command = dispatch.command().unwrap();

			assert!(matches!(
				&command.payload,
				CommandPayload::DeferCodexAccountSwitch { account_id: target } if target == account_id
			));

			let pending = DeferredCodexAccountSwitchDto {
				request_id: command.idempotency_key.clone(),
				account_id: account_id.clone(),
				state: DeferredCodexAccountSwitchState::Waiting,
			};

			accept(&dispatch, Some(pending.clone()));

			pending
		};
		let first_request = defer(&first.account_id);
		let waiting = controller.snapshot();

		assert_eq!(waiting.deferred_codex_switch, Some(first_request.clone()));
		assert!(waiting.can_manage);
		assert!(waiting.can_switch_codex);
		assert!(!waiting.controls_busy());
		assert_eq!(
			controller.apply_deferred_codex_account_switch(2, None, None, None),
			Some(false)
		);
		assert_eq!(controller.apply_deferred_codex_account_switch(1, None, Some(None), None), None);
		assert_eq!(controller.snapshot().deferred_codex_switch, Some(first_request));

		let second_request = defer(&second.account_id);
		let applying = DeferredCodexAccountSwitchDto {
			state: DeferredCodexAccountSwitchState::Applying,
			..second_request.clone()
		};

		assert_eq!(
			controller.apply_deferred_codex_account_switch(2, None, Some(Some(applying)), None),
			Some(true),
		);
		assert_eq!(
			controller.toggle_deferred_codex_account_switch(&second.account_id),
			Err(AccountInputError::Busy),
		);
		assert!(controller.snapshot().can_manage);

		controller.apply_deferred_codex_account_switch(
			2,
			None,
			Some(Some(second_request.clone())),
			None,
		);
		controller.toggle_deferred_codex_account_switch(&second.account_id).unwrap();

		let dispatch = controller.try_take_dispatch(2, &server).unwrap();

		assert!(matches!(
			&dispatch.command().unwrap().payload,
			CommandPayload::CancelDeferredCodexAccountSwitch { account_id, request_id }
				if account_id == &second.account_id && request_id == &second_request.request_id
		));
		assert_eq!(controller.apply_deferred_codex_account_switch(2, None, Some(None), None), None);

		accept(&dispatch, None);

		assert!(controller.snapshot().deferred_codex_switch.is_none());
	}

	#[test]
	fn ambiguous_deferred_switch_keeps_readback_until_the_service_confirms_it() {
		let controller = AccountsController::production();
		let server = server();
		let first = account("10000000-0000-4000-8000-000000000001", "Primary", true, 3);
		let second = account("10000000-0000-4000-8000-000000000002", "Reserve", true, 7);

		controller.bind_session(2, server.clone());

		{
			let mut state = controller.lock();

			state.load = AccountsLoadState::Ready;
			state.accounts = vec![first.clone(), second.clone()];
		}

		let first_request = DeferredCodexAccountSwitchDto {
			request_id: super::IdempotencyKey::new("earlier-request").unwrap(),
			account_id: first.account_id.clone(),
			state: DeferredCodexAccountSwitchState::Waiting,
		};

		controller.apply_deferred_codex_account_switch(
			2,
			None,
			Some(Some(first_request.clone())),
			None,
		);
		controller.toggle_deferred_codex_account_switch(&second.account_id).unwrap();

		let dispatch = controller.try_take_dispatch(2, &server).unwrap();

		controller.command_send_failed(&dispatch);

		assert_eq!(controller.snapshot().command, AccountCommandState::CodexSwitchUnconfirmed);
		assert_eq!(
			controller.apply_deferred_codex_account_switch(
				2,
				None,
				Some(Some(first_request.clone())),
				None
			),
			Some(false),
		);
		assert_eq!(controller.snapshot().deferred_codex_switch, Some(first_request));

		let second_request = DeferredCodexAccountSwitchDto {
			request_id: dispatch.command().unwrap().idempotency_key.clone(),
			account_id: second.account_id.clone(),
			state: DeferredCodexAccountSwitchState::Waiting,
		};

		assert_eq!(
			controller.apply_deferred_codex_account_switch(
				2,
				None,
				Some(Some(second_request.clone())),
				None
			),
			Some(true),
		);
		assert_eq!(controller.snapshot().command, AccountCommandState::Accepted);

		controller.toggle_deferred_codex_account_switch(&second.account_id).unwrap();

		let dispatch = controller.try_take_dispatch(2, &server).unwrap();

		controller.command_send_failed(&dispatch);

		assert_eq!(
			controller.apply_deferred_codex_account_switch(2, None, None, None),
			Some(false)
		);
		assert_eq!(controller.snapshot().command, AccountCommandState::CodexSwitchUnconfirmed);
		assert_eq!(
			controller.apply_deferred_codex_account_switch(2, None, Some(None), None),
			Some(true)
		);
		assert_eq!(controller.snapshot().command, AccountCommandState::Accepted);
		assert!(controller.snapshot().deferred_codex_switch.is_none());
	}

	#[test]
	fn codex_switch_can_replace_shared_login_only_after_confirmation() {
		let controller = AccountsController::production();
		let server = server();
		let target = account("10000000-0000-4000-8000-000000000002", "Reserve", true, 7);

		controller.bind_session(2, server.clone());

		{
			let mut state = controller.lock();

			state.load = AccountsLoadState::Ready;
			state.accounts = vec![target.clone()];
			state.routing = Some(AccountRoutingControlDto {
				revision: EntityRevision(3),
				mode: AccountSelectionModeDto::Fixed(target.account_id.clone()),
				order: vec![target.account_id.clone()],
			});
		}

		let confirmation = Sha256Digest::new("a".repeat(64)).unwrap();
		let request = || {
			controller.switch_codex_account(&target.account_id, None).unwrap();

			let dispatch = controller.try_take_dispatch(2, &server).unwrap();

			controller.command_sent(&dispatch);

			let command = dispatch.command().unwrap();
			let reply = CommandResultEnvelope {
				version: CURRENT_VERSION,
				server_id: server.clone(),
				client_command_id: command.client_command_id.clone(),
				idempotency_key: command.idempotency_key.clone(),
				outcome: CommandOutcome::Rejected,
				entity_revision: None,
				payload: None,
				error: Some(CommandError::SharedLoginReplacementRequired {
					source_label: WireText::new("Old").unwrap(),
					confirmation: confirmation.clone(),
				}),
			};

			assert_eq!(
				controller.route_command_result(2, &server, &reply),
				AccountRouteOutcome::Fresh
			);
			assert!(controller.try_take_dispatch(2, &server).is_none());

			controller.snapshot().replacement.unwrap()
		};
		let prompt = request();

		assert_eq!(prompt.target, target.account_id);
		assert_eq!(prompt.source_label.as_str(), "Old");

		controller.cancel_shared_login_replacement();

		assert!(controller.snapshot().replacement.is_none());
		assert!(controller.try_take_dispatch(2, &server).is_none());

		let prompt = request();

		controller.switch_codex_account(&prompt.target, Some(prompt.confirmation)).unwrap();

		let dispatch = controller.try_take_dispatch(2, &server).unwrap();

		assert!(
			matches!(&dispatch.command().unwrap().payload, CommandPayload::SwitchCodexAccount { account_id, replace_shared_login: Some(proof) } if account_id == &target.account_id && proof == &confirmation)
		);
		assert!(controller.snapshot().replacement.is_none());
	}

	#[test]
	fn a_codex_switch_can_be_retried_after_missing_confirmation() {
		for timed_out in [false, true] {
			let controller = AccountsController::production();
			let server = server();
			let first = account("10000000-0000-4000-8000-000000000001", "Primary", true, 3);
			let second = account("10000000-0000-4000-8000-000000000002", "Reserve", false, 7);

			controller.bind_session(2, server.clone());

			{
				let mut state = controller.lock();

				state.load = AccountsLoadState::Ready;
				state.accounts = vec![first.clone(), second.clone()];
			}

			controller.switch_codex_account(&second.account_id, None).unwrap();

			let dispatch = controller.try_take_dispatch(2, &server).unwrap();

			controller.command_sent(&dispatch);

			assert_eq!(
				controller.switch_codex_account(&first.account_id, None),
				Err(AccountInputError::Busy)
			);

			let command = dispatch.command().unwrap();
			let mut result = CommandResultEnvelope {
				version: CURRENT_VERSION,
				server_id: server.clone(),
				client_command_id: command.client_command_id.clone(),
				idempotency_key: command.idempotency_key.clone(),
				outcome: CommandOutcome::AcceptanceUnknown,
				entity_revision: None,
				payload: None,
				error: None,
			};

			if timed_out {
				controller.lock().expire_codex_switch(Instant::now() + super::CODEX_SWITCH_TIMEOUT);
			} else {
				assert_eq!(
					controller.route_command_result(2, &server, &result),
					AccountRouteOutcome::Fresh
				);
			}

			let after = controller.snapshot();

			assert_eq!(after.command, super::AccountCommandState::CodexSwitchUnconfirmed);
			assert!(!after.codex_switch_pending(&second.account_id));
			assert!(after.can_switch_codex);
			assert!(after.confirmed_codex_account.is_none());

			controller.switch_codex_account(&first.account_id, None).unwrap();

			let retry = controller.try_take_dispatch(2, &server).unwrap();

			controller.command_sent(&retry);

			result.outcome = CommandOutcome::Succeeded;
			result.entity_revision = Some(second.account_revision);
			result.payload = Some(ResultPayload::CodexAccountSwitched {
				account: Box::new(second.clone()),
				projection_digest: Sha256Digest::new("a".repeat(64)).unwrap(),
			});

			assert_eq!(
				controller.route_command_result(2, &server, &result),
				AccountRouteOutcome::Unmatched
			);
			assert!(controller.snapshot().codex_switch_pending(&first.account_id));
		}
	}

	#[test]
	fn reorder_and_logout_use_revision_guarded_daemon_commands() {
		let setup = || {
			let controller = AccountsController::production();
			let server = server();
			let first = account("10000000-0000-4000-8000-000000000001", "Primary", true, 3);
			let second = account("10000000-0000-4000-8000-000000000002", "Reserve", true, 7);
			let third = account("10000000-0000-4000-8000-000000000003", "Extra", true, 9);

			controller.bind_session(2, server.clone());
			controller.activate();

			let AccountDispatch::Query(query) = controller.try_take_dispatch(2, &server).unwrap()
			else {
				panic!("account activation must query")
			};

			controller.route_query_result(
				2,
				&server,
				&QueryResultEnvelope {
					version: CURRENT_VERSION,
					server_id: server.clone(),
					query_id: query.query_id,
					payload: QueryResultPayload::Accounts(AccountsResult::Available {
						accounts: vec![first.clone(), second.clone(), third.clone()],
						routing: Some(AccountRoutingControlDto {
							revision: EntityRevision(5),
							mode: AccountSelectionModeDto::Balanced,
							order: vec![
								first.account_id.clone(),
								second.account_id.clone(),
								third.account_id.clone(),
							],
						}),
					}),
				},
			);

			(controller, server, first, second)
		};
		let (controller, server, first, second) = setup();

		controller.move_account(&second.account_id, -1).expect("queue order replacement");

		let AccountDispatch::Command(order) = controller.try_take_dispatch(2, &server).unwrap()
		else {
			panic!("reorder must dispatch a command")
		};

		assert_eq!(order.expected_revision, Some(EntityRevision(5)));
		assert!(matches!(
			order.payload,
			CommandPayload::SetAccountOrder { order }
				if order == vec![second.account_id.clone(), first.account_id.clone(), EntityId::new("10000000-0000-4000-8000-000000000003").unwrap()]
		));

		let (controller, server, first, second) = setup();

		controller.move_account(&first.account_id, 2).unwrap();

		let AccountDispatch::Command(command) = controller.try_take_dispatch(2, &server).unwrap()
		else {
			panic!("reorder");
		};

		assert_eq!(command.expected_revision, Some(EntityRevision(5)));
		assert!(matches!(command.payload, CommandPayload::SetAccountOrder {order}
            if order == vec![second.account_id, EntityId::new("10000000-0000-4000-8000-000000000003").unwrap(), first.account_id]));

		let (controller, server, first, _) = setup();

		controller.logout(&first.account_id).expect("queue account logout");

		let AccountDispatch::Command(logout) = controller.try_take_dispatch(2, &server).unwrap()
		else {
			panic!("logout must dispatch a command")
		};

		assert_eq!(logout.expected_revision, Some(EntityRevision(3)));
		assert!(matches!(
			logout.payload,
			CommandPayload::LogoutAccount { account_id, .. } if account_id == first.account_id
		));
	}

	#[test]
	fn logout_success_requires_fresh_routing_before_management_resumes() {
		let controller = AccountsController::production();
		let server = server();
		let first = account("10000000-0000-4000-8000-000000000001", "Primary", true, 3);
		let second = account("10000000-0000-4000-8000-000000000002", "Reserve", true, 7);

		controller.bind_session(2, server.clone());
		controller.activate();

		let AccountDispatch::Query(initial_query) =
			controller.try_take_dispatch(2, &server).unwrap()
		else {
			panic!("account activation must query")
		};
		let stale_routing = AccountRoutingControlDto {
			revision: EntityRevision(5),
			mode: AccountSelectionModeDto::Fixed(first.account_id.clone()),
			order: vec![first.account_id.clone(), second.account_id.clone()],
		};

		assert_eq!(
			controller.route_query_result(
				2,
				&server,
				&QueryResultEnvelope {
					version: CURRENT_VERSION,
					server_id: server.clone(),
					query_id: initial_query.query_id,
					payload: QueryResultPayload::Accounts(AccountsResult::Available {
						accounts: vec![first.clone(), second.clone()],
						routing: Some(stale_routing.clone()),
					}),
				},
			),
			AccountRouteOutcome::Fresh
		);

		controller.logout(&first.account_id).expect("queue account logout");

		let logout_dispatch = controller.try_take_dispatch(2, &server).expect("logout dispatch");
		let logout = logout_dispatch.command().expect("logout command").clone();

		controller.command_sent(&logout_dispatch);

		assert_eq!(
			controller.route_command_result(
				2,
				&server,
				&CommandResultEnvelope {
					version: CURRENT_VERSION,
					server_id: server.clone(),
					client_command_id: logout.client_command_id,
					idempotency_key: logout.idempotency_key,
					outcome: CommandOutcome::Succeeded,
					entity_revision: Some(EntityRevision(4)),
					payload: Some(ResultPayload::AccountLoggedOut {
						account_id: first.account_id.clone(),
						tombstone_revision: EntityRevision(4),
					}),
					error: None,
				},
			),
			AccountRouteOutcome::Fresh
		);

		let awaiting_readback = controller.snapshot();

		assert_eq!(awaiting_readback.load, AccountsLoadState::Loading);
		assert!(!awaiting_readback.can_manage);
		assert!(awaiting_readback.controls_busy(), "readback must not dim unrelated controls");
		assert_eq!(awaiting_readback.routing, Some(stale_routing));
		assert_eq!(awaiting_readback.accounts, vec![second.clone()]);

		let AccountDispatch::Query(readback) = controller.try_take_dispatch(2, &server).unwrap()
		else {
			panic!("logout success must queue an account readback")
		};

		assert_eq!(readback.payload, QueryPayload::ListAccounts);

		let refreshed_routing = AccountRoutingControlDto {
			revision: EntityRevision(6),
			mode: AccountSelectionModeDto::Balanced,
			order: vec![second.account_id.clone()],
		};

		assert_eq!(
			controller.route_query_result(
				2,
				&server,
				&QueryResultEnvelope {
					version: CURRENT_VERSION,
					server_id: server.clone(),
					query_id: readback.query_id,
					payload: QueryResultPayload::Accounts(AccountsResult::Available {
						accounts: vec![second.clone()],
						routing: Some(refreshed_routing.clone()),
					}),
				},
			),
			AccountRouteOutcome::Fresh
		);

		let refreshed = controller.snapshot();

		assert!(refreshed.can_manage);
		assert!(!refreshed.controls_busy());
		assert_eq!(refreshed.routing, Some(refreshed_routing));
		assert_eq!(refreshed.accounts, vec![second]);
	}
}
