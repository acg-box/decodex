//! ChatGPT documentation fills gaps in model/list. It never enables a tier.
use std::sync::LazyLock;

use serde::Deserialize;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalog {
	#[serde(rename = "pricing")]
	_pricing: String,
	#[serde(rename = "speed")]
	_speed: String,
	#[serde(default, deserialize_with = "deadline")]
	business_fast_until: i64,
	#[serde(default, deserialize_with = "deadline")]
	eligible_credits_until: i64,
	priority: Vec<Row>,
	ultrafast: Vec<Row>,
}

fn deadline<'de, D: serde::Deserializer<'de>>(input: D) -> Result<i64, D::Error> {
	OffsetDateTime::parse(&String::deserialize(input)?, &Rfc3339)
		.map(|end| end.unix_timestamp())
		.map_err(serde::de::Error::custom)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
	models: Vec<String>,
	included: f32,
	credits: f32,
	eligible_credits: Option<f32>,
	max_speed: Option<f32>,
}

static TABLE: LazyLock<Option<Catalog>> =
	LazyLock::new(|| serde_json::from_str(include_str!("official-rates.json")).ok());

impl Catalog {
	fn lookup(&self, model: &str, tier: &str) -> Option<&Row> {
		let rows = match tier {
			"priority" => &self.priority,
			"ultrafast" => &self.ultrafast,
			_ => return None,
		};
		rows.iter().find(|row| row.models.iter().any(|id| id == model))
	}

	fn usage(&self, model: &str, tier: &str, plan: Option<&str>, now: i64) -> Option<Rate> {
		if tier == "default" {
			return Some(Rate::standard());
		}
		let row = self.lookup(model, tier)?;
		// An unknown plan cannot rule out the temporary Business rate.
		if tier == "priority"
			&& now < self.business_fast_until
			&& matches!(plan?, "business" | "team")
		{
			return Some(Rate::standard());
		}
		let credits = match row.eligible_credits {
			Some(promo) if now < self.eligible_credits_until =>
				Some(format!("{promo}× eligible credits")),
			_ if row.credits != row.included => Some(format!("{}× credits", row.credits)),
			_ => None,
		};
		Some(Rate { included: format!("{}×", row.included), credits })
	}
}

pub(super) fn limit(model: &str, tier: &str) -> Option<String> {
	Some(format!("up to {}×", TABLE.as_ref()?.lookup(model, tier)?.max_speed?))
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Rate {
	pub included: String,
	pub credits: Option<String>,
}

impl Rate {
	fn standard() -> Self {
		Self { included: "1×".into(), credits: None }
	}

	pub fn description(&self) -> String {
		match &self.credits {
			Some(credits) => format!("{} included / {credits}", self.included),
			None => format!("{} usage", self.included),
		}
	}
}

pub(super) fn usage(model: &str, tier: &str, plan: Option<&str>, now: i64) -> Option<Rate> {
	TABLE.as_ref()?.usage(model, tier, plan, now)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn each_model_has_one_rate_per_tier() {
		let catalog = TABLE.as_ref().unwrap();
		for rows in [&catalog.priority, &catalog.ultrafast] {
			let mut models = std::collections::HashSet::new();
			assert!(!rows.is_empty());
			for row in rows {
				assert!(!row.models.is_empty());
				for model in &row.models {
					assert!(!model.is_empty() && models.insert(model));
				}
				for n in
					[Some(row.included), Some(row.credits), row.eligible_credits, row.max_speed]
						.into_iter()
						.flatten()
				{
					assert!(n.is_finite() && n > 0.);
				}
			}
		}
	}

	#[test]
	fn rates_distinguish_generation_speed_from_usage_and_expire_promotions() {
		let catalog: Catalog = serde_json::from_str(
			r#"{
            "pricing":"", "speed":"",
            "business_fast_until":"2026-01-01T00:00:00-08:00",
            "eligible_credits_until":"2026-03-01T00:00:00-08:00",
            "priority":[{"models":["a"],"included":2.5,"credits":2}],
            "ultrafast":[{"models":["b"],"included":6,"credits":6,"eligible_credits":3}]
        }"#,
		)
		.unwrap();
		let end = catalog.business_fast_until;
		let fast = |plan, now| catalog.usage("a", "priority", plan, now);
		assert_eq!(fast(None, end - 1), None);
		assert_eq!(fast(Some("team"), end - 1), Some(Rate::standard()));
		assert_eq!(fast(Some("business"), end), fast(None, end));
		assert_eq!(fast(None, end).unwrap().description(), "2.5× included / 2× credits");
		assert_eq!(fast(Some("pro"), end - 1), fast(None, end));
		let end = catalog.eligible_credits_until;
		let ultra = |now| catalog.usage("b", "ultrafast", None, now).unwrap().description();
		assert_eq!(ultra(end - 1), "6× included / 3× eligible credits");
		assert_eq!(ultra(end), "6× usage");
		assert_eq!(catalog.usage("b", "priority", None, end), None);
		assert_eq!(catalog.usage("unknown", "ultrafast", None, end), None);
	}
}
