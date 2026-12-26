//! Typed decoding for authenticated Codex and direct account reads.
//!
//! This module contains no HTTP client, credential, process, or UI code.

mod rate_limits;

use std::{
	collections::BTreeSet,
	error::Error,
	fmt::{Debug, Display, Formatter},
};

use serde_json::{Map, Value};
use zeroize::Zeroizing;

use crate::account_api_banner;
use decodex_core::{
	AccountQuotaObservationError, AccountQuotaWindow, AccountUsageConditions, MAX_RESET_CARD_ITEMS,
	ResetCardDescriptor, ResetCardTimestamp,
};

/// Maximum UTF-8 bytes retained for one exact provider credit identifier.
pub const MAX_EXACT_RESET_CREDIT_ID_BYTES: usize = 1_024;
/// Maximum UTF-8 bytes retained for one provider idempotency key.
pub const MAX_RESET_CARD_IDEMPOTENCY_KEY_BYTES: usize = 256;
/// Maximum number of reset-credit details retained from one provider response.
pub const MAX_RESET_CARDS_PER_INVENTORY: usize = MAX_RESET_CARD_ITEMS;
/// Maximum body size accepted by the account backend decoder.
pub const MAX_ACCOUNT_API_BODY_BYTES: usize = 256 * 1_024;

const MAX_PROFILE_TEXT_BYTES: usize = 256;
const MAX_PROFILE_DAILY_BUCKETS: usize = 36;

/// Exact provider reset-credit identifier.
///
/// This value is private effect material. It is not a public card identity and must not cross the
/// core, client, or user-interface boundary.
#[derive(Clone, Eq, PartialEq)]
pub struct ExactResetCreditId(Zeroizing<String>);
impl ExactResetCreditId {
	/// Validate one exact provider identifier without trimming or normalization.
	pub fn new(value: impl Into<String>) -> Result<Self, AccountApiProtocolError> {
		let value = Zeroizing::new(value.into());

		if !is_bounded_scalar(value.as_str(), MAX_EXACT_RESET_CREDIT_ID_BYTES) {
			return Err(AccountApiProtocolError::InvalidCreditId);
		}

		Ok(Self(value))
	}

	/// Borrow the exact identifier for the provider effect boundary.
	pub fn as_str(&self) -> &str {
		self.0.as_str()
	}
}

impl Debug for ExactResetCreditId {
	fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
		formatter.write_str("ExactResetCreditId([REDACTED])")
	}
}

/// Exact bounded provider idempotency key.
#[derive(Clone, Eq, PartialEq)]
pub struct ResetCardIdempotencyKey(Zeroizing<String>);
impl ResetCardIdempotencyKey {
	/// Validate a stable scalar key while preserving its exact text for retries.
	pub fn new(value: impl Into<String>) -> Result<Self, AccountApiProtocolError> {
		let value = Zeroizing::new(value.into());

		if !is_bounded_scalar(value.as_str(), MAX_RESET_CARD_IDEMPOTENCY_KEY_BYTES) {
			return Err(AccountApiProtocolError::InvalidIdempotencyKey);
		}

		Ok(Self(value))
	}

	/// Borrow the exact key for durable effect preparation.
	pub fn as_str(&self) -> &str {
		self.0.as_str()
	}
}

impl Debug for ResetCardIdempotencyKey {
	fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
		formatter.write_str("ResetCardIdempotencyKey([REDACTED])")
	}
}

/// A bounded profile projection returned by `/wham/profiles/me`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AccountApiProfile {
	/// Optional provider display name.
	pub display_name: Option<String>,
	/// Optional provider username.
	pub username: Option<String>,
	/// Lifetime token count.
	pub lifetime_tokens: Option<i64>,
	/// Highest daily token count.
	pub peak_daily_tokens: Option<i64>,
	/// Longest running turn in seconds.
	pub longest_task_seconds: Option<i64>,
	/// Current usage streak in days.
	pub current_streak_days: Option<i32>,
	/// Longest usage streak in days.
	pub longest_streak_days: Option<i32>,
	/// Recent daily usage buckets, in ascending date order.
	pub daily_usage: Vec<AccountApiDailyUsage>,
}

/// One bounded daily token usage fact.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AccountApiDailyUsage {
	/// ISO calendar date returned by the provider.
	pub start_date: String,
	/// Non-negative token count.
	pub tokens: i64,
}

/// One required rate-limit window decoded from `/wham/usage`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AccountApiQuotaWindow {
	/// The accepted five-hour or seven-day duration slot.
	pub duration_minutes: u32,
	/// The decoded quota fact, an explicitly unreported optional window, or a bounded
	/// protocol classification.
	pub result: Result<Option<AccountQuotaWindow>, AccountQuotaObservationError>,
}

/// Provider-reported flexible-use credits for an exact account and user.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AccountApiCreditBalance {
	/// Whether the provider reports usable credits.
	pub has_credits: bool,
	/// Whether the provider reports unlimited credits.
	pub unlimited: bool,
	/// The signed remaining balance in millionths of one credit, truncated toward zero.
	pub balance_micros: Option<i64>,
	/// Exact signed decimal balance when more than six fractional digits are significant.
	pub balance_decimal: Option<String>,
}

/// A rate-limit response with its optional reset-credit summary.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AccountApiUsage {
	/// Required quota windows, in five-hour then seven-day order.
	pub quota_windows: [AccountApiQuotaWindow; 2],
	/// Provider-reported available reset-credit count, if supplied.
	pub reported_available_count: Option<u64>,
	/// Optional native card details. Compare their count with the independent usage summary.
	pub reset_credits: Option<AccountApiResetCredits>,
	ordinary_usage_allowed: Option<bool>,
	conditions: AccountUsageConditions,
	credit_balance: Option<AccountApiCreditBalance>,
	banner: crate::AccountApiBannerState,
	plan_type: Option<String>,
	account_id: Option<String>,
	user_id: Option<String>,
}
impl AccountApiUsage {
	/// Return action context only when both outer identities match the authenticated source.
	pub fn recovery_context_for(
		&self,
		account_id: &str,
		user_id: &str,
	) -> Option<AccountApiRecoveryContext> {
		(self.account_id.as_deref() == Some(account_id) && self.user_id.as_deref() == Some(user_id))
			.then(|| AccountApiRecoveryContext { plan_type: self.plan_type.clone() })
	}

	/// Return banner presence and model scope only for the exact authenticated account and user.
	pub fn banner_for(&self, account_id: &str, user_id: &str) -> crate::AccountApiBannerState {
		if self.account_id.as_deref() == Some(account_id)
			&& self.user_id.as_deref() == Some(user_id)
		{
			self.banner.clone()
		} else {
			crate::AccountApiBannerState::Unavailable
		}
	}

	/// Return account-wide usage facts only for the exact authenticated account and user.
	pub fn conditions_for(&self, account_id: &str, user_id: &str) -> AccountUsageConditions {
		if self.account_id.as_deref() == Some(account_id)
			&& self.user_id.as_deref() == Some(user_id)
		{
			self.conditions
		} else {
			AccountUsageConditions::default()
		}
	}

