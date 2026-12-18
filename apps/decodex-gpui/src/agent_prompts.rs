//! Cached ZenQuotes prompts with a curated, attributed offline collection.
use std::{
	collections::{BTreeSet, hash_map::RandomState},
	env, fs,
	hash::BuildHasher,
	io::Read as _,
	sync::{LazyLock, Mutex, MutexGuard},
	time::{Duration, SystemTime, UNIX_EPOCH},
};
#[cfg(not(test))] use std::{
	process,
	sync::atomic::{AtomicBool, AtomicU64, Ordering},
};

use reqwest::{blocking::Client, redirect::Policy};
use serde::{Deserialize, Serialize};

const CACHE_TTL: u64 = 60 * 60;
const MAX_CACHE_BYTES: u64 = 128 * 1_024;

static CURATED: LazyLock<Vec<Quote>> = LazyLock::new(|| {
	serde_json::from_str(include_str!("../../../assets/quotes/zenquotes-curated.json"))
		.expect("checked-in quote collection")
});
static QUOTES: LazyLock<Mutex<Option<Cache>>> = LazyLock::new(|| Mutex::new(read_cache()));
static SESSION_TEXT: LazyLock<String> = LazyLock::new(choose_quote);

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct Quote {
	pub q: String,
	pub a: String,
}
impl Quote {
	fn display(&self) -> String {
		format!("{} — {}", self.q, self.a)
	}
}

#[derive(Deserialize, Serialize)]
struct Cache {
	fetched: u64,
	quotes: Vec<Quote>,
}
impl Cache {
	fn is_fresh_at(&self, time: u64) -> bool {
		time.checked_sub(self.fetched).is_some_and(|age| age < CACHE_TTL)
	}
}

/// Keep the placeholder stable across windows, conversations, and cache refreshes.
pub(super) fn session_quote() -> String {
	SESSION_TEXT.clone()
}

/// Refresh stale quotes outside the UI thread without changing a displayed quote.
#[cfg(not(test))]
pub(super) fn refresh_cache() {
	static LAST_ATTEMPT: AtomicU64 = AtomicU64::new(0);
	static REFRESHING: AtomicBool = AtomicBool::new(false);

	let time = now();

	if cached_quotes().as_ref().is_some_and(|cache| cache.is_fresh_at(time))
		|| REFRESHING.swap(true, Ordering::AcqRel)
	{
		return;
	}
	if time.saturating_sub(LAST_ATTEMPT.load(Ordering::Relaxed)) >= 60 {
		LAST_ATTEMPT.store(time, Ordering::Relaxed);

		if let Some(cache) = fetch_cache() {
			let _ = write_cache(&cache);

			*cached_quotes() = Some(cache);
		}
	}

	REFRESHING.store(false, Ordering::Release);
}

fn cached_quotes() -> MutexGuard<'static, Option<Cache>> {
	QUOTES.lock().unwrap_or_else(|error| error.into_inner())
}

fn choose_quote() -> String {
	let entropy = RandomState::new().hash_one(super::unique_command()) as usize;
	let cache = cached_quotes();
	let choices =
		cache.as_ref().map_or_else(|| CURATED.as_slice(), |cache| cache.quotes.as_slice());

	choices[entropy % choices.len()].display()
}

fn cache_path() -> Option<std::path::PathBuf> {
	Some(std::path::PathBuf::from(env::var_os("HOME")?).join("Library/Caches/Decodex/quotes.json"))
}

