//! Atomic, revision-bound direct usage observations.

use rusqlite::{self, Connection, OptionalExtension as _, TransactionBehavior};

use crate::{SqliteStore, StoreError, error};
use decodex_core::{
	AccountId, AccountQuotaDisposition, AccountQuotaWindowObservation, AccountUsageConditions,
	AccountUsageObservation,
};

impl SqliteStore {
	/// Commit permission and fresh windows together, only for the exact current account revision.
	/// Old responses cannot overwrite a new credential's observations.
	pub async fn observe_account_usage(
		&self,
		account_id: &AccountId,
		observation: AccountUsageObservation,
		windows: [Option<AccountQuotaWindowObservation>; 2],
	) -> Result<bool, StoreError> {
		if observation.account_revision <= 0 || observation.observed_at_unix_micros <= 0 {
			return Err(StoreError::InvalidInput("invalid usage observation"));
		}

		let account_id = account_id.clone();

		self.run(move |connection| {
			let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate).map_err(error::sqlite_error)?;
			let current: bool = tx.query_row(
				"SELECT EXISTS(SELECT 1 FROM accounts WHERE account_id=?1 AND revision=?2 AND tombstoned_at_micros IS NULL)",
				rusqlite::params![account_id.as_str(), observation.account_revision], |row| row.get(0)).map_err(error::sqlite_error)?;

			if !current { return Ok(false); }

			let prior = read_usage_observation(&tx, &account_id)?;

			if prior.is_some_and(|prior| prior.observed_at_unix_micros >= observation.observed_at_unix_micros) {
				return Ok(false);
			}
			if prior.is_none_or(|prior| prior.account_revision != observation.account_revision) {
				// A partial observation must not relabel the previous credential's windows.
				tx.execute("DELETE FROM account_quota_facts WHERE account_id=?1", [account_id.as_str()]).map_err(error::sqlite_error)?;
			}

			for (index, window) in windows.into_iter().enumerate() {
				if let Some(window) = window {
					write_window(&tx, &account_id, observation.observed_at_unix_micros, if index == 0 { 300 } else { 10_080 }, window)?;
				}
			}

			tx.execute("INSERT INTO account_usage_observations(account_id,account_revision,observed_at_micros,ordinary_usage_allowed,has_credits,unlimited_credits,spend_control_reached,rate_limit_reached)
			 VALUES (?1,?2,?3,?4,?5,?6,?7,?8) ON CONFLICT(account_id) DO UPDATE SET account_revision=excluded.account_revision,
			 observed_at_micros=excluded.observed_at_micros,ordinary_usage_allowed=excluded.ordinary_usage_allowed,has_credits=excluded.has_credits,unlimited_credits=excluded.unlimited_credits,spend_control_reached=excluded.spend_control_reached,rate_limit_reached=excluded.rate_limit_reached",
			 rusqlite::params![account_id.as_str(), observation.account_revision, observation.observed_at_unix_micros, observation.ordinary_usage_allowed, observation.conditions.has_credits, observation.conditions.unlimited_credits, observation.conditions.spend_control_reached, observation.conditions.rate_limit_reached]).map_err(error::sqlite_error)?;
			tx.execute("UPDATE accounts SET state=CASE WHEN ?2=0 THEN 'depleted' WHEN ?2=1 THEN 'available'
			 WHEN EXISTS(SELECT 1 FROM account_quota_facts WHERE account_id=?1 AND error_code IS NULL AND used_percent>=100)
			 THEN 'depleted' ELSE 'available' END, updated_at_micros=?3 WHERE account_id=?1",
			 rusqlite::params![account_id.as_str(), observation.conditions.ordinary_requests_allowed(observation.ordinary_usage_allowed), observation.observed_at_unix_micros]).map_err(error::sqlite_error)?;
			tx.commit().map_err(error::sqlite_error)?;

			Ok(true)
		}).await
	}
}

pub(crate) fn read_usage_observation(
	connection: &Connection,
	account_id: &AccountId,
) -> Result<Option<AccountUsageObservation>, StoreError> {
	Ok(connection.query_row(
		"SELECT account_revision, observed_at_micros, ordinary_usage_allowed, has_credits, unlimited_credits, spend_control_reached, rate_limit_reached FROM account_usage_observations WHERE account_id=?1",
		[account_id.as_str()], |row| Ok(AccountUsageObservation {
			account_revision: row.get(0)?, observed_at_unix_micros: row.get(1)?, ordinary_usage_allowed: row.get(2)?,
			conditions: AccountUsageConditions { has_credits: row.get(3)?, unlimited_credits: row.get(4)?, spend_control_reached: row.get(5)?, rate_limit_reached: row.get(6)? },
		})
	).optional().map_err(error::sqlite_error)?)
}