	/// Return the balance only when both outer identities match the authenticated source.
	pub fn credit_balance_for(
		&self,
		account_id: &str,
		user_id: &str,
	) -> Option<AccountApiCreditBalance> {
		self.credit_balance
			.as_ref()
			.filter(|_| {
				self.account_id.as_deref() == Some(account_id)
					&& self.user_id.as_deref() == Some(user_id)
			})
			.cloned()
	}

	/// Return the backend permission only for the exact authenticated account and user.
	/// Missing identity or permission fields do not imply permission or denial.
	pub fn ordinary_usage_allowed_for(&self, account_id: &str, user_id: &str) -> Option<bool> {
		self.ordinary_usage_allowed.filter(|_| {
			self.account_id.as_deref() == Some(account_id)
				&& self.user_id.as_deref() == Some(user_id)
		})
	}
}

/// Identity-matched usage context for resolving backend recovery destinations.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AccountApiRecoveryContext {
	/// Optional plan from the current usage response, used to highlight a pricing option.
	pub plan_type: Option<String>,
}

/// One exact reset credit decoded from the detail endpoint.
#[derive(Clone, Eq, PartialEq)]
pub struct AccountApiResetCredit {
	exact_id: ExactResetCreditId,
	descriptor: ResetCardDescriptor,
}
impl AccountApiResetCredit {
	/// Borrow the exact provider id for the provider effect boundary.
	pub fn exact_id(&self) -> &ExactResetCreditId {
		&self.exact_id
	}

	/// Return the public grant/expiry descriptor.
	pub const fn descriptor(&self) -> ResetCardDescriptor {
		self.descriptor
	}
}

impl Debug for AccountApiResetCredit {
	fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
		formatter
			.debug_struct("AccountApiResetCredit")
			.field("descriptor", &self.descriptor)
			.finish_non_exhaustive()
	}
}

/// Reset-credit details returned by `/wham/rate-limit-reset-credits`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AccountApiResetCredits {
	/// Provider-reported available count.
	pub reported_available_count: u64,
	/// Validated available cards. The list can be partial when details are incomplete.
	/// Check `details_complete` before using these cards.
	pub credits: Vec<AccountApiResetCredit>,
	/// Whether every available credit was safely decoded and matched the count.
	pub details_complete: bool,
}

/// Result returned by the direct reset-credit consume endpoint.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AccountApiConsumeOutcome {
	/// The provider reset one or more windows.
	Reset,
	/// There was no active limit to reset.
	NothingToReset,
	/// No credit was available.
	NoCredit,
	/// The selected credit was already redeemed.
	AlreadyRedeemed,
}

/// Closed protocol error.  It never carries provider response bodies.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AccountApiProtocolError {
	/// The response exceeded the bounded body limit.
	BodyLimitExceeded,
	/// JSON or required field types were invalid.
	MalformedResponse,
	/// A scalar or date was outside the accepted contract.
	InvalidValue,
	/// The provider returned an exact credit identifier outside the bounded scalar contract.
	InvalidCreditId,
	/// A durable provider idempotency key was outside the bounded scalar contract.
	InvalidIdempotencyKey,
	/// The provider returned an unknown consume outcome.
	UnknownConsumeOutcome,
}
impl Error for AccountApiProtocolError {}

impl Display for AccountApiProtocolError {
	fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
		formatter.write_str(match self {
			Self::BodyLimitExceeded => "account API response exceeds the body limit",
			Self::MalformedResponse => "account API response is malformed",
			Self::InvalidValue => "account API response contains an invalid value",
			Self::InvalidCreditId => "account API credit identifier is invalid",
			Self::InvalidIdempotencyKey => "account API idempotency key is invalid",
			Self::UnknownConsumeOutcome => "account API consume outcome is unknown",
		})
	}
}

/// Decode one `/wham/profiles/me` response.
pub fn decode_account_api_profile(
	bytes: &[u8],
) -> Result<AccountApiProfile, AccountApiProtocolError> {
	ensure_body_limit(bytes)?;

	let payload: Value =
		serde_json::from_slice(bytes).map_err(|_| AccountApiProtocolError::MalformedResponse)?;
	let object = payload.as_object().ok_or(AccountApiProtocolError::MalformedResponse)?;
	let profile = optional_object(object.get("profile"))?;
	let stats = required_object(object.get("stats"))?;
	let display_name = profile
		.map(|value| optional_text(value.get("display_name"), MAX_PROFILE_TEXT_BYTES))
		.transpose()?
		.flatten();
	let username = profile
		.map(|value| optional_text(value.get("username"), MAX_PROFILE_TEXT_BYTES))
		.transpose()?
		.flatten();
	let lifetime_tokens = optional_nonnegative_i64(stats.get("lifetime_tokens"))?;
	let peak_daily_tokens = optional_nonnegative_i64(stats.get("peak_daily_tokens"))?;
	let longest_task_seconds = optional_nonnegative_i64(stats.get("longest_running_turn_sec"))?;
	let current_streak_days = optional_nonnegative_i32(stats.get("current_streak_days"))?;
	let longest_streak_days = optional_nonnegative_i32(stats.get("longest_streak_days"))?;
	let mut daily_usage = match stats.get("daily_usage_buckets") {
		None | Some(Value::Null) => Vec::new(),
		Some(Value::Array(values)) =>
			values.iter().map(decode_daily_usage).collect::<Result<Vec<_>, _>>()?,
		Some(_) => return Err(AccountApiProtocolError::MalformedResponse),
	};

	daily_usage.sort_by(|left, right| left.start_date.cmp(&right.start_date));

	if daily_usage.windows(2).any(|values| values[0].start_date == values[1].start_date) {
		return Err(AccountApiProtocolError::InvalidValue);
	}
	if daily_usage.len() > MAX_PROFILE_DAILY_BUCKETS {
		daily_usage = daily_usage.split_off(daily_usage.len() - MAX_PROFILE_DAILY_BUCKETS);
	}

	let profile = AccountApiProfile {
		display_name,
		username,
		lifetime_tokens,
		peak_daily_tokens,
		longest_task_seconds,
		current_streak_days,
		longest_streak_days,
		daily_usage,
	};

	Ok(profile)
}

