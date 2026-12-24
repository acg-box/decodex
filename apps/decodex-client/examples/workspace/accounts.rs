//! Disposable accounts. This fixture has no credentials and cannot project a login.
use super::now;
use decodex_protocol::{
	AccountCredentialBindingDto, AccountDto, AccountLifecycleReadinessDto,
	AccountObservationSignal, AccountObservedStateDto, AccountProfileDto, AccountProfileEmailDto,
	AccountProfileResult, AccountProviderDto, AccountQuotaStateDto, AccountQuotaWindowDto,
	AccountsResult, CodexAuthProjectionResult, CommandPayload as Command,
	DeferredCodexAccountSwitchDto as Pending, DeferredCodexAccountSwitchState as SwitchState,
	EntityId, EntityRevision, IdempotencyKey, QueryPayload as Query, QueryResultPayload as Reply,
	ResetCardOperationResult as Operation, ResetCardOperationView, ResetCardOutcome as Outcome,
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
	routing_revision: u64,
	first_card_read: std::sync::OnceLock<Instant>,
	resets: Vec<(ResetCardOperationView, Instant)>,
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
		Self { rows, generation: 1, settings_revision: 1, routing_revision: 1, ..Self::default() }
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
		for (request, at) in &mut self.resets {
			if request.state != Operation::Prepared || Instant::now() < *at {
				continue;
			}
			let Some(row) = self.rows.iter_mut().find(|r| r.account_id == request.account_id)
			else {
				continue;
			};
			let outcome = if row.alias.as_str() == "North Lab" {
				for window in [&mut row.five_hour_quota, &mut row.seven_day_quota] {
					if let AccountQuotaStateDto::Current { used_percent, .. } = &mut window.result {
						*used_percent = 0;
					}
				}
				Outcome::Reset
			} else {
				Outcome::NoCredit
			};
			request.state = Operation::Completed { outcome };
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

	fn projection(&self) -> Option<CodexAuthProjectionResult> {
		if self.rows.is_empty() {
			return Some(CodexAuthProjectionResult::Unmanaged);
		}

		let row = self.rows.get(self.active)?;

		Some(CodexAuthProjectionResult::Current {
			account_id: row.account_id.clone(),
			account_revision: row.account_revision,
			projection_digest: Sha256Digest::new("a".repeat(64)).ok()?,
		})
	}

	fn routing(&self) -> decodex_protocol::AccountRoutingControlDto {
		decodex_protocol::AccountRoutingControlDto {
			revision: EntityRevision(self.routing_revision),
			mode: decodex_protocol::AccountSelectionModeDto::Balanced,
			order: self.rows.iter().map(|r| r.account_id.clone()).collect(),
		}
	}

	pub(super) fn query(&self, request: Query) -> Option<Reply> {
		Some(match request {
			Query::GetDesktopSettings => Reply::DesktopSettings(
				decodex_protocol::DesktopSettingsResult::Available(self.settings()),
			),
			Query::ListAccounts => Reply::Accounts(AccountsResult::Available {
				accounts: self.rows.clone(),
				routing: (!self.rows.is_empty()).then(|| self.routing()),
			}),
			Query::GetCodexAuthProjection => Reply::CodexAuthProjection(self.projection()?),
			Query::GetAccountProfile { account_id, .. } => {
				let row = self.rows.iter().find(|r| r.account_id == account_id)?;
				let profile = Box::new(AccountProfileDto {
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
				});
				use decodex_protocol::AccountProfileErrorDto;
				Reply::AccountProfile(if !std::env::args().any(|s| s == "--activity-errors") {
					AccountProfileResult::Current(profile)
				} else if row.alias.as_str() == "North Lab" {
					AccountProfileResult::Cached {
						profile,
						refresh_error: AccountProfileErrorDto::ProviderUnavailable,
					}
				} else {
					AccountProfileResult::Unavailable {
						error: AccountProfileErrorDto::Unauthorized,
						email: profile.email,
						plan_type: profile.plan_type,
					}
				})
			},
			Query::GetResetCards { account_id } => {
				use decodex_protocol::{
					ResetCardDescriptorDto, ResetCardInventoryResult, ResetCardObservationDto,
				};
				let row = self.rows.iter().find(|r| r.account_id == account_id)?;
				if std::env::args().any(|s| s == "--cold-cards")
					&& self.first_card_read.get_or_init(Instant::now).elapsed()
						< Duration::from_secs(3)
				{
					return Some(Reply::ResetCards(ResetCardInventoryResult::Unavailable {
						error: decodex_protocol::ResetCardError::ProviderUnavailable,
					}));
				}
				let observed = row.five_hour_quota.observed_at_unix_micros? / 1_000_000;
				let cards = if std::env::args().any(|s| s == "--cards") {
					(0..4)
						.map(|day| ResetCardObservationDto {
							descriptor: ResetCardDescriptorDto::new(
								observed - day,
								Some(observed + 86400 * (day + 1)),
							)
							.expect("fixture card"),
						})
						.filter(|c| {
							!self.resets.iter().any(|(r, _)| {
								r.account_id == account_id
									&& r.descriptor == c.descriptor
									&& matches!(
										r.state,
										Operation::Completed { outcome: Outcome::Reset }
									)
							})
						})
						.collect::<Vec<_>>()
				} else {
					vec![]
				};
				Reply::ResetCards(ResetCardInventoryResult::Available {
					account_id,
					account_revision: row.account_revision,
					reported_available_count: Some(cards.len() as u64),
					details_complete: true,
					cards,
					five_hour_quota: row.five_hour_quota,
					seven_day_quota: row.seven_day_quota,
				})
			},
			Query::GetAccountResetCardOperation { account_id } => {
				use decodex_protocol::AccountResetCardOperationResult as Result;
				Reply::AccountResetCardOperation(
					self.resets
						.iter()
						.rev()
						.find(|(r, _)| r.account_id == account_id)
						.map_or(Result::NotFound, |(r, _)| Result::Found(r.clone())),
				)
			},
			Query::GetResetCardOperation { idempotency_key } => Reply::ResetCardOperation(
				self.resets
					.iter()
					.find(|(r, _)| r.idempotency_key == idempotency_key)
					.map_or(Operation::NotFound, |(r, _)| r.state),
			),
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
			Command::ConsumeResetCard { account_id, descriptor }
				if std::env::args().any(|s| s == "--sample-resets") =>
			{
				let Reply::ResetCards(decodex_protocol::ResetCardInventoryResult::Available {
					account_revision,
					cards,
					..
				}) = self.query(Query::GetResetCards { account_id: account_id.clone() })?
				else {
					return None;
				};
				if expected != Some(account_revision)
					|| !cards.iter().any(|c| c.descriptor == descriptor)
					|| self
						.resets
						.iter()
						.any(|(r, _)| r.idempotency_key == key || r.state == Operation::Prepared)
				{
					return None;
				}
				let state = Operation::Prepared;
				self.resets.push((
					ResetCardOperationView {
						account_id: account_id.clone(),
						account_revision,
						descriptor,
						idempotency_key: key,
						state,
					},
					Instant::now() + Duration::from_millis(750),
				));
				return Some(ResultPayload::ResetCardOperationAccepted {
					account_id,
					descriptor,
					state,
				});
			},
			Command::SetAccountOrder { order }
				if expected == Some(EntityRevision(self.routing_revision))
					&& order.len() == self.rows.len()
					&& self.rows.iter().all(|a| order.contains(&a.account_id)) =>
			{
				let active = self.rows[self.active].account_id.clone();
				self.rows.sort_by_key(|a| order.iter().position(|id| id == &a.account_id));
				self.active = self.rows.iter().position(|item| item.account_id == active)?;
				self.routing_revision += 1;
				self.generation += 1;
				return Some(ResultPayload::AccountRoutingChanged { routing: self.routing() });
			},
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