pub(crate) fn invalidate_usage(
	connection: &Connection,
	account: &str,
	revision: i64,
	now: i64,
) -> Result<(), StoreError> {
	connection.execute("INSERT INTO account_usage_observations(account_id,account_revision,observed_at_micros)
	 VALUES (?1,?2,?3) ON CONFLICT(account_id) DO UPDATE SET account_revision=excluded.account_revision,
	 observed_at_micros=excluded.observed_at_micros,ordinary_usage_allowed=NULL,has_credits=NULL,
	 unlimited_credits=NULL,spend_control_reached=NULL,rate_limit_reached=NULL
	 WHERE account_usage_observations.observed_at_micros<excluded.observed_at_micros",
	 rusqlite::params![account,revision,now]).map_err(error::sqlite_error)?;

	for duration in [300, 10_080] {
		connection.execute("INSERT INTO account_quota_facts(account_id,duration_minutes,error_code,observed_at_micros)
		 VALUES (?1,?2,'provider_unavailable',?3) ON CONFLICT(account_id,duration_minutes) DO UPDATE SET
		 used_percent=NULL,resets_at_micros=NULL,error_code=excluded.error_code,
		 observed_at_micros=excluded.observed_at_micros,not_applicable=0
		 WHERE account_quota_facts.observed_at_micros<excluded.observed_at_micros",
		 rusqlite::params![account,duration,now]).map_err(error::sqlite_error)?;
	}

	Ok(())
}

fn write_window(
	connection: &Connection,
	account_id: &AccountId,
	now: i64,
	duration: u32,
	window: AccountQuotaWindowObservation,
) -> Result<(), StoreError> {
	if window.duration_minutes != duration || window.observed_at_unix_micros != Some(now) {
		return Err(StoreError::InvalidInput("invalid usage window"));
	}

	let (used, resets, absent) = match window.disposition {
		AccountQuotaDisposition::Current(fact)
			if fact.duration_minutes == duration && fact.resets_at_unix_micros > now =>
			(Some(i64::from(fact.used_percent)), Some(fact.resets_at_unix_micros), false),
		AccountQuotaDisposition::NotApplicable if duration == 300 => (None, None, true),
		_ => return Err(StoreError::InvalidInput("invalid usage window")),
	};
	let changed = connection.execute("INSERT INTO account_quota_facts(account_id,duration_minutes,used_percent,resets_at_micros,error_code,observed_at_micros,not_applicable)
	 VALUES (?1,?2,?3,?4,NULL,?5,?6) ON CONFLICT(account_id,duration_minutes) DO UPDATE SET used_percent=excluded.used_percent,
	 resets_at_micros=excluded.resets_at_micros,error_code=NULL,observed_at_micros=excluded.observed_at_micros,not_applicable=excluded.not_applicable
	 WHERE excluded.observed_at_micros >= account_quota_facts.observed_at_micros",
	 rusqlite::params![account_id.as_str(), i64::from(duration), used, resets, now, absent]).map_err(error::sqlite_error)?;

	if changed == 1 { Ok(()) } else { Err(StoreError::InvalidInput("older usage window")) }
}

#[cfg(test)]
mod tests {
	use crate::account_usage::{
		self, AccountId, AccountQuotaDisposition, AccountQuotaWindowObservation,
		AccountUsageObservation, SqliteStore,
	};
	use decodex_core::{AccountQuotaWindow, DecodexRoot};

	#[tokio::test]
	async fn credits_remain_distinct_from_included_permission_after_reopen() {
		let directory = tempfile::tempdir().unwrap();
		let root = DecodexRoot::new(directory.path().canonicalize().unwrap()).unwrap();
		let store = SqliteStore::open(&root.paths()).unwrap();
		let account = AccountId::new("10000000-0000-4000-8000-000000000001").unwrap();
		let id = account.clone();

		store.run(move |connection| {
			connection.execute("INSERT INTO account_identities VALUES (?1,1)", [id.as_str()]).unwrap();
			connection.execute("INSERT INTO accounts (account_id,display_label,enabled,state,revision,provider,provider_account_id,created_at_micros,updated_at_micros) VALUES (?1,'test',1,'available',1,'chatgpt','provider',1,1)", [id.as_str()]).unwrap();

			Ok(())
		}).await.unwrap();

		let observation = AccountUsageObservation {
			account_revision: 1,
			observed_at_unix_micros: 100,
			ordinary_usage_allowed: Some(false),
			conditions: decodex_core::AccountUsageConditions {
				has_credits: Some(true),
				unlimited_credits: Some(false),
				spend_control_reached: Some(false),
				rate_limit_reached: None,
			},
		};

		assert!(store.observe_account_usage(&account, observation, [None, None]).await.unwrap());

		let reopened = SqliteStore::open(&root.paths()).unwrap();

		reopened
			.run(move |connection| {
				assert_eq!(
					account_usage::read_usage_observation(connection, &account)?,
					Some(observation)
				);

				let state: String = connection
					.query_row("SELECT state FROM accounts", [], |row| row.get(0))
					.unwrap();

				assert_eq!(state, "available");

				Ok(())
			})
			.await
			.unwrap();
	}

