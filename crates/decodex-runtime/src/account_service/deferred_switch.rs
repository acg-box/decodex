//! Durable intent to switch shared Codex auth when its native processes go idle.

use std::{ffi::CStr, fs::File, future, sync::Arc, time::Duration};

use serde::{Deserialize, Serialize};
use tokio::{sync::watch::Receiver, time};

use crate::{
	account_service::{self, AccountLifecycleError, AccountService, CodexAccountSwitchFailure},
	application,
	auth_projection::{self, SharedCodexAuthSnapshot},
	shared_auth_coordinator::CodexLiveness,
};
use decodex_core::{AccountId, BlobHash, ProviderIdentity};
use decodex_database::{
	AccountCommandKind, AccountCommandReceiptClaim, AccountLifecycleRejection, CommandIdentity,
	StoreError,
};
use decodex_protocol::{
	AccountCommandRejectionDto, CommandError, DeferredCodexAccountSwitchDto,
	DeferredCodexAccountSwitchState, EntityId, IdempotencyKey, ServerId,
};

const INTENT_FILE: &CStr = c".decodex-account-switch.json";
const INTENT_LOCK: &CStr = c".decodex-account-switch.lock";
const EXECUTION_LOCK: &CStr = c".decodex-account-switch-execution.lock";
const MAX_INTENT_BYTES: u64 = 8_192;
const WAITING_POLL: Duration = Duration::from_millis(750);
const BLOCKED_POLL: Duration = Duration::from_secs(5);

#[derive(Deserialize, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum AttemptReceipt {
	Applied,
	Rejected { reason: AccountCommandRejectionDto },
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum SourceIdentity {
	Absent,
	Chatgpt(String),
	Unverified,
}
impl SourceIdentity {
	fn from_snapshot(snapshot: &SharedCodexAuthSnapshot) -> Self {
		match snapshot {
			SharedCodexAuthSnapshot::Managed { credential, .. } =>
				Self::Chatgpt(credential.provider.account_id().to_owned()),
			SharedCodexAuthSnapshot::Unmanaged { version } if version.sha256.is_none() =>
				Self::Absent,
			_ => Self::Unverified,
		}
	}
}

impl AccountService {
	pub(crate) async fn defer_codex_account_switch(
		&self,
		owner: &ServerId,
		request_id: &IdempotencyKey,
		account_id: &AccountId,
	) -> Result<DeferredCodexAccountSwitchDto, CodexAccountSwitchFailure> {
		let directory = auth_projection::open_shared_codex_directory().map_err(|error| {
			CodexAccountSwitchFailure::Lifecycle(account_service::projection_error(error))
		})?;

		self.store_deferred_switch(&directory, owner, request_id, account_id)
			.await
			.map_err(CodexAccountSwitchFailure::Lifecycle)
	}

	pub(super) async fn store_deferred_switch(
		&self,
		directory: &File,
		owner: &ServerId,
		request_id: &IdempotencyKey,
		account_id: &AccountId,
	) -> Result<DeferredCodexAccountSwitchDto, AccountLifecycleError> {
		let entity = EntityId::new(account_id.as_str().to_owned())
			.map_err(|_| AccountLifecycleError::InvalidOperation)?;

		{
			let slot = LockedSlot::open(directory)?.read()?;

			if let Some(existing) = matching_request(slot.as_ref(), owner, request_id, &entity)? {
				return Ok(existing.dto());
			}
		}

		let account = self.load_account(account_id).await?;
		let binding = account_service::projection_binding(&account, account.revision)?;

		self.credentials.read_exact(account_id, binding)?;

		let snapshot =
			self.shared_auth.read_current_exact().map_err(account_service::projection_error)?;
		let source = self.resolve_shared_pat(*snapshot).await?;
		let intent = SwitchIntent {
			target: binding.provider.account_id().to_owned(),
			source: SourceIdentity::from_snapshot(&source),
		};
		let slot = LockedSlot::open(directory)?;
		let existing = slot.read()?;

		if let Some(existing) = matching_request(existing.as_ref(), owner, request_id, &entity)? {
			return Ok(existing.dto());
		}

		if existing
			.is_some_and(|old| matches!(old.state, DeferredCodexAccountSwitchState::Applying))
		{
			return Err(AccountLifecycleError::OperationRejected(
				AccountLifecycleRejection::OperationUnsettled,
			));
		}

		let request = SwitchSlot {
			owner: owner.clone(),
			request_id: request_id.clone(),
			account_id: entity,
			intent,
			state: DeferredCodexAccountSwitchState::Waiting,
			attempt: 1,
		};

		slot.write(Some(&request))?;
		self.deferred_switch_wake.notify_one();

		Ok(request.dto())
	}

