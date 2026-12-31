//! Resolve the standing grant at ordinary turn admission.
use std::mem;

use rusqlite::{Connection, OptionalExtension as _};

use crate::{
	SqliteStore, StoreError, account_lifecycle,
	assistant::{self},
	error,
};
use decodex_core::assistant::{
	AssistantSpeedGrant, AssistantSpeedPolicy, AssistantSpeedScope, AssistantSpeedTier,
};

pub(super) const POLICY_KIND: &str = "assistant_internal_speed_policy";
pub(super) const POLICY_ID: &str = "speed";
pub(super) const MANUAL_KIND: &str = "assistant_internal_manual_speed";

const TEMPORARY_SIDE_CHAT: &str = "temporary_side_chat";

impl SqliteStore {
	/// Read the speed selected for this exact persistent Agent at turn admission.
	pub async fn assistant_speed_for_agent(
		&self,
		agent_id: String,
	) -> Result<Option<AssistantSpeedTier>, StoreError> {
		self.run(move |connection| {
			let snapshot = connection.transaction().map_err(error::sqlite_error)?;
			let owner = snapshot
				.query_row("SELECT id FROM agents WHERE assistant=1", [], |row| {
					row.get::<_, String>(0)
				})
				.optional()
				.map_err(error::sqlite_error)?;
			let Some(owner) = owner else { return Ok(None) };
			let Some(policy) = policy(&snapshot, &owner)? else { return Ok(None) };
			let Some(tier) = policy.tier else { return Ok(None) };

			if !speed_agent_exists(&snapshot, &agent_id)?
				|| !scope_includes(&snapshot, &policy.grant.scope, &agent_id)?
				|| assistant::current(&snapshot, &owner, MANUAL_KIND, &agent_id)?
					.is_some_and(|record| !record["value"].is_null())
			{
				return Ok(None);
			}

			Ok(Some(tier))
		})
		.await
	}
}

pub(super) fn policy(
	connection: &Connection,
	owner: &str,
) -> Result<Option<AssistantSpeedPolicy>, StoreError> {
	assistant::current(connection, owner, POLICY_KIND, POLICY_ID)?
		.map(|mut record| {
			serde_json::from_value(record["value"].take()).map_err(|_| assistant::invalid())
		})
		.transpose()
		.map(Option::flatten)
}

pub(super) fn manual_agents(
	connection: &Connection,
	owner: &str,
) -> Result<Vec<String>, StoreError> {
	assistant::records(connection, owner, MANUAL_KIND)
}

pub(super) fn temporary_side_chat_ids(connection: &Connection) -> Result<Vec<String>, StoreError> {
	let mut statement = connection
		.prepare(
			"SELECT a.id FROM agents a WHERE EXISTS(
				SELECT 1 FROM agent_inbox_events WHERE work_item_id=a.id AND event_kind=?1
			) ORDER BY a.id",
		)
		.map_err(error::sqlite_error)?;
	let ids = statement
		.query_map([TEMPORARY_SIDE_CHAT], |row| row.get(0))
		.map_err(error::sqlite_error)?
		.collect::<Result<Vec<_>, _>>()
		.map_err(error::sqlite_error)?;

	Ok(ids)
}

pub(super) fn require_speed_agent(
	connection: &Connection,
	agent_id: &str,
) -> Result<(), StoreError> {
	assistant::bounded(agent_id, 512)?;

	if !speed_agent_exists(connection, agent_id)? {
		return Err(assistant::invalid());
	}

	Ok(())
}

pub(super) fn configure(
	connection: &Connection,
	grant: Option<&AssistantSpeedGrant>,
) -> Result<Option<AssistantSpeedPolicy>, StoreError> {
	let Some(grant) = grant else { return Ok(None) };

	match &grant.scope {
		AssistantSpeedScope::All => {},
		AssistantSpeedScope::Agent { agent_id } => require_speed_agent(connection, agent_id)?,
		AssistantSpeedScope::Project { project_id } => {
			assistant::bounded(project_id, 512)?;

			let exists = connection
				.query_row(
					"SELECT EXISTS(SELECT 1 FROM projects WHERE id=?1)",
					[project_id],
					|row| row.get::<_, bool>(0),
				)
				.map_err(error::sqlite_error)?;

			if !exists {
				return Err(assistant::invalid());
			}
		},
	}

	Ok(Some(AssistantSpeedPolicy {
		grant: grant.clone(),
		grant_revision: account_lifecycle::random_uuid_v4()?,
		tier: None,
		previous_tier: None,
	}))
}

pub(super) fn select(
	connection: &Connection,
	owner: &str,
	grant_revision: &str,
	tier: AssistantSpeedTier,
) -> Result<AssistantSpeedPolicy, StoreError> {
	let mut policy = current_revision(connection, owner, grant_revision)?;

	if tier > policy.grant.maximum {
		return Err(StoreError::InvalidInput("Speed exceeds the Assistant's authorized limit."));
	}
	if policy.tier != Some(tier) {
		policy.previous_tier = policy.tier.replace(tier);
	}

	Ok(policy)
}

pub(super) fn undo(
	connection: &Connection,
	owner: &str,
	grant_revision: &str,
) -> Result<AssistantSpeedPolicy, StoreError> {
	let mut policy = current_revision(connection, owner, grant_revision)?;

	mem::swap(&mut policy.tier, &mut policy.previous_tier);

	// An in-flight Assistant decision prepared before a direct user undo is stale.
	policy.grant_revision = account_lifecycle::random_uuid_v4()?;

	Ok(policy)
}

fn speed_agent_exists(connection: &Connection, agent_id: &str) -> Result<bool, StoreError> {
	connection
		.query_row(
			"SELECT EXISTS(
				SELECT 1 FROM agents a WHERE a.id=?1 AND NOT EXISTS(
					SELECT 1 FROM agent_inbox_events
					WHERE work_item_id=a.id AND event_kind=?2
				)
			)",
			[agent_id, TEMPORARY_SIDE_CHAT],
			|row| row.get(0),
		)
		.map_err(|error| error::sqlite_error(error).into())
}

fn current_revision(
	connection: &Connection,
	owner: &str,
	grant_revision: &str,
) -> Result<AssistantSpeedPolicy, StoreError> {
	policy(connection, owner)?.filter(|policy| policy.grant_revision == grant_revision).ok_or(
		StoreError::InvalidInput(
			"Assistant Speed authorization changed. Refresh the current grant.",
		),
	)
}

fn scope_includes(
	connection: &Connection,
	scope: &AssistantSpeedScope,
	agent_id: &str,
) -> Result<bool, StoreError> {
	match scope {
		AssistantSpeedScope::All => Ok(true),
		AssistantSpeedScope::Agent { agent_id: granted } => Ok(granted == agent_id),
		AssistantSpeedScope::Project { project_id } => connection
			.query_row(
				"SELECT EXISTS(SELECT 1 FROM project_agents WHERE agent_id=?1 AND project_id=?2)",
				rusqlite::params![agent_id, project_id],
				|row| row.get(0),
			)
			.map_err(|error| error::sqlite_error(error).into()),
	}
}
