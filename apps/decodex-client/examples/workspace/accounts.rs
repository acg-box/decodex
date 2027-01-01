//! Disposable accounts. This fixture has no credentials and cannot project a login.
use std::{
	env,
	sync::OnceLock,
	time::{Duration, Instant},
};

use decodex_protocol::{
	AccountCredentialBindingDto, AccountDto, AccountLifecycleReadinessDto,
	AccountObservationSignal, AccountObservedStateDto, AccountProfileDto, AccountProfileEmailDto,
	AccountProfileErrorDto, AccountProfileResult, AccountProviderDto, AccountQuotaStateDto,
	AccountQuotaWindowDto, AccountResetCardOperationResult, AccountSelectionModeDto,
	AccountsResult, CodexAuthProjectionResult, CommandPayload, DeferredCodexAccountSwitchDto,
	DeferredCodexAccountSwitchState, DesktopSettingsResult, EntityId, EntityRevision,
	IdempotencyKey, QueryPayload, QueryResultPayload, ResetCardDescriptorDto, ResetCardError,
	ResetCardInventoryResult, ResetCardObservationDto, ResetCardOperationResult,
	ResetCardOperationView, ResetCardOutcome, ResultPayload, Sha256Digest, WireText,
};

#[derive(Default)]
pub(super) struct Fixture {
	rows: Vec<AccountDto>,
	active: usize,
	pending: Option<(DeferredCodexAccountSwitchDto, Instant)>,
	generation: u64,
	auto_activate: bool,
	settings_revision: u64,
	routing_revision: u64,
	first_card_read: OnceLock<Instant>,
	resets: Vec<(ResetCardOperationView, Instant)>,
}
impl Fixture {
	pub(super) fn sample() -> Self {
		let observed = crate::now();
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
			if request.state != ResetCardOperationResult::Prepared || Instant::now() < *at {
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

				ResetCardOutcome::Reset
			} else {
				ResetCardOutcome::NoCredit
			};

			request.state = ResetCardOperationResult::Completed { outcome };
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
			mode: AccountSelectionModeDto::Balanced,
			order: self.rows.iter().map(|r| r.account_id.clone()).collect(),
		}
	}

	pub(super) fn query(&self, request: QueryPayload) -> Option<QueryResultPayload> {
		Some(match request {
			QueryPayload::GetDesktopSettings => QueryResultPayload::DesktopSettings(
				DesktopSettingsResult::Available(self.settings()),
			),
			QueryPayload::ListAccounts => QueryResultPayload::Accounts(AccountsResult::Available {
				accounts: self.rows.clone(),
				routing: (!self.rows.is_empty()).then(|| self.routing()),
			}),
			QueryPayload::GetCodexAuthProjection =>
				QueryResultPayload::CodexAuthProjection(self.projection()?),
			QueryPayload::GetAccountProfile { account_id, .. } =>
				QueryResultPayload::AccountProfile(self.profile(account_id)?),
			QueryPayload::GetResetCards { account_id } => {
				let row = self.rows.iter().find(|r| r.account_id == account_id)?;

				if env::args().any(|s| s == "--cold-cards")
					&& self.first_card_read.get_or_init(Instant::now).elapsed()
						< Duration::from_secs(3)
				{
					return Some(QueryResultPayload::ResetCards(
						ResetCardInventoryResult::Unavailable {
							error: ResetCardError::ProviderUnavailable,
						},
					));
				}

				let observed = row.five_hour_quota.observed_at_unix_micros? / 1_000_000;
				let cards = if env::args().any(|s| s == "--cards") {
					(0..4)
						.map(|day| ResetCardObservationDto {
							descriptor: ResetCardDescriptorDto::new(
								observed - day,
								Some(observed + 86_400 * (day + 1)),
							)
							.expect("fixture card"),
						})
						.filter(|c| {
							!self.resets.iter().any(|(r, _)| {
								r.account_id == account_id
									&& r.descriptor == c.descriptor
									&& matches!(
										r.state,
										ResetCardOperationResult::Completed {
											outcome: ResetCardOutcome::Reset
										}
									)
							})
						})
						.collect::<Vec<_>>()
				} else {
					vec![]
				};

				QueryResultPayload::ResetCards(ResetCardInventoryResult::Available {
					account_id,
					account_revision: row.account_revision,
					reported_available_count: Some(cards.len() as u64),
					details_complete: true,
					cards,
					five_hour_quota: row.five_hour_quota,
					seven_day_quota: row.seven_day_quota,
				})
			},
			QueryPayload::GetAccountResetCardOperation { account_id } =>
				QueryResultPayload::AccountResetCardOperation(
					self.resets
						.iter()
						.rev()
						.find(|(r, _)| r.account_id == account_id)
						.map_or(AccountResetCardOperationResult::NotFound, |(r, _)| {
							AccountResetCardOperationResult::Found(r.clone())
						}),
				),
			QueryPayload::GetResetCardOperation { idempotency_key } =>
				QueryResultPayload::ResetCardOperation(
					self.resets
						.iter()
						.find(|(r, _)| r.idempotency_key == idempotency_key)
						.map_or(ResetCardOperationResult::NotFound, |(r, _)| r.state),
				),
			QueryPayload::GetDeferredCodexAccountSwitch =>
				QueryResultPayload::DeferredCodexAccountSwitch(
					self.pending.as_ref().map(|(p, _)| p.clone()),
				),
			QueryPayload::WaitForAccountObservation { .. } =>
				QueryResultPayload::AccountObservation(AccountObservationSignal::new(
					self.generation,
				)),
			_ => return None,
		})
	}

	fn profile(&self, account_id: EntityId) -> Option<AccountProfileResult> {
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
			longest_task_seconds: Some(2_240),
			current_streak_days: Some(2),
			longest_streak_days: Some(8),
			daily_usage: vec![],
		});

		Some(if !env::args().any(|s| s == "--activity-errors") {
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
	}

	pub(super) fn accept(
		&mut self,
		command: CommandPayload,
		key: IdempotencyKey,
		expected: Option<EntityRevision>,
	) -> Option<ResultPayload> {
		self.observe();

		match command {
			CommandPayload::ConsumeResetCard { account_id, descriptor }
				if env::args().any(|s| s == "--sample-resets") =>
			{
				let QueryResultPayload::ResetCards(ResetCardInventoryResult::Available {
					account_revision,
					cards,
					..
				}) = self.query(QueryPayload::GetResetCards { account_id: account_id.clone() })?
				else {
					return None;
				};

				if expected != Some(account_revision)
					|| !cards.iter().any(|c| c.descriptor == descriptor)
					|| self.resets.iter().any(|(r, _)| {
						r.idempotency_key == key || r.state == ResetCardOperationResult::Prepared
					}) {
					return None;
				}

				let state = ResetCardOperationResult::Prepared;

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
			CommandPayload::SetAccountOrder { order }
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
			CommandPayload::SetDesktopSettings { auto_activate_quota }
				if expected == Some(self.settings().revision) =>
			{
				self.auto_activate = auto_activate_quota;
				self.settings_revision = self.settings().revision.0 + 1;

				return Some(ResultPayload::DesktopSettingsChanged { settings: self.settings() });
			},
			CommandPayload::DeferCodexAccountSwitch { account_id }
				if self.rows.iter().any(|r| r.account_id == account_id) =>
			{
				self.pending = Some((
					DeferredCodexAccountSwitchDto {
						request_id: key,
						account_id,
						state: DeferredCodexAccountSwitchState::Waiting,
					},
					Instant::now() + Duration::from_secs(4),
				));
			},
			CommandPayload::CancelDeferredCodexAccountSwitch { account_id, request_id }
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
