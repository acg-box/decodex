//! Apply account-specific offers at display time. Never infer a missing plan.
use decodex_protocol::PublishedTierRates;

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

pub(super) fn usage(
	tier: &str,
	published: Option<&PublishedTierRates>,
	plan: Option<&str>,
	now: i64,
) -> Option<Rate> {
	if tier == "default" {
		return Some(Rate::standard());
	}
	let row = published?;
	if row.business_fast_until.is_some_and(|end| now < end) && matches!(plan?, "business" | "team")
	{
		return Some(Rate::standard());
	}
	let credits = match &row.eligible_credits {
		Some((promo, end)) if now < *end => Some(format!("{promo}× eligible credits")),
		_ if row.credits != row.included => Some(format!("{}× credits", row.credits)),
		_ => None,
	};
	Some(Rate { included: format!("{}×", row.included), credits })
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn apply_offers_only_until_the_published_deadline() {
		let row = PublishedTierRates {
			included: "2.5".into(),
			credits: "2".into(),
			business_fast_until: Some(10),
			eligible_credits: None,
			max_speed: None,
		};
		let fast = |plan, now| usage("priority", Some(&row), plan, now);
		assert_eq!(fast(None, 9), None);
		assert_eq!(fast(Some("team"), 9), Some(Rate::standard()));
		assert_eq!(fast(Some("business"), 10), fast(None, 10));
		assert_eq!(fast(None, 10).unwrap().description(), "2.5× included / 2× credits");
		assert_eq!(fast(Some("pro"), 9), fast(None, 10));
		let row = PublishedTierRates {
			included: "6".into(),
			credits: "6".into(),
			business_fast_until: None,
			eligible_credits: Some(("3".into(), 10)),
			max_speed: None,
		};
		let ultra = |now| usage("ultrafast", Some(&row), None, now).unwrap().description();
		assert_eq!(ultra(9), "6× included / 3× eligible credits");
		assert_eq!(ultra(10), "6× usage");
		assert_eq!(usage("priority", None, None, 0), None);
		assert_eq!(usage("default", None, None, 0), Some(Rate::standard()));
	}
}