	pub(crate) fn deferred_codex_account_switch(
		&self,
		owner: &ServerId,
	) -> Option<DeferredCodexAccountSwitchDto> {
		let directory = auth_projection::open_shared_codex_directory().ok()?;

		pending_switch_at(&directory, owner)
	}

	pub(crate) fn cancel_deferred_codex_account_switch(
		&self,
		owner: &ServerId,
		request_id: &IdempotencyKey,
		account_id: &AccountId,
	) -> Result<(), CodexAccountSwitchFailure> {
		self.cancel_deferred_switch(owner, request_id, account_id)
			.map_err(CodexAccountSwitchFailure::Lifecycle)
	}

	fn cancel_deferred_switch(
		&self,
		owner: &ServerId,
		request_id: &IdempotencyKey,
		account_id: &AccountId,
	) -> Result<(), AccountLifecycleError> {
		let entity = EntityId::new(account_id.as_str().to_owned())
			.map_err(|_| AccountLifecycleError::InvalidOperation)?;
		let directory = auth_projection::open_shared_codex_directory()
			.map_err(account_service::projection_error)?;
		let slot = LockedSlot::open(&directory)?;
		let current = slot.read()?;

		match matching_request(current.as_ref(), owner, request_id, &entity)? {
			Some(current) if matches!(current.state, DeferredCodexAccountSwitchState::Applying) =>
				Err(AccountLifecycleError::OperationRejected(
					AccountLifecycleRejection::OperationUnsettled,
				)),
			Some(_) => slot.write(None),
			None => Ok(()),
		}
	}

	pub(crate) async fn deferred_codex_switch_service(
		self: Arc<Self>,
		owner: ServerId,
		mut stop: Receiver<bool>,
	) {
		while !*stop.borrow() {
			let delay = self.poll_deferred_switch(&owner).await.unwrap_or(Some(BLOCKED_POLL));

			tokio::select! {
				result = stop.changed() => if result.is_err() { break },
				() = self.deferred_switch_wake.notified() => {},
				() = async {
					match delay {
						Some(delay) => time::sleep(delay).await,
						None => future::pending().await,
					}
				} => {},
			}
		}
	}

	async fn poll_deferred_switch(
		&self,
		owner: &ServerId,
	) -> Result<Option<Duration>, AccountLifecycleError> {
		let directory = auth_projection::open_shared_codex_directory()
			.map_err(account_service::projection_error)?;

		self.poll_deferred_switch_at(&directory, owner).await
	}

	pub(super) async fn poll_deferred_switch_at(
		&self,
		directory: &File,
		owner: &ServerId,
	) -> Result<Option<Duration>, AccountLifecycleError> {
		let Some(slot) = LockedSlot::open(directory)?.read()? else { return Ok(None) };

		if &slot.owner != owner {
			return Ok(None);
		}
		if matches!(slot.state, DeferredCodexAccountSwitchState::Waiting)
			&& self.shared_auth.liveness() != CodexLiveness::Quiescent
		{
			return Ok(Some(WAITING_POLL));
		}

		let Some(_execution) =
			auth_projection::lock_private_sidecar(directory, EXECUTION_LOCK, true)
				.map_err(account_service::projection_error)?
		else {
			return Ok(Some(WAITING_POLL));
		};
		let (mut attempt, was_waiting) = {
			let storage = LockedSlot::open(directory)?;
			let Some(mut slot) = storage.read()? else { return Ok(None) };

			if &slot.owner != owner {
				return Ok(None);
			}

			let was_waiting = matches!(slot.state, DeferredCodexAccountSwitchState::Waiting);

			if was_waiting {
				slot.state = DeferredCodexAccountSwitchState::Applying;

				storage.write(Some(&slot))?;
			}

			(slot, was_waiting)
		};
		let outcome = if was_waiting {
			let outcome = self.apply_deferred_switch(&attempt).await;

			if outcome == Err(AccountCommandRejectionDto::AuthReadbackMismatch)
				&& self.deferred_switch_matches_readback(&attempt).await
			{
				Ok(())
			} else {
				outcome
			}
		} else if self.deferred_switch_matches_readback(&attempt).await {
			Ok(())
		} else if matches!(attempt.state, DeferredCodexAccountSwitchState::Blocked { .. }) {
			return Ok(Some(BLOCKED_POLL));
		} else {
			Err(AccountCommandRejectionDto::AuthReadbackMismatch)
		};

		finish_attempt(directory, &mut attempt, outcome)
	}