/// Decode one `/wham/usage` response.
pub fn decode_account_api_usage(bytes: &[u8]) -> Result<AccountApiUsage, AccountApiProtocolError> {
	ensure_body_limit(bytes)?;

	let payload: Value =
		serde_json::from_slice(bytes).map_err(|_| AccountApiProtocolError::MalformedResponse)?;
	let object = payload.as_object().ok_or(AccountApiProtocolError::MalformedResponse)?;
	let quota_windows = decode_quota_windows(object)?;
	let reported_available_count = object
		.get("rate_limit_reset_credits")
		.map(|value| decode_reset_credit_summary(Some(value)))
		.transpose()?
		.flatten();
	let ordinary_usage_allowed =
		match object.get("rate_limit").and_then(|value| value.get("allowed")) {
			None | Some(Value::Null) => None,
			Some(Value::Bool(allowed)) => Some(*allowed),
			Some(_) => return Err(AccountApiProtocolError::MalformedResponse),
		};
	let identity = |key: &str| {
		object
			.get(key)
			.and_then(Value::as_str)
			.filter(|value| is_bounded_scalar(value, 512))
			.map(str::to_owned)
	};
	let conditions = decode_usage_conditions(object, ordinary_usage_allowed)?;
	let credit_balance = credit_balance(conditions, object.get("credits"));

	Ok(AccountApiUsage {
		quota_windows,
		reported_available_count,
		reset_credits: None,
		ordinary_usage_allowed,
		conditions,
		credit_balance,
		banner: account_api_banner::decode_banner(object.get("rate_limit_upsell")),
		plan_type: identity("plan_type").filter(|plan| plan.len() <= 256),
		account_id: identity("account_id"),
		user_id: identity("user_id"),
	})
}

/// Decode one `/wham/rate-limit-reset-credits` response.
pub fn decode_account_api_reset_credits(
	bytes: &[u8],
) -> Result<AccountApiResetCredits, AccountApiProtocolError> {
	ensure_body_limit(bytes)?;

	let payload: Value =
		serde_json::from_slice(bytes).map_err(|_| AccountApiProtocolError::MalformedResponse)?;
	let object = payload.as_object().ok_or(AccountApiProtocolError::MalformedResponse)?;
	let reported_available_count = decode_reset_credit_summary(object.get("available_count"))?
		.ok_or(AccountApiProtocolError::MalformedResponse)?;

	decode_credit_rows(object, reported_available_count, ["reset_type", "granted_at", "expires_at"])
}

/// Decode one direct consume response.
pub fn decode_account_api_consume(
	bytes: &[u8],
) -> Result<AccountApiConsumeOutcome, AccountApiProtocolError> {
	ensure_body_limit(bytes)?;

	let payload: Value =
		serde_json::from_slice(bytes).map_err(|_| AccountApiProtocolError::MalformedResponse)?;
	let object = payload.as_object().ok_or(AccountApiProtocolError::MalformedResponse)?;

	match required_text(object.get("code"))? {
		"reset" => Ok(AccountApiConsumeOutcome::Reset),
		"nothing_to_reset" => Ok(AccountApiConsumeOutcome::NothingToReset),
		"no_credit" => Ok(AccountApiConsumeOutcome::NoCredit),
		"already_redeemed" => Ok(AccountApiConsumeOutcome::AlreadyRedeemed),
		_ => Err(AccountApiProtocolError::UnknownConsumeOutcome),
	}
}

fn credit_balance(
	conditions: AccountUsageConditions,
	credits: Option<&Value>,
) -> Option<AccountApiCreditBalance> {
	match (conditions.has_credits, conditions.unlimited_credits) {
		(Some(has_credits), Some(unlimited)) => {
			let (balance_micros, balance_decimal) = credits
				.and_then(|credits| credits.get("balance"))
				.and_then(Value::as_str)
				.and_then(decode_credit_balance)
				.map(|(micros, decimal)| (Some(micros), decimal))
				.unwrap_or_default();

			Some(AccountApiCreditBalance {
				has_credits,
				unlimited,
				balance_micros,
				balance_decimal,
			})
		},
		_ => None,
	}
}

fn decode_credit_rows(
	object: &Map<String, Value>,
	reported_available_count: u64,
	[reset_type, grant, expiry]: [&str; 3],
) -> Result<AccountApiResetCredits, AccountApiProtocolError> {
	let (credits, mut details_complete) = match object.get("credits") {
		None | Some(Value::Null) => (Vec::new(), false),
		Some(Value::Array(values)) =>
			if values.len() > MAX_RESET_CARDS_PER_INVENTORY {
				(Vec::new(), false)
			} else {
				let mut credits = Vec::with_capacity(values.len());
				let mut identifiers = BTreeSet::new();
				let mut descriptors = BTreeSet::new();
				let mut details_complete = true;

				for value in values {
					let Some(credit) = value.as_object() else {
						return Err(AccountApiProtocolError::MalformedResponse);
					};
					let status = required_text(credit.get("status"))?;

					if status == "redeeming" || status == "redeemed" {
						continue;
					}
					if status != "available"
						|| !is_codex_reset_type(required_text(credit.get(reset_type))?)
					{
						details_complete = false;

						continue;
					}

					let id = required_text(credit.get("id"))?;
					let Some(expires_at) = credit.get(expiry) else {
						details_complete = false;

						continue;
					};
					let granted_at = match parse_provider_timestamp(credit.get(grant)) {
						Some(value) => value,
						None => {
							details_complete = false;

							continue;
						},
					};
					let expires_at = if expires_at.is_null() {
						None
					} else {
						let Some(expiry) = parse_provider_timestamp(Some(expires_at))
							.and_then(|value| ResetCardTimestamp::from_unix_seconds(value).ok())
						else {
							details_complete = false;

							continue;
						};

						Some(expiry)
					};
					let Ok(granted_at) = ResetCardTimestamp::from_unix_seconds(granted_at) else {
						details_complete = false;

						continue;
					};
					let Ok(descriptor) = ResetCardDescriptor::new(granted_at, expires_at) else {
						details_complete = false;

						continue;
					};
					let Ok(exact_id) = ExactResetCreditId::new(id.to_owned()) else {
						details_complete = false;

						continue;
					};

					if !identifiers.insert(exact_id.as_str().to_owned())
						|| !descriptors.insert(descriptor)
					{
						details_complete = false;

						continue;
					}

					credits.push(AccountApiResetCredit { exact_id, descriptor });
				}

				(credits, details_complete)
			},
		Some(_) => return Err(AccountApiProtocolError::MalformedResponse),
	};

	details_complete &=
		reported_available_count == u64::try_from(credits.len()).unwrap_or(u64::MAX);

	Ok(AccountApiResetCredits { reported_available_count, credits, details_complete })
}

fn decode_usage_conditions(
	object: &Map<String, Value>,
	included_usage_allowed: Option<bool>,
) -> Result<AccountUsageConditions, AccountApiProtocolError> {
	let boolean = |parent: &str, key: &str| {
		let value = match object.get(parent) {
			None | Some(Value::Null) => None,
			Some(Value::Object(parent)) => parent.get(key),
			Some(_) => return Err(AccountApiProtocolError::MalformedResponse),
		};

		match value {
			None | Some(Value::Null) => Ok(None),
			Some(Value::Bool(value)) => Ok(Some(*value)),
			Some(_) => Err(AccountApiProtocolError::MalformedResponse),
		}
	};
	let rate_limit_reached = match object.get("rate_limit_reached_type") {
		None | Some(Value::Null) => None,
		Some(value)
			if value
				.get("type")
				.and_then(Value::as_str)
				.is_some_and(|kind| is_bounded_scalar(kind, 512)) =>
			rate_limit_reached(value["type"].as_str(), included_usage_allowed),
		Some(_) => return Err(AccountApiProtocolError::MalformedResponse),
	};

	Ok(AccountUsageConditions {
		has_credits: boolean("credits", "has_credits")?,
		unlimited_credits: boolean("credits", "unlimited")?,
		spend_control_reached: boolean("spend_control", "reached")?,
		rate_limit_reached,
	})
}

