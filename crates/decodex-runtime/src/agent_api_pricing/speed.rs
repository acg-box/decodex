//! Display-only ChatGPT tier rates. Only the reviewed numeric slots may change online.
use std::sync::LazyLock;

use decodex_protocol::{AgentModelDto, PublishedTierRates};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{DAY_MICROS, PriceSource, markdown, now};

const PRICING: &str = "https://learn.chatgpt.com/docs/pricing.md";
const SPEED: &str = "https://learn.chatgpt.com/docs/agent-configuration/speed.md";
static BASE: LazyLock<Catalog> = LazyLock::new(|| {
	serde_json::from_str(include_str!("official-rates.json")).expect("bundled ChatGPT rates")
});

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Catalog {
	#[serde(default)]
	checked_at_micros: i64,
	scope: String,
	business_fast_until: Option<i64>,
	eligible_credits_until: Option<i64>,
	priority: Vec<Row>,
	ultrafast: Vec<Row>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Row {
	models: Vec<String>,
	included: String,
	credits: String,
	#[serde(skip_serializing_if = "Option::is_none")]
	eligible_credits: Option<String>,
	#[serde(skip_serializing_if = "Option::is_none")]
	max_speed: Option<String>,
}

impl PriceSource for Catalog {
	const INTERVAL: i64 = DAY_MICROS / 4;

	fn bundled() -> Self {
		BASE.clone()
	}

	fn checked_at(&self) -> Option<i64> {
		let valid = |rows: &[Row], base: &[Row]| {
			rows.len() == base.len()
				&& rows.iter().zip(base).all(|(row, old)| {
					row.models == old.models
						&& row.eligible_credits.is_some() == old.eligible_credits.is_some()
						&& row.max_speed.is_some() == old.max_speed.is_some()
						&& number(&row.included).is_some()
						&& number(&row.credits).is_some()
						&& row.eligible_credits.as_deref().is_none_or(|n| number(n).is_some())
						&& row.max_speed.as_deref().is_none_or(|n| number(n).is_some())
				})
		};
		(self.scope == BASE.scope
			&& self.business_fast_until == BASE.business_fast_until
			&& self.eligible_credits_until == BASE.eligible_credits_until
			&& valid(&self.priority, &BASE.priority)
			&& valid(&self.ultrafast, &BASE.ultrafast))
		.then_some(self.checked_at_micros)
	}

	async fn fetch(client: &Client) -> Option<Self> {
		let (pricing, speed) = tokio::join!(markdown(client, PRICING), markdown(client, SPEED));
		Self::parse(&pricing?, &speed?, &BASE)
	}
}

impl Catalog {
	pub(crate) fn annotate(&self, models: &mut [AgentModelDto]) {
		for model in models {
			for tier in &mut model.service_tiers {
				let rows = match tier.id.as_str() {
					"priority" => &self.priority,
					"ultrafast" => &self.ultrafast,
					_ => continue,
				};
				let Some(row) =
					rows.iter().find(|row| row.models.iter().any(|m| m == model.model.as_str()))
				else {
					continue;
				};
				tier.published = Some(PublishedTierRates {
					included: row.included.clone(),
					credits: row.credits.clone(),
					eligible_credits: row.eligible_credits.clone().zip(self.eligible_credits_until),
					business_fast_until: if tier.id.as_str() == "priority" {
						self.business_fast_until
					} else {
						None
					},
					max_speed: row.max_speed.clone(),
				});
			}
		}
	}

	fn parse(pricing: &str, speed: &str, base: &Self) -> Option<Self> {
		let prices = section(pricing, "Speed multipliers", "Token rates")?;
		let (fast, ultra) = prices.split_once("\nUltrafast\n")?;
		let speed = section(speed, "Fast mode", "Codex CLI controls")?;
		let mut result = base.clone();
		let mut scope = String::new();
		read_rows(fast, &mut result.priority, &mut scope)?;
		read_rows(ultra, &mut result.ultrafast, &mut scope)?;
		read_limits(speed, &mut result.ultrafast, &mut scope)?;
		// Keep model names, column order, offer terms and plan conditions in the
		// fingerprint. A changed interpretation requires review, even for a valid number.
		let normalized = scope.split_whitespace().collect::<Vec<_>>().join(" ");
		let digest = Sha256::digest(normalized.as_bytes())
			.iter()
			.map(|b| format!("{b:02x}"))
			.collect::<String>();
		if digest != base.scope {
			#[cfg(test)]
			eprintln!("Review the official terms and table layout. Observed scope: {digest}");
			return None;
		}
		result.checked_at_micros = now();
		Some(result)
	}
}

fn section<'a>(text: &'a str, start: &str, end: &str) -> Option<&'a str> {
	Some(text.split_once(&format!("\n## {start}\n"))?.1.split_once(&format!("\n## {end}\n"))?.0)
}