fn now() -> u64 {
	SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

fn filter_quotes(quotes: Vec<Quote>) -> Vec<Quote> {
	let mut seen = BTreeSet::new();

	quotes
		.into_iter()
		.filter(|quote| {
			(8..=65).contains(&quote.q.len())
				&& quote.q.is_ascii()
				&& !quote.q.chars().any(char::is_control)
				&& !quote.q.contains(['<', '>'])
				&& !quote.a.is_empty()
				&& quote.a.len() <= 80
				&& !quote.a.chars().any(char::is_control)
				&& quote.a.is_ascii()
				&& !quote.a.contains(['<', '>'])
				&& seen.insert(quote.q.clone())
		})
		.take(50)
		.collect()
}

fn read_cache() -> Option<Cache> {
	let path = cache_path()?;

	if fs::metadata(&path).ok()?.len() > MAX_CACHE_BYTES {
		return None;
	}

	let mut cache: Cache = serde_json::from_slice(&fs::read(path).ok()?).ok()?;

	cache.quotes = filter_quotes(cache.quotes);

	(!cache.quotes.is_empty()).then_some(cache)
}

fn fetch_cache() -> Option<Cache> {
	let client =
		Client::builder().timeout(Duration::from_secs(6)).redirect(Policy::none()).build().ok()?;
	let response =
		client.get("https://zenquotes.io/api/quotes").send().ok()?.error_for_status().ok()?;
	let mut bytes = Vec::new();

	response.take(MAX_CACHE_BYTES + 1).read_to_end(&mut bytes).ok()?;

	if bytes.len() as u64 > MAX_CACHE_BYTES {
		return None;
	}

	let quotes = filter_quotes(serde_json::from_slice(&bytes).ok()?);

	(!quotes.is_empty()).then(|| Cache { fetched: now(), quotes })
}

#[cfg(not(test))]
fn write_cache(cache: &Cache) -> Option<()> {
	let path = cache_path()?;

	fs::create_dir_all(path.parent()?).ok()?;

	let staging = path.with_extension(format!("{}.tmp", process::id()));

	fs::write(&staging, serde_json::to_vec(cache).ok()?).ok()?;
	fs::rename(staging, path).ok()?;

	Some(())
}

#[cfg(test)]
mod tests {
	use crate::shell::agent_surface::prompts::{self, CACHE_TTL, CURATED, Cache, Quote};

	#[test]
	fn fresh_quotes_need_no_request_until_the_service_updates_its_batch() {
		let cache = Cache { fetched: 12_000, quotes: Vec::new() };

		assert!(cache.is_fresh_at(cache.fetched));
		assert!(cache.is_fresh_at(cache.fetched + CACHE_TTL - 1));
		assert!(!cache.is_fresh_at(cache.fetched + CACHE_TTL));
		assert!(!cache.is_fresh_at(cache.fetched - 1));
	}

	#[test]
	fn remote_quotes_reject_markup_long_text_and_duplicates() {
		let quote = |q: &str, a: &str| Quote { q: q.into(), a: a.into() };
		let result = prompts::filter_quotes(vec![
			quote("Keep asking questions.", "Example"),
			quote("Keep asking questions.", "Example"),
			quote("<script>bad</script>", "Example"),
			quote(&"x".repeat(66), "Example"),
			quote("A valid short phrase.", "<b>Author</b>"),
		]);

		assert_eq!(result.len(), 1);
	}

	#[test]
	#[ignore = "Requires the public ZenQuotes service; run explicitly for live integration verification"]
	fn live_quote_cache_fetch() {
		let cache = prompts::fetch_cache().expect("live ZenQuotes batch with displayable entries");

		assert!(cache.is_fresh_at(prompts::now()));
		assert!(cache.quotes.iter().all(|quote| quote.display().contains(" — ")));
	}

	#[test]
	fn offline_quotes_are_short_attributed_and_stable() {
		for quote in CURATED.iter() {
			assert!(quote.q.is_ascii() && quote.q.len() <= 80);
			assert!(!quote.a.is_empty());
			assert!(quote.display().ends_with(&quote.a));
		}

		let first = prompts::session_quote();

		assert_eq!(prompts::session_quote(), first);
		assert_eq!(
			Quote { q: "Keep asking questions.".into(), a: "Example".into() }.display(),
			"Keep asking questions. — Example"
		);
	}
}