fn rate_limit_reached(kind: Option<&str>, included_usage_allowed: Option<bool>) -> Option<bool> {
	match kind {
		Some(
			"workspace_owner_credits_depleted"
			| "workspace_member_credits_depleted"
			| "workspace_owner_usage_limit_reached"
			| "workspace_member_usage_limit_reached",
		) => Some(true),
		// A generic included limit can use paid credits. Without an explicit included
		// denial, keep the observed limit blocking rather than infer credit permission.
		Some("rate_limit_reached") => Some(included_usage_allowed != Some(false)),
		_ => None,
	}
}

fn decode_credit_balance(value: &str) -> Option<(i64, Option<String>)> {
	let value = value.trim();

	if value.len() > 64 {
		return None;
	}

	let (unsigned, sign) = value.strip_prefix('-').map_or((value, 1), |value| (value, -1));
	let (whole, fractional) = unsigned
		.split_once('.')
		.map_or((unsigned, None), |(whole, fraction)| (whole, Some(fraction)));

	if whole.is_empty() || !whole.bytes().all(|digit| digit.is_ascii_digit()) {
		return None;
	}

	let whole = i128::from(whole.parse::<u64>().ok()?);
	let exact = match fractional {
		None => "",
		Some(fraction)
			if !fraction.is_empty() && fraction.bytes().all(|digit| digit.is_ascii_digit()) =>
			fraction.trim_end_matches('0'),
		Some(_) => return None,
	};
	let first_six = &exact[..exact.len().min(6)];
	let fraction = if first_six.is_empty() {
		0
	} else {
		first_six.parse::<i128>().ok()? * 10_i128.pow(6 - first_six.len() as u32)
	};
	let micros = i64::try_from(sign * (whole * 1_000_000 + fraction)).ok()?;

	if exact.len() <= 6 {
		return Some((micros, None));
	}
	// Extra nonzero digits at either boundary place the exact value outside the valid range.
	if matches!(micros, i64::MIN | i64::MAX) {
		return None;
	}

	let prefix = if sign < 0 { "-" } else { "" };

	Some((micros, Some(format!("{prefix}{whole}.{exact}"))))
}

fn is_codex_reset_type(value: &str) -> bool {
	matches!(value, "codexRateLimits" | "codex_rate_limits")
}

fn decode_quota_windows(
	object: &Map<String, Value>,
) -> Result<[AccountApiQuotaWindow; 2], AccountApiProtocolError> {
	if let Some(rate_limit) = object.get("rate_limit") {
		return match rate_limit {
			Value::Null => Ok(optional_quota_windows()),
			Value::Object(rate_limit) => {
				if rate_limit.contains_key("primary") || rate_limit.contains_key("secondary") {
					decode_camel_case_quota_windows(rate_limit)
				} else {
					decode_snake_case_quota_windows(rate_limit)
				}
			},
			_ => Err(AccountApiProtocolError::MalformedResponse),
		};
	}

	let default_snapshot = match object.get("rate_limits") {
		None | Some(Value::Null) => None,
		Some(Value::Object(value)) => Some(value),
		Some(_) => return Err(AccountApiProtocolError::MalformedResponse),
	};
	let bucket = match object.get("rate_limits_by_limit_id") {
		None | Some(Value::Null) => default_snapshot,
		Some(Value::Object(buckets)) => match buckets.get("codex") {
			Some(Value::Object(value)) => Some(value),
			Some(Value::Null) => default_snapshot,
			Some(_) => return Err(AccountApiProtocolError::MalformedResponse),
			None if buckets.is_empty() => default_snapshot,
			None => return Err(AccountApiProtocolError::MalformedResponse),
		},
		Some(_) => return Err(AccountApiProtocolError::MalformedResponse),
	};
	let Some(bucket) = bucket else {
		return Ok(optional_quota_windows());
	};

	decode_camel_case_quota_windows(bucket)
}

fn decode_snake_case_quota_windows(
	object: &Map<String, Value>,
) -> Result<[AccountApiQuotaWindow; 2], AccountApiProtocolError> {
	let mut windows = optional_quota_windows();

	for key in ["primary_window", "secondary_window"] {
		let Some(value) = object.get(key).filter(|value| !value.is_null()) else {
			continue;
		};
		let duration_minutes = reported_duration_minutes(value, "limit_window_seconds", 60)?;
		let Some(slot) = quota_window_slot(duration_minutes) else {
			continue;
		};

		windows[slot] = decode_snake_case_quota_window(Some(value), duration_minutes);
	}

	Ok(windows)
}

fn decode_camel_case_quota_windows(
	object: &Map<String, Value>,
) -> Result<[AccountApiQuotaWindow; 2], AccountApiProtocolError> {
	let mut windows = optional_quota_windows();

	for key in ["primary", "secondary"] {
		let Some(value) = object.get(key).filter(|value| !value.is_null()) else {
			continue;
		};
		let duration_minutes = reported_duration_minutes(value, "windowDurationMins", 1)?;
		let Some(slot) = quota_window_slot(duration_minutes) else {
			continue;
		};

		windows[slot] = decode_camel_case_quota_window(Some(value), duration_minutes);
	}

	Ok(windows)
}

fn reported_duration_minutes(
	value: &Value,
	field: &str,
	divisor: i64,
) -> Result<u32, AccountApiProtocolError> {
	let object = value.as_object().ok_or(AccountApiProtocolError::MalformedResponse)?;
	let raw = parse_integer(object.get(field)).ok_or(AccountApiProtocolError::MalformedResponse)?;
	let duration = raw
		.checked_div(divisor)
		.and_then(|value| u32::try_from(value).ok())
		.ok_or(AccountApiProtocolError::InvalidValue)?;

	Ok(duration)
}

fn quota_window_slot(duration_minutes: u32) -> Option<usize> {
	match duration_minutes {
		AccountQuotaWindow::FIVE_HOURS_MINUTES => Some(0),
		AccountQuotaWindow::SEVEN_DAYS_MINUTES => Some(1),
		_ => None,
	}
}

fn optional_quota_windows() -> [AccountApiQuotaWindow; 2] {
	[
		optional_quota_window(AccountQuotaWindow::FIVE_HOURS_MINUTES),
		optional_quota_window(AccountQuotaWindow::SEVEN_DAYS_MINUTES),
	]
}

fn optional_quota_window(expected_duration: u32) -> AccountApiQuotaWindow {
	AccountApiQuotaWindow { duration_minutes: expected_duration, result: Ok(None) }
}

