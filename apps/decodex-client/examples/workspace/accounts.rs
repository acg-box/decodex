//! Disposable accounts. This fixture has no credentials and cannot project a login.
use super::now;
use decodex_protocol::{
	AccountCredentialBindingDto, AccountDto, AccountLifecycleReadinessDto,
	AccountObservationSignal, AccountObservedStateDto, AccountProfileDto, AccountProfileEmailDto,
	AccountProfileResult, AccountProviderDto, AccountQuotaStateDto, AccountQuotaWindowDto,
	AccountsResult, CodexAuthProjectionResult, CommandPayload as Command,
	DeferredCodexAccountSwitchDto as Pending, DeferredCodexAccountSwitchState as SwitchState,
	EntityId, EntityRevision, IdempotencyKey, QueryPayload as Query, QueryResultPayload as Reply,
	ResultPayload, Sha256Digest, WireText,
};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Fixture {
	rows: Vec<AccountDto>,
	active: usize,
	pending: Option<(Pending, Instant)>,
	generation: u64,
	auto_activate: bool,
	settings_revision: u64,
}

impl Fixture {
	pub(super) fn sample() -> Self {
		let observed = now();
		let quota = |duration_minutes, used_percent| AccountQuotaWindowDto {
			duration_minutes,
			observed_at_unix_micros: Some(observed),
			result: AccountQuotaStateDto::Current {
				used_percent,
				resets_at_unix_micros: observed + i64::from(duration_minutes) * 36_000_000,
			},
		};
		let rows = ["North Lab", "South Lab"]
			.into_iter()
			.enumerate()
			.map(|(index, name)| {
				let id = format!("00000000-0000-4000-8000-00000000000{}", index + 1);
				AccountDto {
					account_id: EntityId::new(&id).expect("example identity"),
					alias: WireText::new(name).expect("example alias"),
					enabled: true,
					account_revision: EntityRevision(1),
					observed_state: AccountObservedStateDto::Available,
					lifecycle_readiness: AccountLifecycleReadinessDto::Ready,
					credential_binding: Some(AccountCredentialBindingDto {
						schema_version: 1,
						version: 1,
						fingerprint_sha256: Sha256Digest::new(format!("{:064x}", index + 1))
							.expect("example digest"),
						provider: AccountProviderDto::Chatgpt,
						provider_account_id: WireText::new(id).expect("provider identity"),
					}),
					unsettled_operation: None,
					credits: None,
					five_hour_quota: quota(300, if index == 0 { 23 } else { 48 }),
					seven_day_quota: quota(10_080, if index == 0 { 41 } else { 17 }),
				}
			})
			.collect();
		Self { rows, generation: 1, settings_revision: 1, ..Self::default() }
	}

	pub(super) fn observe(&mut self) -> u64 {
		if let Some((request, deadline)) = &self.pending
			&& Instant::now() >= *deadline
			&& let Some(i) = self.rows.iter().position(|row| row.account_id == request.account_id)
		{
			self.active = i;
			self.pending = None;
			self.generation += 1;
		}
		self.generation
	}

	fn settings(&self) -> decodex_protocol::DesktopSettingsDto {
		decodex_protocol::DesktopSettingsDto {
			auto_activate_quota: self.auto_activate,
			revision: EntityRevision(self.settings_revision.max(1)),
		}
	}

	pub(super) fn query(&self, request: Query) -> Option<Reply> {
		Some(match request {
			Query::GetDesktopSettings => Reply::DesktopSettings(
				decodex_protocol::DesktopSettingsResult::Available(self.settings()),
			),
			Query::ListAccounts => Reply::Accounts(AccountsResult::Available {
				accounts: self.rows.clone(),
				routing: None,
			}),
			Query::GetCodexAuthProjection => {
				let row = self.rows.get(self.active)?;
				Reply::CodexAuthProjection(CodexAuthProjectionResult::Current {
					account_id: row.account_id.clone(),
					account_revision: row.account_revision,
					projection_digest: Sha256Digest::new("a".repeat(64)).ok()?,
				})
			},
			Query::GetAccountProfile { account_id, .. } => {
				let row = self.rows.iter().find(|r| r.account_id == account_id)?;
				Reply::AccountProfile(AccountProfileResult::Current(Box::new(AccountProfileDto {
					account_id,
					account_revision: row.account_revision,
					observed_at_unix_micros: row.five_hour_quota.observed_at_unix_micros?,
					email: AccountProfileEmailDto::Redacted,
					plan_type: Some(WireText::new("pro").ok()?),
					display_name: None,
					username: None,
					lifetime_tokens: Some(5_400_000),
					peak_daily_tokens: Some(126_000),
					longest_task_seconds: Some(2240),
					current_streak_days: Some(2),
					longest_streak_days: Some(8),
					daily_usage: vec![],
				})))
			},
			Query::GetDeferredCodexAccountSwitch =>
				Reply::DeferredCodexAccountSwitch(self.pending.as_ref().map(|(p, _)| p.clone())),
			Query::WaitForAccountObservation { .. } =>
				Reply::AccountObservation(AccountObservationSignal::new(self.generation)),
			_ => return None,
		})
	}

	pub(super) fn accept(
		&mut self,
		command: Command,
		key: IdempotencyKey,
		expected: Option<EntityRevision>,
	) -> Option<ResultPayload> {
		self.observe();
		match command {
			Command::SetDesktopSettings { auto_activate_quota }
				if expected == Some(self.settings().revision) =>
			{
				self.auto_activate = auto_activate_quota;
				self.settings_revision = self.settings().revision.0 + 1;
				return Some(ResultPayload::DesktopSettingsChanged { settings: self.settings() });
			},
			Command::DeferCodexAccountSwitch { account_id }
				if self.rows.iter().any(|r| r.account_id == account_id) =>
			{
				self.pending = Some((
					Pending { request_id: key, account_id, state: SwitchState::Waiting },
					Instant::now() + Duration::from_secs(4),
				));
			},
			Command::CancelDeferredCodexAccountSwitch { account_id, request_id }
				if self.pending.as_ref().is_some_and(|(p, _)| {
					p.account_id == account_id && p.request_id == request_id
				}) =>
			{
				self.pending = None;
			},
			_ => return None,
		}
		self.generation += 1;
		Some(ResultPayload::DeferredCodexAccountSwitchChanged {
			pending: self.pending.as_ref().map(|(p, _)| p.clone()),
		})
	}
}