	async fn deferred_switch_matches_readback(&self, attempt: &SwitchSlot) -> bool {
		let Ok(account_id) = AccountId::new(attempt.account_id.as_str().to_owned()) else {
			return false;
		};
		let Ok(lock) = self.lock_for(&account_id) else { return false };
		let _guard = lock.lock().await;
		let Ok(account) = self.load_account(&account_id).await else { return false };
		let Ok(binding) = account_service::projection_binding(&account, account.revision) else {
			return false;
		};

		if !attempt.intent.matches_target(&binding.provider) {
			return false;
		}

		let Ok(stored) = self.credentials.read_exact(&account_id, binding) else { return false };

		self.shared_auth
			.read_current_exact()
			.is_ok_and(|snapshot| account_service::shared_auth_matches(binding, &stored, &snapshot))
	}

	async fn apply_deferred_switch(
		&self,
		attempt: &SwitchSlot,
	) -> Result<(), AccountCommandRejectionDto> {
		let account_id = AccountId::new(attempt.account_id.as_str().to_owned())
			.map_err(|_| AccountCommandRejectionDto::InvalidRequest)?;
		let request = serde_json::to_vec(&(
			"decodex/deferred-codex-switch/1",
			&attempt.owner,
			&attempt.request_id,
			&attempt.account_id,
			attempt.attempt,
		))
		.map_err(|_| AccountCommandRejectionDto::InvalidRequest)?;
		let key = format!("deferred-codex-switch/{}", BlobHash::digest(&request).to_hex());
		let identity = CommandIdentity::new(&key, &request)
			.map_err(|_| AccountCommandRejectionDto::InvalidRequest)?;
		let claim = self
			.store
			.reserve_account_command(
				&identity,
				AccountCommandKind::SwitchCodexAccount,
				account_id.as_str(),
				None,
			)
			.await
			.map_err(|_| AccountCommandRejectionDto::AuthReadbackMismatch)?;
		let response = match claim {
			AccountCommandReceiptClaim::Owned(lease) =>
				self.switch_codex_account(
					lease,
					&account_id,
					None,
					Some(&attempt.intent),
					|result| {
						let receipt = match result {
							Ok(_) => AttemptReceipt::Applied,
							Err(CodexAccountSwitchFailure::Lifecycle(error)) =>
								AttemptReceipt::Rejected {
									reason: switch_rejection(
										application::codex_account_switch_command_error(error),
									),
								},
							Err(CodexAccountSwitchFailure::ReplaceSharedLogin { .. }) =>
								AttemptReceipt::Rejected {
									reason: AccountCommandRejectionDto::AuthSourceAccountUnknown,
								},
						};

						serde_json::to_value(receipt).map_err(|_| {
							StoreError::Incompatible(
								"deferred switch receipt is incompatible".into(),
							)
						})
					},
				)
				.await,
			AccountCommandReceiptClaim::Replayed(response) => Ok(response),
			AccountCommandReceiptClaim::Pending(_) =>
				return Err(AccountCommandRejectionDto::AuthReadbackMismatch),
		};
		let receipt = response.ok().and_then(|value| serde_json::from_value(value).ok());

		match receipt {
			Some(AttemptReceipt::Applied) => Ok(()),
			Some(AttemptReceipt::Rejected { reason }) => Err(reason),
			None => Err(AccountCommandRejectionDto::AuthReadbackMismatch),
		}
	}
}

#[derive(Deserialize, Serialize)]
pub(super) struct SwitchIntent {
	target: String,
	source: SourceIdentity,
}
impl SwitchIntent {
	pub(super) fn matches_target(&self, target: &ProviderIdentity) -> bool {
		self.target == target.account_id()
	}