fn decode_snake_case_quota_window(
	value: Option<&Value>,
	expected_duration: u32,
) -> AccountApiQuotaWindow {
	let Some(value) = value.filter(|value| !value.is_null()) else {
		return optional_quota_window(expected_duration);
	};

	if value.as_object().is_some_and(|object| {
		object.contains_key("windowDurationMins") || object.contains_key("usedPercent")
	}) {
		return decode_camel_case_quota_window(Some(value), expected_duration);
	}

	let result = (|| {
		let object = value.as_object()?;
		let duration_seconds = parse_integer(object.get("limit_window_seconds"))?;
		let duration_minutes = u32::try_from(duration_seconds / 60).ok()?;

		if duration_minutes != expected_duration {
			return None;
		}

		let used_percent = u8::try_from(parse_integer(object.get("used_percent"))?).ok()?;
		let reset_at_micros = parse_reset_at_micros(object.get("reset_at"))?;

		AccountQuotaWindow::new(duration_minutes, used_percent, reset_at_micros).ok()
	})();
	let missing_reset = value.as_object().is_some_and(|object| {
		object.contains_key("limit_window_seconds")
			&& object.contains_key("used_percent")
			&& matches!(object.get("reset_at"), None | Some(Value::Null))
	});

	AccountApiQuotaWindow {
		duration_minutes: expected_duration,
		result: match result {
			Some(fact) => Ok(Some(fact)),
			None if missing_reset => Err(AccountQuotaObservationError::UnsupportedWindow),
			None => Err(AccountQuotaObservationError::ProtocolUnavailable),
		},
	}
}

fn decode_camel_case_quota_window(
	value: Option<&Value>,
	expected_duration: u32,
) -> AccountApiQuotaWindow {
	let Some(value) = value.filter(|value| !value.is_null()) else {
		return optional_quota_window(expected_duration);
	};
	let result = (|| {
		let object = value.as_object()?;
		let duration_minutes = parse_integer(object.get("windowDurationMins"))
			.and_then(|value| u32::try_from(value).ok())?;

		if duration_minutes != expected_duration {
			return None;
		}

		let used_percent = u8::try_from(parse_integer(object.get("usedPercent"))?).ok()?;
		let reset_at_micros = parse_reset_at_micros(object.get("resetsAt"))?;

		AccountQuotaWindow::new(duration_minutes, used_percent, reset_at_micros).ok()
	})();
	let missing_reset = value.as_object().is_some_and(|object| {
		object.contains_key("windowDurationMins")
			&& object.contains_key("usedPercent")
			&& matches!(object.get("resetsAt"), None | Some(Value::Null))
	});

	AccountApiQuotaWindow {
		duration_minutes: expected_duration,
		result: match result {
			Some(fact) => Ok(Some(fact)),
			None if missing_reset => Err(AccountQuotaObservationError::UnsupportedWindow),
			None => Err(AccountQuotaObservationError::ProtocolUnavailable),
		},
	}
}

/// Normalize the timestamp units used by the provider's historical response shapes.
///
/// The direct `/wham/usage` response currently returns Unix milliseconds, while Codex's
/// app-server projection uses Unix seconds.  Keep the decoder tolerant at this boundary and
/// expose one internal Unix-microsecond representation to the rest of the application.
fn parse_reset_at_micros(value: Option<&Value>) -> Option<i64> {
	let value = parse_integer(value)?;

	if value <= 0 {
		return None;
	}

	match value {
		// Unix seconds, including dates far beyond the current epoch.
		value if value < 100_000_000_000 => value.checked_mul(1_000_000),
		// Unix milliseconds.
		value if value < 100_000_000_000_000 => value.checked_mul(1_000),
		// Unix microseconds.
		value if value < 100_000_000_000_000_000 => Some(value),
		// Be defensive if a provider shape ever supplies Unix nanoseconds.
		value => Some(value / 1_000),
	}
}

fn decode_reset_credit_summary(
	value: Option<&Value>,
) -> Result<Option<u64>, AccountApiProtocolError> {
	match value {
		None | Some(Value::Null) => Ok(None),
		Some(Value::Object(object)) => {
			let count = parse_integer(object.get("available_count"))
				.ok_or(AccountApiProtocolError::MalformedResponse)?;

			Ok(Some(nonnegative_count(count)?))
		},
		Some(value) => {
			let count =
				parse_integer(Some(value)).ok_or(AccountApiProtocolError::MalformedResponse)?;

			Ok(Some(nonnegative_count(count)?))
		},
	}
}

fn nonnegative_count(value: i64) -> Result<u64, AccountApiProtocolError> {
	(value >= 0)
		.then_some(value)
		.and_then(|value| u64::try_from(value).ok())
		.ok_or(AccountApiProtocolError::InvalidValue)
}

fn ensure_body_limit(bytes: &[u8]) -> Result<(), AccountApiProtocolError> {
	(bytes.len() <= MAX_ACCOUNT_API_BODY_BYTES)
		.then_some(())
		.ok_or(AccountApiProtocolError::BodyLimitExceeded)
}

fn is_bounded_scalar(value: &str, maximum: usize) -> bool {
	!value.is_empty()
		&& value.len() <= maximum
		&& value.trim() == value
		&& !value.chars().any(char::is_control)
}

fn optional_object(
	value: Option<&Value>,
) -> Result<Option<&Map<String, Value>>, AccountApiProtocolError> {
	match value {
		None | Some(Value::Null) => Ok(None),
		Some(Value::Object(value)) => Ok(Some(value)),
		Some(_) => Err(AccountApiProtocolError::MalformedResponse),
	}
}

fn required_object(value: Option<&Value>) -> Result<&Map<String, Value>, AccountApiProtocolError> {
	match value {
		Some(Value::Object(value)) => Ok(value),
		_ => Err(AccountApiProtocolError::MalformedResponse),
	}
}

fn optional_text(
	value: Option<&Value>,
	maximum: usize,
) -> Result<Option<String>, AccountApiProtocolError> {
	match value {
		None | Some(Value::Null) => Ok(None),
		Some(Value::String(value)) if value.trim().is_empty() => Ok(None),
		Some(Value::String(value))
			if value.len() <= maximum && !value.chars().any(char::is_control) =>
			Ok(Some(value.clone())),
		Some(Value::String(_)) => Err(AccountApiProtocolError::InvalidValue),
		Some(_) => Err(AccountApiProtocolError::MalformedResponse),
	}
}

fn required_text(value: Option<&Value>) -> Result<&str, AccountApiProtocolError> {
	match value {
		Some(Value::String(value))
			if !value.is_empty()
				&& value.len() <= MAX_EXACT_RESET_CREDIT_ID_BYTES
				&& !value.chars().any(char::is_control) =>
			Ok(value),
		_ => Err(AccountApiProtocolError::MalformedResponse),
	}
}

fn optional_nonnegative_i64(value: Option<&Value>) -> Result<Option<i64>, AccountApiProtocolError> {
	match value {
		None | Some(Value::Null) => Ok(None),
		Some(value) => parse_integer(Some(value))
			.filter(|value| *value >= 0)
			.map(Some)
			.ok_or(AccountApiProtocolError::InvalidValue),
	}
}

fn optional_nonnegative_i32(value: Option<&Value>) -> Result<Option<i32>, AccountApiProtocolError> {
	optional_nonnegative_i64(value)?
		.map(|value| i32::try_from(value).map_err(|_| AccountApiProtocolError::InvalidValue))
		.transpose()
}

