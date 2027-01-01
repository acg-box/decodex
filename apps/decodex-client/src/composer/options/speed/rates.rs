//! Compare published base rates across models, independent of routing and promotions.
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

pub(super) fn usage(tier: &str, published: Option<&PublishedTierRates>) -> Option<Rate> {
	if tier == "default" {
		return Some(Rate::standard());
	}

	let row = published?;

	Some(Rate {
		included: format!("{}×", row.included),
		credits: (row.credits != row.included).then(|| format!("{}× credits", row.credits)),
	})
}

#[cfg(test)]
mod tests {
	use crate::composer::options::speed::rates::{self, PublishedTierRates, Rate};

	#[test]
	fn show_base_rates_and_distinguish_credits_only_when_they_differ() {
		let mut row =
			PublishedTierRates { included: "2".into(), credits: "2".into(), max_speed: None };

		assert_eq!(rates::usage("priority", Some(&row)).unwrap().description(), "2× usage");

		row.included = "2.5".into();

		assert_eq!(
			rates::usage("priority", Some(&row)).unwrap().description(),
			"2.5× included / 2× credits"
		);
		assert_eq!(rates::usage("priority", None), None);
		assert_eq!(rates::usage("default", None), Some(Rate::standard()));
	}
}
