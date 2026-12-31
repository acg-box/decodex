//! Optional rendered images for one verified answer. Keep the original journal
//! readable by older clients and keep image bytes out of status and answer JSON.

use std::{
	fs::{self, File},
	io::{BufReader, Cursor, ErrorKind, Read as _},
	path::Path,
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use png::{Decoder, Limits};
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

use crate::{
	Answer, Phase, Receipt, Result,
	chrome::Chrome,
	page,
	store::{self, Record},
};

const ADAPTER: &str = include_str!("../assets/answer-images.js");
const MAX_IMAGES: usize = 4;
const MAX_CHARS: usize = 2 * 1_024 * 1_024;
const MAX_FILE_BYTES: u64 = (MAX_CHARS + 512) as u64;
const MAX_PIXELS: u32 = 4 * 1_024 * 1_024;

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Images {
	pub images: Vec<String>,
	pub omitted: usize,
}
impl Images {
	fn check(&self) -> Result<()> {
		if self.images.len() > MAX_IMAGES
			|| self.images.iter().map(String::len).sum::<usize>() > MAX_CHARS
			|| !self.images.iter().all(|data| valid_png(data))
		{
			return Err("Invalid or oversized research images.".into());
		}

		Ok(())
	}

	// Binding the file to both identities prevents a copied or stale set of
	// images from being returned with another complete answer.
	fn digest(&self, receipt: &Receipt, answer: &Answer) -> Result<String> {
		let url = verified_url(receipt, answer)?;
		let bytes =
			serde_json::to_vec(&(&receipt.id, url, answer, self)).map_err(|e| e.to_string())?;

		Ok(store::digest(&bytes))
	}
}

#[derive(Deserialize, Serialize)]
struct Saved {
	digest: String,
	data: Images,
}

pub(crate) fn load(root: &Path, receipt: &Receipt, answer: &Answer) -> Result<Images> {
	let path = root.join(format!("{}.images", receipt.id));
	let metadata = match fs::symlink_metadata(&path) {
		Ok(metadata) => metadata,
		Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Images::default()),
		Err(error) => return Err(error.to_string()),
	};

	if !metadata.is_file() || metadata.len() > MAX_FILE_BYTES {
		return Err("Invalid research image file.".into());
	}

	let file = File::open(path).map_err(|e| e.to_string())?;
	let saved: Saved = serde_json::from_reader(BufReader::new(file.take(MAX_FILE_BYTES)))
		.map_err(|e| e.to_string())?;

	if saved.digest != saved.data.digest(receipt, answer)? {
		return Err("Research image verification failed.".into());
	}

	saved.data.check()?;

	Ok(saved.data)
}

pub(crate) async fn capture(browser: &mut Chrome, root: &Path, record: &Record) -> Result<()> {
	let answer = record.answer.as_ref().ok_or("Missing answer.")?;
	let url = verified_url(&record.receipt, answer)?;
	let args = serde_json::json!([url, answer.message_id, MAX_IMAGES, MAX_CHARS, MAX_PIXELS]);
	let mut observation = browser.evaluate(&format!("({ADAPTER})(...{args})")).await?;

	if observation["url"] != url || observation["messageId"] != answer.message_id {
		return Err("The displayed research answer changed.".into());
	}

	let data = Images {
		images: serde_json::from_value(observation["images"].take()).map_err(|e| e.to_string())?,
		omitted: observation["omitted"].as_u64().ok_or("Missing image count.")? as usize,
	};

	if data.images.is_empty() && data.omitted == 0 {
		return Ok(());
	}

	data.check()?;

	let saved = Saved { digest: data.digest(&record.receipt, answer)?, data };
	let mut file = NamedTempFile::new_in(root).map_err(|e| e.to_string())?;

	serde_json::to_writer(&mut file, &saved).map_err(|e| e.to_string())?;

	file.as_file().sync_all().map_err(|e| e.to_string())?;
	file.persist(root.join(format!("{}.images", record.receipt.id))).map_err(|e| e.to_string())?;

	Ok(())
}

fn verified_url<'a>(receipt: &'a Receipt, answer: &Answer) -> Result<&'a str> {
	let url = receipt.conversation_url.as_deref().ok_or("Missing conversation.")?;

	if receipt.phase != Phase::Complete
		|| answer.message_id.is_empty()
		|| !receipt.execution.as_ref().is_some_and(|execution| {
			execution.is_pro() && execution.message_id == answer.message_id
		}) {
		return Err("Unverified research answer.".into());
	}

	page::conversation_url(url)?;

	Ok(url)
}

// Check dimensions before allocating scanlines. A PNG signature alone cannot
// establish that the page supplied a complete, decodable image.
fn valid_png(data: &str) -> bool {
	let Ok(bytes) = STANDARD.decode(data) else { return false };
	let mut decoder = Decoder::new(Cursor::new(bytes));

	decoder.set_ignore_text_chunk(true);
	decoder.set_ignore_iccp_chunk(true);
	decoder.set_limits(Limits { bytes: 16 * 1_024 * 1_024 });

	let Ok(mut reader) = decoder.read_info() else { return false };
	let info = reader.info();

	if info.width.saturating_mul(info.height) > MAX_PIXELS
		|| info.animation_control.is_some()
		|| info.width > 16_384
		|| info.height > 16_384
	{
		return false;
	}

	loop {
		match reader.next_row() {
			Ok(Some(_)) => continue,
			Ok(None) => return reader.finish().is_ok(),
			Err(_) => return false,
		}
	}
}