fn decode_daily_usage(value: &Value) -> Result<AccountApiDailyUsage, AccountApiProtocolError> {
	let object = value.as_object().ok_or(AccountApiProtocolError::MalformedResponse)?;
	let start_date = match object.get("start_date") {
		Some(Value::String(value)) if value.len() == 10 && canonical_calendar_date(value) =>
			value.clone(),
		_ => return Err(AccountApiProtocolError::InvalidValue),
	};
	let tokens = parse_integer(object.get("tokens"))
		.filter(|value| *value >= 0)
		.ok_or(AccountApiProtocolError::InvalidValue)?;

	Ok(AccountApiDailyUsage { start_date, tokens })
}

fn parse_integer(value: Option<&Value>) -> Option<i64> {
	match value? {
		Value::Number(value) =>
			value.as_i64().or_else(|| value.as_u64().and_then(|value| i64::try_from(value).ok())),
		Value::String(value) => value.parse().ok(),
		_ => None,
	}
}

fn parse_provider_timestamp(value: Option<&Value>) -> Option<i64> {
	match value? {
		Value::Number(_) => parse_integer(value),
		Value::String(value) => value.parse().ok().or_else(|| parse_rfc3339_utc_seconds(value)),
		_ => None,
	}
}

fn parse_rfc3339_utc_seconds(value: &str) -> Option<i64> {
	let value = value.strip_suffix('Z')?;
	let (whole, fraction) = value.split_once('.').unwrap_or((value, ""));
	let bytes = whole.as_bytes();

	if bytes.len() != 19
		|| bytes[4] != b'-'
		|| bytes[7] != b'-'
		|| bytes[10] != b'T'
		|| bytes[13] != b':'
		|| bytes[16] != b':'
		|| bytes
			.iter()
			.enumerate()
			.any(|(index, byte)| !matches!(index, 4 | 7 | 10 | 13 | 16) && !byte.is_ascii_digit())
		|| !fraction.is_empty() && !fraction.bytes().all(|byte| byte.is_ascii_digit())
	{
		return None;
	}

	let number = |start: usize, end: usize| {
		std::str::from_utf8(&bytes[start..end]).ok()?.parse::<i64>().ok()
	};
	let year = number(0, 4)?;
	let month = number(5, 7)?;
	let day = number(8, 10)?;
	let hour = number(11, 13)?;
	let minute = number(14, 16)?;
	let second = number(17, 19)?;
	let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
	let month_days = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];

	if !(1..=12).contains(&month)
		|| day < 1
		|| day > month_days[usize::try_from(month - 1).ok()?]
		|| hour > 23
		|| minute > 59
		|| second > 59
	{
		return None;
	}

	let adjusted_year = year - i64::from(month <= 2);
	let era = adjusted_year.div_euclid(400);
	let year_of_era = adjusted_year - era * 400;
	let adjusted_month = month + if month > 2 { -3 } else { 9 };
	let day_of_year = (153 * adjusted_month + 2) / 5 + day - 1;
	let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
	let days = era * 146_097 + day_of_era - 719_468;

	days.checked_mul(86_400)?.checked_add(hour * 3_600 + minute * 60 + second)
}

fn canonical_calendar_date(value: &str) -> bool {
	let bytes = value.as_bytes();

	if bytes.len() != 10 {
		return false;
	}
	if bytes[4] != b'-'
		|| bytes[7] != b'-'
		|| bytes
			.iter()
			.enumerate()
			.any(|(index, byte)| !matches!(index, 4 | 7) && !byte.is_ascii_digit())
	{
		return false;
	}

	let parse = |start: usize, end: usize| {
		std::str::from_utf8(&bytes[start..end]).ok()?.parse::<i64>().ok()
	};
	let (Some(year), Some(month), Some(day)) = (parse(0, 4), parse(5, 7), parse(8, 10)) else {
		return false;
	};
	let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
	let maximum = match month {
		1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
		4 | 6 | 9 | 11 => 30,
		2 if leap => 29,
		2 => 28,
		_ => return false,
	};

	year > 0 && (1..=maximum).contains(&day)
}

#[cfg(test)]
mod tests {
	use crate::account_api::{
		self, AccountApiConsumeOutcome, AccountApiRecoveryContext, AccountUsageConditions,
		MAX_PROFILE_DAILY_BUCKETS, Value,
	};

	#[test]
	fn recovery_context_requires_both_outer_identities_and_preserves_plan_uncertainty() {
		let mut body = serde_json::json!({"account_id":"workspace-id", "user_id":"user-id", "plan_type":"team", "rate_limit":{}, "rate_limit_upsell":{"plan_type":"pro", "account_id":"foreign"}});
		let read = |body: &Value| {
			account_api::decode_account_api_usage(body.to_string().as_bytes()).unwrap()
		};
		let usage = read(&body);

		assert_eq!(
			usage.recovery_context_for("workspace-id", "user-id"),
			Some(AccountApiRecoveryContext { plan_type: Some("team".into()) })
		);
		assert!(usage.recovery_context_for("foreign", "user-id").is_none());
		assert!(usage.recovery_context_for("workspace-id", "foreign").is_none());

		for plan in [
			Value::Null,
			serde_json::json!(false),
			serde_json::json!("x".repeat(257)),
			serde_json::json!("team\n"),
		] {
			body["plan_type"] = plan;

			assert_eq!(
				read(&body).recovery_context_for("workspace-id", "user-id").unwrap().plan_type,
				None
			);
		}

		body["plan_type"] = serde_json::json!("future-plan");

		assert_eq!(
			read(&body)
				.recovery_context_for("workspace-id", "user-id")
				.unwrap()
				.plan_type
				.as_deref(),
			Some("future-plan")
		);

		body.as_object_mut().unwrap().remove("user_id");

		assert!(read(&body).recovery_context_for("workspace-id", "user-id").is_none());
	}

	#[test]
	fn decodes_upstream_profile_shape_and_bounds_daily_buckets() {
		let buckets = (0..40)
			.map(|index| {
				let month = index / 4 + 1;
				let day = index % 4 + 1;

				serde_json::json!({
					"start_date": format!("2026-{month:02}-{day:02}"),
					"tokens": index,
				})
			})
			.collect::<Vec<_>>();
		let body = serde_json::json!({
			"profile": {"display_name": "Val", "username": "val"},
			"stats": {"lifetime_tokens": 12, "daily_usage_buckets": buckets}
		})
		.to_string();
		let profile = account_api::decode_account_api_profile(body.as_bytes())
			.expect("profile should decode");

		assert_eq!(profile.display_name.as_deref(), Some("Val"));
		assert_eq!(profile.peak_daily_tokens, None);
		assert_eq!(profile.daily_usage.len(), MAX_PROFILE_DAILY_BUCKETS);
	}

