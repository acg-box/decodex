//! Full account reads only. Sparse quota events carry no authenticated user evidence.
//! Reference: openai/codex f8cc658d4616a071489aa0d2d67a04b57cb20412,
//! app-server/src/request_processors/account_processor.rs and v2/rate_limits_identity_tests.rs.

use serde_json::Value;

use crate::{
	account_api::{self, AccountApiProtocolError, AccountApiUsage, MAX_ACCOUNT_API_BODY_BYTES},
	account_api_banner,
	response_usage::JsonBudget,
};
use decodex_core::AccountUsageConditions;

impl AccountApiUsage {
	/// Decode a full Codex read for the exact account and user projected to this child.
	/// Codex publishes an ordinary permission only after comparing both identities with
	/// the authenticated account again. Without that proof, use the direct account read.
	pub fn from_rate_limits(
		response: &Value,
		account: &str,
		projected_user: &str,
	) -> Result<Self, AccountApiProtocolError> {
		let malformed = AccountApiProtocolError::MalformedResponse;

		serde_json::to_writer(JsonBudget(MAX_ACCOUNT_API_BODY_BYTES), response)
			.map_err(|_| AccountApiProtocolError::BodyLimitExceeded)?;

		if response["accountId"].as_str() != Some(account)
			|| !account_api::is_bounded_scalar(account, 512)
			|| !account_api::is_bounded_scalar(projected_user, 512)
		{
			return Err(AccountApiProtocolError::InvalidValue);
		}

		let allowed = response["ordinaryUsageAllowed"].as_bool().ok_or(malformed)?;
		let default = response["rateLimits"].as_object().ok_or(malformed)?;
		let snapshot = match &response["rateLimitsByLimitId"] {
			Value::Null => default,
			Value::Object(buckets) =>
				buckets.get("codex").and_then(Value::as_object).ok_or(malformed)?,
			_ => return Err(malformed),
		};

		if snapshot.get("limitId").is_some_and(|id| !id.is_null() && id != "codex") {
			return Err(malformed);
		}

		let quota_windows = account_api::decode_camel_case_quota_windows(snapshot)?;
		let credits = snapshot.get("credits").filter(|value| !value.is_null());
		let flag = |field: &str| {
			credits.map(|credits| credits[field].as_bool().ok_or(malformed)).transpose()
		};
		let reached = snapshot
			.get("rateLimitReachedType")
			.filter(|value| !value.is_null())
			.map(|kind| kind.as_str().ok_or(malformed))
			.transpose()?;
		let conditions = AccountUsageConditions {
			has_credits: flag("hasCredits")?,
			unlimited_credits: flag("unlimited")?,
			spend_control_reached: snapshot
				.get("spendControlReached")
				.filter(|value| !value.is_null())
				.map(|value| value.as_bool().ok_or(malformed))
				.transpose()?,
			rate_limit_reached: account_api::rate_limit_reached(reached, Some(allowed)),
		};
		let summary = response.get("rateLimitResetCredits").filter(|value| !value.is_null());
		let reported_available_count = summary
			.map(|summary| {
				account_api::nonnegative_count(summary["availableCount"].as_i64().ok_or(malformed)?)
			})
			.transpose()?;
		// Missing or capped details cannot authorize credit use. Preserve independent usage.
		let reset_credits = summary
			.and_then(Value::as_object)
			.zip(reported_available_count)
			.and_then(|(summary, count)| {
				account_api::decode_credit_rows(
					summary,
					count,
					["resetType", "grantedAt", "expiresAt"],
				)
				.ok()
			});

		Ok(Self {
			quota_windows,
			reported_available_count,
			reset_credits,
			ordinary_usage_allowed: Some(allowed),
			conditions,
			credit_balance: account_api::credit_balance(conditions, credits),
			banner: account_api_banner::decode_banner(response.get("rateLimitUpsell")),
			plan_type: snapshot
				.get("planType")
				.and_then(Value::as_str)
				.filter(|plan| account_api::is_bounded_scalar(plan, 256))
				.map(str::to_owned),
			account_id: Some(account.to_owned()),
			user_id: Some(projected_user.to_owned()),
		})
	}
}

#[cfg(test)]
mod tests {
	use serde_json::Value;

	use crate::account_api::{
		self, AccountApiProtocolError, AccountApiUsage, MAX_ACCOUNT_API_BODY_BYTES,
	};