fn number(s: &str) -> Option<&str> {
	let digits = |n: &str| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit());
	let decimal = s.split_once('.').map_or_else(|| digits(s), |(a, b)| digits(a) && digits(b));
	(s.len() <= 6 && decimal && s.parse::<f32>().ok()? > 0.).then_some(s)
}

fn multiplier(s: &str) -> Option<String> {
	Some(number(s.strip_suffix('x')?)?.into())
}

fn read_rows(text: &str, rows: &mut [Row], scope: &mut String) -> Option<()> {
	let mut pending = rows.iter_mut();
	for line in text.lines().map(str::trim) {
		scope.push('\n');
		if !line.starts_with("| GPT-") {
			if line.starts_with("| ---") && line.bytes().all(|b| matches!(b, b'-' | b'|' | b' ')) {
				continue;
			}
			scope.push_str(line);
			continue;
		}
		let mut cells = line.strip_prefix('|')?.strip_suffix('|')?.split('|').map(str::trim);
		let models = cells.next()?;
		let row = pending.next()?;
		if !models
			.split("<br />")
			.map(|s| s.trim().to_ascii_lowercase().replace(' ', "-"))
			.eq(row.models.iter().cloned())
		{
			return None;
		}
		row.included = multiplier(cells.next()?)?;
		let credits = cells.next()?;
		scope.push_str(models);
		row.credits = match (row.eligible_credits.is_some(), credits.split_once(r"\* / ")) {
			(true, Some((eligible, normal))) => {
				// These values also occur in the eligibility footnote. Review both together.
				scope.push_str(credits);
				scope.push_str(&row.included);
				row.eligible_credits = Some(multiplier(eligible)?);
				multiplier(normal)?
			},
			(false, None) => multiplier(credits)?,
			_ => return None,
		};
		if cells.next().is_some() {
			return None;
		}
	}
	pending.next().is_none().then_some(())
}

fn read_limits(text: &str, rows: &mut [Row], scope: &mut String) -> Option<()> {
	let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");
	let mut rest = normalized.as_str();
	let marker = "generates tokens at up to ";
	// The reviewed text binds each claim to its model group in publication order.
	for limit in rows.iter_mut().filter_map(|r| r.max_speed.as_mut()) {
		let (before, claim) = rest.split_once(marker)?;
		let (amount, after) = claim.split_once(" times")?;
		*limit = number(if amount == "eight" { "8" } else { amount })?.into();
		scope.push('\n');
		scope.push_str(before);
		scope.push_str(marker);
		scope.push_str("# times");
		rest = after;
	}
	scope.push_str(rest);
	Some(())
}

#[cfg(test)]
mod tests {
	use super::*;

	use super::super::Prices;
	use std::time::Duration;