	#[test]
	fn profile_peak_preserves_reported_zero_and_missing_values() {
		for (reported, expected) in [
			(serde_json::Value::Null, None),
			(serde_json::json!(0), Some(0)),
			(serde_json::json!(900), Some(900)),
		] {
			let body = serde_json::json!({"stats": {
				"peak_daily_tokens": reported,
				"daily_usage_buckets": [{"start_date": "2026-09-09", "tokens": 500}]
			}});
			let profile = account_api::decode_account_api_profile(body.to_string().as_bytes())
				.expect("optional peak should decode");

			assert_eq!(profile.peak_daily_tokens, expected);
			assert_eq!(profile.daily_usage[0].tokens, 500);
		}
	}

	#[test]
	fn accepts_upstream_profile_with_empty_optional_stats() {
		let profile = account_api::decode_account_api_profile(br#"{"stats":{}}"#)
			.expect("the upstream stats fields are individually optional");

		assert_eq!(profile.daily_usage, Vec::new());
		assert_eq!(profile.lifetime_tokens, None);
	}

	#[test]
	fn decodes_snake_case_usage_windows_and_summary() {
		let body = serde_json::json!({
			"plan_type": "pro",
			"rate_limit": {
				"primary_window": {"used_percent": 12, "limit_window_seconds": 18_000, "reset_at": 1_800_000_000},
				"secondary_window": {"used_percent": 34, "limit_window_seconds": 604_800, "reset_at": 1_800_100_000}
			},
			"rate_limit_reset_credits": {"available_count": 2}
		})
		.to_string();
		let usage =
			account_api::decode_account_api_usage(body.as_bytes()).expect("usage should decode");

		assert_eq!(usage.reported_available_count, Some(2));
		assert_eq!(usage.quota_windows[0].result.unwrap().unwrap().used_percent, 12);
		assert_eq!(usage.quota_windows[1].result.unwrap().unwrap().duration_minutes, 10_080);
	}

	#[test]
	fn credits_and_account_limits_are_independent_identity_bound_facts() {
		let mut body = serde_json::json!({"account_id":"a","user_id":"u","rate_limit":{"allowed":false},
			"credits":{"has_credits":true,"unlimited":false},"spend_control":{"reached":false}});
		let read = |body: &Value| {
			account_api::decode_account_api_usage(body.to_string().as_bytes()).unwrap()
		};
		let usage = read(&body);
		let conditions = usage.conditions_for("a", "u");

		assert_eq!(usage.ordinary_usage_allowed_for("a", "u"), Some(false));
		assert_eq!(conditions.ordinary_requests_allowed(Some(false)), Some(true));
		assert_eq!(conditions.ordinary_requests_allowed(None), None);
		assert_eq!(usage.conditions_for("a", "other"), AccountUsageConditions::default());

		body["rate_limit_reached_type"] = serde_json::json!({"type":"rate_limit_reached"});

		assert_eq!(
			read(&body).conditions_for("a", "u").ordinary_requests_allowed(Some(false)),
			Some(true)
		);

		body["credits"]["has_credits"] = Value::Bool(false);

		assert_eq!(
			read(&body).conditions_for("a", "u").ordinary_requests_allowed(Some(false)),
			Some(false)
		);

		body["credits"]["has_credits"] = Value::Bool(true);
		body["rate_limit"]["allowed"] = Value::Null;

		assert_eq!(
			read(&body).conditions_for("a", "u").ordinary_requests_allowed(None),
			Some(false)
		);

		body["rate_limit"]["allowed"] = Value::Bool(false);
		body["spend_control"]["reached"] = serde_json::json!(true);

		assert_eq!(
			read(&body).conditions_for("a", "u").ordinary_requests_allowed(Some(true)),
			Some(false)
		);

		body["spend_control"]["reached"] = serde_json::json!(false);
		body["rate_limit_reached_type"] =
			serde_json::json!({"type":"workspace_member_usage_limit_reached"});

		assert_eq!(
			read(&body).conditions_for("a", "u").ordinary_requests_allowed(Some(true)),
			Some(false)
		);

		body["rate_limit_reached_type"] = Value::Null;
		body["credits"] = serde_json::json!({"has_credits":false,"unlimited":true});

		assert_eq!(
			read(&body).conditions_for("a", "u").ordinary_requests_allowed(Some(false)),
			Some(true)
		);

		body["credits"] = serde_json::json!({"has_credits":"true"});

		assert!(account_api::decode_account_api_usage(body.to_string().as_bytes()).is_err());
	}

	#[test]
	fn flexible_credit_balance_is_signed_optional_and_identity_bound() {
		let mut body = serde_json::json!({"account_id":"a","user_id":"u","rate_limit":{"allowed":false},
			"credits":{"has_credits":true,"unlimited":false}});
		let decode = |body: &Value| {
			account_api::decode_account_api_usage(body.to_string().as_bytes()).unwrap()
		};
		let unknown = decode(&body).credit_balance_for("a", "u").unwrap();

		assert_eq!((unknown.balance_micros, unknown.balance_decimal), (None, None));

		for (value, micros, decimal) in [
			(serde_json::json!("12.3456"), Some(12_345_600), None),
			(serde_json::json!("-0.00000100"), Some(-1), None),
			(serde_json::json!("-9223372036854.775808"), Some(i64::MIN), None),
			(serde_json::json!("9223372036854.775808"), None, None),
			(serde_json::json!("9223372036854.7758071"), None, None),
			(serde_json::json!("-9223372036854.7758081"), None, None),
			(serde_json::json!("1234.1234567800"), Some(1_234_123_456), Some("1234.12345678")),
			(
				serde_json::json!("-0001234.1234567800"),
				Some(-1_234_123_456),
				Some("-1234.12345678"),
			),
			(serde_json::json!("0.0000001"), Some(0), Some("0.0000001")),
			(serde_json::json!("-0.0000001"), Some(0), Some("-0.0000001")),
			(serde_json::json!(format!("0.{}1", "0".repeat(64))), None, None),
			(serde_json::json!("nan"), None, None),
			(serde_json::json!("1e6"), None, None),
			(serde_json::json!(12), None, None),
			(Value::Null, None, None),
		] {
			body["credits"]["balance"] = value;

			let usage = decode(&body);
			let balance = usage.credit_balance_for("a", "u").unwrap();

			assert_eq!(
				(balance.balance_micros, balance.balance_decimal.as_deref()),
				(micros, decimal)
			);
			assert_eq!(usage.credit_balance_for("a", "other"), None);
			assert_eq!(usage.credit_balance_for("other", "u"), None);
			assert_eq!(usage.ordinary_usage_allowed_for("a", "u"), Some(false));
		}

		body["credits"] = serde_json::json!({"has_credits":false,"unlimited":false,"balance":"0"});

		let balance = decode(&body).credit_balance_for("a", "u").unwrap();

		assert_eq!(balance.balance_micros, Some(0));
		assert!(!balance.has_credits);
		assert!(!balance.unlimited);

		body["credits"] = serde_json::json!({"has_credits":false,"balance":"0"});

		assert_eq!(decode(&body).credit_balance_for("a", "u"), None);
	}

	#[test]
	fn ordinary_permission_is_identity_bound_and_independent_of_percentages() {
		for (allowed, used) in [(Some(false), 0), (Some(true), 100), (None, 0)] {
			let mut body = serde_json::json!({
				"account_id": "account-a", "user_id": "user-a",
				"rate_limit": {"allowed": allowed, "primary_window": {
					"used_percent": used, "limit_window_seconds": 604_800, "reset_at": 1_800_100_000
				}}
			});
			let decode = |value: &serde_json::Value| {
				account_api::decode_account_api_usage(value.to_string().as_bytes()).unwrap()
			};
			let usage = decode(&body);

			assert_eq!(usage.ordinary_usage_allowed_for("account-a", "user-a"), allowed);
			assert_eq!(usage.quota_windows[1].result.unwrap().unwrap().used_percent, used);
			assert_eq!(usage.ordinary_usage_allowed_for("account-b", "user-a"), None);
			assert_eq!(usage.ordinary_usage_allowed_for("account-a", "user-b"), None);

			body["user_id"] = serde_json::Value::Null;

			assert_eq!(decode(&body).ordinary_usage_allowed_for("account-a", "user-a"), None);
		}
	}

	#[test]
	fn invalid_optional_permission_identity_does_not_discard_quota_windows() {
		for value in [
			serde_json::json!(""),
			serde_json::json!("x".repeat(513)),
			serde_json::json!("user\n"),
			serde_json::json!(42),
		] {
			let body = serde_json::json!({"account_id": "a", "user_id": value,
			"rate_limit": {"allowed": false, "primary_window": {
				"used_percent": 7, "limit_window_seconds": 604_800, "reset_at": 1_800_100_000
			}}});
			let usage = account_api::decode_account_api_usage(body.to_string().as_bytes()).unwrap();

			assert_eq!(usage.ordinary_usage_allowed_for("a", value.as_str().unwrap_or("")), None);
			assert_eq!(usage.quota_windows[1].result.unwrap().unwrap().used_percent, 7);
		}
	}

	#[test]
	fn normalizes_provider_millisecond_reset_timestamps() {
		let body = serde_json::json!({
			"plan_type": "pro",
			"rate_limit": {
				"primary_window": {
					"used_percent": 12,
					"limit_window_seconds": 18_000,
					"reset_after_seconds": 18_000,
					"reset_at": 1_800_000_000_000_i64
				}
			}
		})
		.to_string();
		let usage =
			account_api::decode_account_api_usage(body.as_bytes()).expect("usage should decode");

		assert_eq!(
			usage.quota_windows[0].result.unwrap().unwrap().resets_at_unix_micros,
			1_800_000_000_000_000
		);
	}

	#[test]
	fn maps_named_windows_by_reported_duration() {
		let body = serde_json::json!({
			"plan_type": "pro",
			"rate_limit": {
				"primary_window": {
					"used_percent": 42,
					"limit_window_seconds": 604_800,
					"reset_after_seconds": 86_400,
					"reset_at": 1_800_000_000_000_i64
				}
			}
		})
		.to_string();
		let usage =
			account_api::decode_account_api_usage(body.as_bytes()).expect("usage should decode");

		assert_eq!(usage.quota_windows[0].result, Ok(None));
		assert_eq!(usage.quota_windows[1].result.unwrap().unwrap().used_percent, 42);
	}

	#[test]
	fn treats_optional_missing_rate_limit_window_as_unreported() {
		let body = serde_json::json!({
			"plan_type": "pro",
			"rate_limit": {
				"primary_window": null,
				"secondary_window": {
					"used_percent": 34,
					"limit_window_seconds": 604_800,
					"reset_at": 1_800_100_000
				}
			}
		})
		.to_string();
		let usage =
			account_api::decode_account_api_usage(body.as_bytes()).expect("usage should decode");

		assert_eq!(usage.quota_windows[0].result, Ok(None));
		assert_eq!(usage.quota_windows[1].result.unwrap().unwrap().duration_minutes, 10_080);
	}

	#[test]
	fn decodes_current_codex_bucket_usage_shape() {
		let body = serde_json::json!({
			"rate_limits_by_limit_id": {
				"codex": {
					"primary": {
						"windowDurationMins": 300,
						"usedPercent": 17,
						"resetsAt": 1_800_000_000
					},
					"secondary": {
						"windowDurationMins": 10_080,
						"usedPercent": 41,
						"resetsAt": 1_800_100_000
					}
				}
			},
			"rate_limit_reset_credits": {"available_count": 0}
		})
		.to_string();
		let usage =
			account_api::decode_account_api_usage(body.as_bytes()).expect("usage should decode");

		assert_eq!(usage.quota_windows[0].result.unwrap().unwrap().used_percent, 17);
		assert_eq!(usage.quota_windows[1].result.unwrap().unwrap().used_percent, 41);
		assert_eq!(usage.reported_available_count, Some(0));
	}

	#[test]
	fn missing_current_codex_bucket_window_is_unreported() {
		let body = serde_json::json!({
			"rate_limits": {
				"primary": null,
				"secondary": {
					"windowDurationMins": 10_080,
					"usedPercent": 41,
					"resetsAt": 1_800_100_000
				}
			}
		})
		.to_string();
		let usage =
			account_api::decode_account_api_usage(body.as_bytes()).expect("usage should decode");

		assert_eq!(usage.quota_windows[0].result, Ok(None));
		assert_eq!(usage.quota_windows[1].result.unwrap().unwrap().duration_minutes, 10_080);
	}

	#[test]
	fn nonexpiring_reset_credits_are_complete_but_missing_expiry_is_not() {
		let mut body = serde_json::json!({"available_count":1,"credits":[{"id":"credit","reset_type":"codexRateLimits","status":"available","granted_at":100,"expires_at":null}]});
		let credits =
			account_api::decode_account_api_reset_credits(&serde_json::to_vec(&body).unwrap())
				.unwrap();

		assert!(credits.details_complete);
		assert!(credits.credits[0].descriptor().expires_at().is_none());

		body["credits"][0].as_object_mut().unwrap().remove("expires_at");

		assert!(
			!account_api::decode_account_api_reset_credits(&serde_json::to_vec(&body).unwrap())
				.unwrap()
				.details_complete
		);
	}

	#[test]
	fn decodes_string_timestamps_and_direct_consume_code() {
		for reset_type in ["codexRateLimits", "codex_rate_limits"] {
			let body = serde_json::json!({
				"available_count": 1,
				"credits": [{
					"id": "credit-1",
					"reset_type": reset_type,
					"status": "available",
					"granted_at": "2027-01-15T08:00:00Z",
					"expires_at": "2027-01-15T09:00:00Z"
				}]
			})
			.to_string();
			let credits = account_api::decode_account_api_reset_credits(body.as_bytes())
				.expect("credits should decode");

			assert!(credits.details_complete);
			assert_eq!(credits.credits[0].descriptor().granted_at().unix_seconds(), 1_800_000_000);
		}

		assert_eq!(
			account_api::decode_account_api_consume(
				br#"{"code":"nothing_to_reset","windows_reset":0}"#
			)
			.unwrap(),
			AccountApiConsumeOutcome::NothingToReset
		);
	}
}