	fn native() -> Value {
		serde_json::json!({
			"accountId":"workspace", "ordinaryUsageAllowed":false,
			"rateLimits":{"limitId":"codex","planType":"team",
				"primary":{"usedPercent":73,"windowDurationMins":10_080,"resetsAt":1_900_000_000},
				"credits":{"hasCredits":true,"unlimited":false,"balance":"23.1234567"},
				"spendControlReached":false,"rateLimitReachedType":"rate_limit_reached"
			},
			"rateLimitUpsell":{"banner_type":"limit","title":"Limit reached","description":"Review usage.",
				"ctas":[{"action":"view_usage","label":"View usage"}]},
			"rateLimitResetCredits":{"availableCount":1,"credits":[
				{"id":"opaque-fixture","status":"available","resetType":"codexRateLimits",
				"grantedAt":1_800_000_000,"expiresAt":null}
			]}
		})
	}

	fn decode(value: &Value) -> Result<AccountApiUsage, AccountApiProtocolError> {
		AccountApiUsage::from_rate_limits(value, "workspace", "user")
	}

	#[test]
	fn native_read_preserves_identity_bound_permission_credits_banner_and_optional_windows() {
		let mut usage = decode(&native()).expect("verified account usage");
		let details = usage.reset_credits.take().expect("native details");

		assert!(details.details_complete);
		assert_eq!(details.credits[0].exact_id().as_str(), "opaque-fixture");
		assert!(!format!("{details:?}").contains("opaque-fixture"));
		assert_eq!(usage.quota_windows[0].result, Ok(None));
		assert_eq!(usage.ordinary_usage_allowed_for("workspace", "other"), None);
		assert_eq!(usage.credit_balance_for("workspace", "other"), None);
		assert_eq!(
			usage,
			account_api::decode_account_api_usage(
				&serde_json::to_vec(&serde_json::json!({
					"account_id":"workspace","user_id":"user","plan_type":"team",
					"rate_limit":{"allowed":false,"primary_window":{
						"used_percent":73,"limit_window_seconds":604_800,"reset_at":1_900_000_000}},
					"credits":{"has_credits":true,"unlimited":false,"balance":"23.1234567"},
					"spend_control":{"reached":false},"rate_limit_reached_type":{"type":"rate_limit_reached"},
					"rate_limit_upsell":native()["rateLimitUpsell"],
					"rate_limit_reset_credits":{"available_count":1}
				}))
				.expect("fixture")
			)
			.expect("direct account usage")
		);
	}

	#[test]
	fn only_the_account_bucket_can_supply_limits_and_missing_values_stay_unknown() {
		let mut value = native();

		value["rateLimitsByLimitId"] = serde_json::json!({"codex":{}, "model":value["rateLimits"]});
		value["rateLimitResetCredits"] = Value::Null;

		let usage = decode(&value).expect("missing windows");

		assert!(usage.quota_windows.iter().all(|window| window.result == Ok(None)));
		assert_eq!(usage.reported_available_count, None);
		assert!(usage.reset_credits.is_none());
		assert_eq!(usage.credit_balance_for("workspace", "user"), None);

		for buckets in
			[serde_json::json!({"model":{}}), serde_json::json!({"codex":{"limitId":"other"}})]
		{
			value["rateLimitsByLimitId"] = buckets;

			assert!(decode(&value).is_err());
		}
	}

	#[test]
	fn wrong_accounts_unverified_permissions_and_oversize_reads_are_rejected() {
		let mut value = native();

		value["accountId"] = serde_json::json!("other");

		assert!(decode(&value).is_err());

		value["accountId"] = serde_json::json!("workspace");
		value["ordinaryUsageAllowed"] = Value::Null;

		assert!(decode(&value).is_err());

		value["extra"] = serde_json::json!("x".repeat(MAX_ACCOUNT_API_BODY_BYTES));

		assert_eq!(decode(&value), Err(AccountApiProtocolError::BodyLimitExceeded));
	}

	#[test]
	fn native_detail_rows_cannot_invent_a_count_or_hide_account_limits() {
		let mut value = native();

		value["rateLimits"]["rateLimitReachedType"] =
			serde_json::json!("workspace_member_usage_limit_reached");
		value["rateLimitResetCredits"]["availableCount"] = serde_json::json!(2);

		let usage = decode(&value).expect("capped inventory");

		assert_eq!(usage.reported_available_count, Some(2));
		assert!(!usage.reset_credits.as_ref().expect("capped rows").details_complete);
		assert_eq!(
			usage.conditions_for("workspace", "user").ordinary_requests_allowed(Some(true)),
			Some(false)
		);

		value["rateLimitResetCredits"]["credits"] = Value::Null;

		assert!(!decode(&value).expect("summary").reset_credits.expect("summary").details_complete);

		value["rateLimitResetCredits"]["availableCount"] = serde_json::json!(-1);

		assert!(decode(&value).is_err());
	}
}