	#[test]
	fn only_reviewed_slots_can_change() {
		let pricing = "\n## Speed multipliers\nFast\n| Model | Included | Credits |\n| GPT-7 A | 2x | 1x |\nUltrafast\n| Model | Included | Credits |\n| GPT-7 B | 6x | 3x |\nTeam through April.\n## Token rates\n";
		let speed = "\n## Fast mode\nGPT-7 B generates tokens at up to 4 times Standard.\n## Codex CLI controls\n";
		let base: Catalog = serde_json::from_str(
			r#"{
            "scope":"8a29ccb06dfc60e01abf095f896592f5a8007c97003f4462ceef7afb21104911",
            "priority":[{"models":["gpt-7-a"], "included":"2", "credits":"1"}],
            "ultrafast":[{"models":["gpt-7-b"],"included":"6","credits":"3","max_speed":"4"}]
        }"#,
		)
		.unwrap();
		let revised = Catalog::parse(
			&pricing.replace("2x | 1x", "2.5x | 2x"),
			&speed.replace("4 times", "5 times"),
			&base,
		)
		.unwrap();
		assert_eq!(revised.priority[0].included, "2.5");
		assert_eq!(revised.priority[0].credits, "2");
		assert_eq!(revised.ultrafast[0].max_speed.as_deref(), Some("5"));
		for (old, new) in [
			("2x", "0x"),
			("1x", "-1x"),
			("2x", "unknown"),
			("GPT-7 B", "GPT-7 C"),
			("April", "May"),
			("Team", "Business"),
			("Included | Credits", "Credits | Included"),
			("## Token rates", ""),
		] {
			assert!(Catalog::parse(&pricing.replace(old, new), speed, &base).is_none(), "{old}");
		}
		assert!(Catalog::parse(pricing, &speed.replace("GPT-7 B", "GPT-7 A"), &base).is_none());
	}

	#[test]
	fn rates_annotate_only_advertised_tiers_and_preserve_native_text() {
		let mut page = crate::agent_capabilities::ModelCatalogPages::default();
		page.push(&serde_json::json!({"data":[
            {"model":"gpt-6.3-astra","displayName":"Astra","supportedReasoningEfforts":[],"serviceTiers":[{"id":"priority","description":"3x speed"}]},
            {"model":"gpt-6.2-astra","displayName":"Astra","supportedReasoningEfforts":[]},
            {"model":"unknown","displayName":"Unknown","supportedReasoningEfforts":[],"serviceTiers":[{"id":"priority"}]}
        ]})).unwrap();
		let mut rates = Catalog::bundled();
		rates.priority[0].included = "1.25".into();
		rates.annotate(&mut page.models);
		let tiers = &page.models[0].service_tiers;
		assert_eq!(tiers.len(), 1);
		assert_eq!(tiers[0].description, "3x speed");
		assert_eq!(tiers[0].published.as_ref().unwrap().included, "1.25");
		assert!(page.models[1].service_tiers.is_empty());
		assert!(page.models[2].service_tiers[0].published.is_none());
		let encoded = serde_json::to_vec(&page.models).unwrap();
		assert_eq!(serde_json::from_slice::<Vec<AgentModelDto>>(&encoded).unwrap(), page.models);
	}

	#[tokio::test]
	async fn use_verified_cache_for_six_hours_and_reject_unreviewed_data() {
		let directory = tempfile::tempdir().unwrap();
		let path = directory.path().join("rates.json");
		let mut rates = Catalog::bundled();
		rates.checked_at_micros = now() - 5 * 3_600_000_000;
		rates.priority[0].credits = "1.5".into();
		std::fs::write(&path, serde_json::to_vec(&rates).unwrap()).unwrap();
		let cache = Prices::<Catalog>::new(path);
		assert_eq!(cache.snapshot().await, rates);
		let state = cache.state.lock().await;
		assert!(!state.refreshing);
		assert_eq!(state.next_refresh, rates.checked_at_micros + 6 * 3_600_000_000);
		rates.priority[0].credits = "0".into();
		assert_eq!(rates.checked_at(), None);
		rates.priority[0].credits = "1".into();
		rates.scope.clear();
		assert_eq!(rates.checked_at(), None);
	}

	#[tokio::test]
	#[ignore = "reads the official ChatGPT speed and pricing pages"]
	async fn published_rates_match() {
		let dir = tempfile::tempdir().unwrap();
		let path = dir.path().join("speed-rates-cache.json");
		let prices = Prices::<Catalog>::new(path.clone());
		assert_eq!(prices.snapshot().await, *BASE);
		tokio::time::timeout(Duration::from_secs(15), async {
			while prices.state.lock().await.refreshing {
				tokio::time::sleep(Duration::from_millis(20)).await;
			}
		})
		.await
		.unwrap();
		let mut live = prices.snapshot().await;
		assert!(
			live.checked_at_micros > 0,
			"Review both official pages, network access and offer conditions."
		);
		assert!(path.is_file());
		let reopened = Prices::<Catalog>::new(path);
		assert_eq!(reopened.snapshot().await, live);
		assert!(!reopened.state.lock().await.refreshing);
		live.checked_at_micros = 0;
		assert_eq!(live, *BASE, "Update the bundled fallback after reviewing the official rates");
		println!(
			"Verified {} Fast and {} Ultrafast models",
			live.priority.iter().map(|r| r.models.len()).sum::<usize>(),
			live.ultrafast.iter().map(|r| r.models.len()).sum::<usize>()
		);
	}
}