	pub(super) fn matches_source(&self, snapshot: &SharedCodexAuthSnapshot) -> bool {
		match (&self.source, SourceIdentity::from_snapshot(snapshot)) {
			(SourceIdentity::Absent, SourceIdentity::Absent) => true,
			(SourceIdentity::Chatgpt(expected), SourceIdentity::Chatgpt(current)) =>
				expected == &current,
			_ => false,
		}
	}
}

#[derive(Deserialize, Serialize)]
struct SwitchSlot {
	owner: ServerId,
	request_id: IdempotencyKey,
	account_id: EntityId,
	intent: SwitchIntent,
	state: DeferredCodexAccountSwitchState,
	attempt: u64,
}
impl SwitchSlot {
	fn dto(&self) -> DeferredCodexAccountSwitchDto {
		DeferredCodexAccountSwitchDto {
			request_id: self.request_id.clone(),
			account_id: self.account_id.clone(),
			state: self.state,
		}
	}
}

struct LockedSlot<'a> {
	directory: &'a File,
	_guard: File,
}
impl<'a> LockedSlot<'a> {
	fn open(directory: &'a File) -> Result<Self, AccountLifecycleError> {
		let guard = auth_projection::lock_private_sidecar(directory, INTENT_LOCK, false)
			.map_err(account_service::projection_error)?
			.ok_or(AccountLifecycleError::CoordinatorUnavailable)?;

		Ok(Self { directory, _guard: guard })
	}

	fn read(&self) -> Result<Option<SwitchSlot>, AccountLifecycleError> {
		let Some(value) =
			auth_projection::read_private_sidecar(self.directory, INTENT_FILE, MAX_INTENT_BYTES)
				.map_err(account_service::projection_error)?
		else {
			return Ok(None);
		};

		serde_json::from_slice(&value).map_err(|_| AccountLifecycleError::CoordinatorUnavailable)
	}

	fn write(&self, slot: Option<&SwitchSlot>) -> Result<(), AccountLifecycleError> {
		let value =
			serde_json::to_vec(&slot).map_err(|_| AccountLifecycleError::CoordinatorUnavailable)?;

		auth_projection::replace_private_sidecar(self.directory, INTENT_FILE, &value)
			.map_err(account_service::projection_error)
	}
}

pub(super) fn pending_switch_at(
	directory: &File,
	owner: &ServerId,
) -> Option<DeferredCodexAccountSwitchDto> {
	let slot = LockedSlot::open(directory).ok()?.read().ok()??;

	(&slot.owner == owner).then(|| slot.dto())
}

fn matching_request<'a>(
	slot: Option<&'a SwitchSlot>,
	owner: &ServerId,
	request_id: &IdempotencyKey,
	account_id: &EntityId,
) -> Result<Option<&'a SwitchSlot>, AccountLifecycleError> {
	let Some(slot) = slot.filter(|slot| &slot.owner == owner && &slot.request_id == request_id)
	else {
		return Ok(None);
	};

	if &slot.account_id != account_id {
		return Err(AccountLifecycleError::InvalidOperation);
	}

	Ok(Some(slot))
}

fn finish_attempt(
	directory: &File,
	attempt: &mut SwitchSlot,
	outcome: Result<(), AccountCommandRejectionDto>,
) -> Result<Option<Duration>, AccountLifecycleError> {
	let storage = LockedSlot::open(directory)?;
	let latest = storage.read()?;

	if matching_request(latest.as_ref(), &attempt.owner, &attempt.request_id, &attempt.account_id)?
		.is_none()
	{
		return Ok(Some(Duration::ZERO));
	}

	let delay = match outcome {
		Ok(()) => {
			storage.write(None)?;

			return Ok(None);
		},
		Err(AccountCommandRejectionDto::CodexIsRunning) => {
			attempt.attempt =
				attempt.attempt.checked_add(1).ok_or(AccountLifecycleError::InvalidOperation)?;
			attempt.state = DeferredCodexAccountSwitchState::Waiting;

			WAITING_POLL
		},
		Err(reason) => {
			attempt.state = DeferredCodexAccountSwitchState::Blocked { reason };

			BLOCKED_POLL
		},
	};

	storage.write(Some(attempt))?;

	Ok(Some(delay))
}

fn switch_rejection(error: CommandError) -> AccountCommandRejectionDto {
	match error {
		CommandError::AccountCommandRejected { rejection, .. } => rejection,
		_ => AccountCommandRejectionDto::AuthReadbackMismatch,
	}
}