	#[tokio::test]
	async fn permission_and_windows_survive_restart_and_reject_rotated_or_older_responses() {
		let directory = tempfile::tempdir().unwrap();
		let root = DecodexRoot::new(directory.path().canonicalize().unwrap()).unwrap();
		let store = SqliteStore::open(&root.paths()).unwrap();
		let account = AccountId::new("10000000-0000-4000-8000-000000000001").unwrap();
		let id = account.clone();

		store.run(move |connection| {
			connection.execute("INSERT INTO account_identities VALUES (?1,1)", [id.as_str()]).unwrap();
			connection.execute("INSERT INTO accounts (account_id,display_label,enabled,state,revision,provider,provider_account_id,created_at_micros,updated_at_micros) VALUES (?1,'test',1,'available',1,'chatgpt','provider',1,1)", [id.as_str()]).unwrap();

			Ok(())
		}).await.unwrap();

		let observation = AccountUsageObservation {
			account_revision: 1,
			observed_at_unix_micros: 100,
			ordinary_usage_allowed: Some(false),
			conditions: Default::default(),
		};
		let window = AccountQuotaWindowObservation {
			duration_minutes: 10_080,
			observed_at_unix_micros: Some(100),
			disposition: AccountQuotaDisposition::Current(
				AccountQuotaWindow::new(10_080, 0, i64::MAX).unwrap(),
			),
		};

		assert!(
			store.observe_account_usage(&account, observation, [None, Some(window)]).await.unwrap()
		);

		let reopened = SqliteStore::open(&root.paths()).unwrap();
		let id = account.clone();

		reopened
			.run(move |connection| {
				assert_eq!(
					account_usage::read_usage_observation(connection, &id)?,
					Some(observation)
				);

				let state: String = connection
					.query_row("SELECT state FROM accounts", [], |row| row.get(0))
					.unwrap();

				assert_eq!(state, "depleted");

				let used: i64 = connection
					.query_row("SELECT used_percent FROM account_quota_facts", [], |row| row.get(0))
					.unwrap();

				assert_eq!(used, 0, "denial never fabricates a utilization percentage");

				connection.execute("UPDATE accounts SET revision=2", []).unwrap();

				Ok(())
			})
			.await
			.unwrap();

		assert!(
			!reopened
				.observe_account_usage(
					&account,
					AccountUsageObservation {
						observed_at_unix_micros: 200,
						ordinary_usage_allowed: Some(true),
						..observation
					},
					[None, None]
				)
				.await
				.unwrap()
		);

		let successor = AccountUsageObservation {
			account_revision: 2,
			observed_at_unix_micros: 300,
			ordinary_usage_allowed: None,
			conditions: Default::default(),
		};

		assert!(reopened.observe_account_usage(&account, successor, [None, None]).await.unwrap());
		assert!(
			!reopened
				.observe_account_usage(
					&account,
					AccountUsageObservation { observed_at_unix_micros: 299, ..successor },
					[None, None]
				)
				.await
				.unwrap()
		);

		let id = account.clone();

		reopened
			.run(move |connection| {
				assert_eq!(
					account_usage::read_usage_observation(connection, &id)?,
					Some(successor)
				);

				let count: i64 = connection
					.query_row("SELECT count(*) FROM account_quota_facts", [], |row| row.get(0))
					.unwrap();

				assert_eq!(count, 0, "a new revision cannot inherit the old credential's windows");

				Ok(())
			})
			.await
			.unwrap();

		assert_window_write_rolls_back(&reopened, account, successor).await;
	}

	async fn assert_window_write_rolls_back(
		store: &SqliteStore,
		account: AccountId,
		successor: AccountUsageObservation,
	) {
		let first = AccountQuotaWindowObservation {
			duration_minutes: 300,
			observed_at_unix_micros: Some(400),
			disposition: AccountQuotaDisposition::Current(
				AccountQuotaWindow::new(300, 25, i64::MAX).unwrap(),
			),
		};
		// The first window writes successfully; the second has the wrong duration.
		let invalid = first;

		assert!(
			store
				.observe_account_usage(
					&account,
					AccountUsageObservation {
						observed_at_unix_micros: 400,
						ordinary_usage_allowed: Some(true),
						..successor
					},
					[Some(first), Some(invalid)]
				)
				.await
				.is_err()
		);

		store
			.run(move |connection| {
				assert_eq!(
					account_usage::read_usage_observation(connection, &account)?,
					Some(successor),
					"invalid window rolls back the entire observation"
				);

				let count: i64 = connection
					.query_row("SELECT count(*) FROM account_quota_facts", [], |row| row.get(0))
					.unwrap();

				assert_eq!(
					count, 0,
					"the first window must roll back with the rejected second window"
				);

				Ok(())
			})
			.await
			.unwrap();
	}
}
