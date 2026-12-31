//! Resolve exact native media and keep each byte chunk bound to the same source and content.
#[cfg(unix)] use std::os::unix::fs::OpenOptionsExt as _;
use std::{fs::OpenOptions, future::Future, io::Read, path::Path, sync::Arc, time::Duration};

use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::{sync::Mutex, task, time};

use crate::agent_usage_estimate::{Source, SourceKey};
use decodex_codex::app_server_client::ClientError;
use decodex_protocol::{
	AGENT_MEDIA_CHUNK_BYTES, AgentMediaRequest, AgentMediaResult, EntityId, MAX_AGENT_MEDIA_BYTES,
};

// Keep at most one decoded deferred image per host. A miss, including eviction by
// another transfer, takes the ordinary exact read and verifies the same fingerprint.
const TRANSFER_LIFETIME: Duration = Duration::from_secs(120);

#[derive(Clone, Default)]
pub(crate) struct Transfers(Arc<Mutex<Option<Transfer>>>);
impl Transfers {
	pub(crate) async fn read<F, Fut>(
		&self,
		source: F,
		directory: impl Fn(&SourceKey) -> Option<String>,
		request: &AgentMediaRequest,
	) -> AgentMediaResult
	where
		F: Fn() -> Fut,
		Fut: Future<Output = Option<Source>>,
	{
		if request.offset as usize >= MAX_AGENT_MEDIA_BYTES
			|| (request.offset > 0 && request.fingerprint.is_none())
		{
			return AgentMediaResult::Unavailable;
		}

		let Some(before) = source().await else { return AgentMediaResult::Unavailable };

		if before.key.work != request.work_id.as_str()
			|| before.key.thread != request.thread_id.as_str()
			|| before.client.history_guard(before.key.history_revision).is_none()
		{
			return AgentMediaResult::Unavailable;
		}

		let mut image = None;
		let result = if let Some(chunk) = self.continuation(&before, request).await {
			chunk
		} else {
			let read = load(&before, request, directory(&before.key));

			match time::timeout(Duration::from_secs(25), read).await {
				Ok(Ok((attachment, deferred))) => {
					let chunk = attachment.chunk(&before.key, request);

					if deferred && request.offset == 0 {
						image = Some(attachment);
					}

					chunk
				},
				Ok(Err(error)) => error,
				Err(_) => AgentMediaResult::Unavailable,
			}
		};
		let Some(after) = source().await else { return AgentMediaResult::Unavailable };

		if before.key != after.key
			|| before.client.connection_identity() != after.client.connection_identity()
			|| after.client.history_guard(after.key.history_revision).is_none()
		{
			return AgentMediaResult::Unavailable;
		}

		if let Some(image) = image
			&& image.bytes.len() > AGENT_MEDIA_CHUNK_BYTES
			&& matches!(result, AgentMediaResult::Available { .. })
		{
			self.start(before, request, image).await;
		}

		result
	}

	async fn continuation(
		&self,
		source: &Source,
		request: &AgentMediaRequest,
	) -> Option<AgentMediaResult> {
		if request.offset == 0 {
			return None;
		}

		let mut active = self.0.lock().await;

		active.take_if(|t| t.expires <= time::Instant::now());

		let transfer = active.as_ref()?;
		let same_attachment = transfer.owner == source.key
			&& transfer.connection == source.client.connection_identity()
			&& transfer.turn == request.turn_id
			&& transfer.item == request.item_id
			&& transfer.index == request.index;

		if !same_attachment {
			// A known fingerprint cannot be used with a different binding or coordinate.
			return (request.fingerprint.as_ref() == Some(&transfer.image.fingerprint))
				.then_some(AgentMediaResult::Unavailable);
		}

		let result = transfer.image.chunk(&source.key, request);

		if matches!(result, AgentMediaResult::Available { .. })
			&& request.offset as usize + AGENT_MEDIA_CHUNK_BYTES >= transfer.image.bytes.len()
		{
			*active = None;
		}

		Some(result)
	}

	async fn start(&self, source: Source, request: &AgentMediaRequest, image: Attachment) {
		let expires = time::Instant::now() + TRANSFER_LIFETIME;
		let active = Arc::downgrade(&self.0);
		let mut expiry = task::JoinSet::new();

		expiry.spawn(async move {
			time::sleep_until(expires).await;

			if let Some(active) = active.upgrade() {
				active.lock().await.take_if(|transfer| transfer.expires <= time::Instant::now());
			}
		});
		*self.0.lock().await = Some(Transfer {
			owner: source.key,
			connection: source.client.connection_identity().into(),
			turn: request.turn_id.clone(),
			item: request.item_id.clone(),
			index: request.index,
			image,
			expires,
			_expiry: expiry,
		});
	}
}

struct Transfer {
	owner: SourceKey,
	connection: String,
	turn: EntityId,
	item: EntityId,
	index: u32,
	image: Attachment,
	expires: time::Instant,
	// Dropping or replacing the image also cancels its one-shot expiry task.
	_expiry: task::JoinSet<()>,
}

struct Attachment {
	mime: String,
	bytes: Vec<u8>,
	fingerprint: EntityId,
}
impl Attachment {
	fn new(
		key: &SourceKey,
		connection: &str,
		request: &AgentMediaRequest,
		source_key: Option<&str>,
		mime: String,
		bytes: Vec<u8>,
	) -> Self {
		let mut hash = Sha256::new();

		// Structured fields bind every source transition and the exact native attachment.
		hash.update(
			serde_json::to_vec(&serde_json::json!([
				connection,
				key.generation.as_str(),
				key.account.as_str(),
				key.revision,
				key.history_revision,
				key.work,
				key.thread,
				request.turn_id,
				request.item_id,
				request.index,
				source_key,
				mime
			]))
			.expect("JSON values serialize"),
		);
		hash.update(&bytes);

		let digest: String = hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect();

		Self { mime, bytes, fingerprint: EntityId::new(digest).expect("SHA-256") }
	}

	fn chunk(&self, key: &SourceKey, request: &AgentMediaRequest) -> AgentMediaResult {
		let bytes = &self.bytes;

		if request.fingerprint.as_ref().is_some_and(|expected| expected != &self.fingerprint) {
			return AgentMediaResult::Unavailable;
		}

		let start = request.offset as usize;

		if start >= bytes.len() {
			return AgentMediaResult::Unavailable;
		}

		let end = (start + AGENT_MEDIA_CHUNK_BYTES).min(bytes.len());
		let Ok(account_id) = EntityId::new(key.account.as_str()) else {
			return AgentMediaResult::Unavailable;
		};

		AgentMediaResult::Available {
			request: Box::new(request.clone()),
			account_id,
			fingerprint: self.fingerprint.clone(),
			mime_type: self.mime.clone(),
			total_bytes: bytes.len() as u32,
			bytes: bytes[start..end].to_vec(),
		}
	}
}

enum Media<'a> {
	Uri(&'a str),
	Encoded(&'a str, &'a str),
	Local(&'a str),
}

fn locate(item: &Value, index: usize) -> std::result::Result<Media<'_>, AgentMediaResult> {
	let string = |value: &Value| value.as_str().filter(|text| !text.is_empty()).is_some();

	match item["type"].as_str() {
		Some("userMessage") => {
			let part = item["content"]
				.as_array()
				.and_then(|parts| parts.get(index))
				.ok_or(AgentMediaResult::Unavailable)?;

			match part["type"].as_str() {
				Some("image" | "audio") if string(&part["url"]) =>
					Ok(Media::Uri(part["url"].as_str().expect("checked"))),
				Some("localImage" | "localAudio") if string(&part["path"]) =>
					Ok(Media::Local(part["path"].as_str().expect("checked"))),
				_ => Err(AgentMediaResult::Unsupported),
			}
		},
		Some("dynamicToolCall") => {
			let part = item["contentItems"]
				.as_array()
				.and_then(|parts| parts.get(index))
				.ok_or(AgentMediaResult::Unavailable)?;
			let field = match part["type"].as_str() {
				Some("inputImage") => "imageUrl",
				Some("inputAudio") => "audioUrl",
				_ => return Err(AgentMediaResult::Unsupported),
			};

			Ok(Media::Uri(part[field].as_str().ok_or(AgentMediaResult::Unavailable)?))
		},
		Some("functionCallOutput") => {
			let part = item["output"]
				.as_array()
				.and_then(|parts| parts.get(index))
				.ok_or(AgentMediaResult::Unavailable)?;
			let field = match part["type"].as_str() {
				Some("input_image") => "image_url",
				Some("input_audio") => "audio_url",
				_ => return Err(AgentMediaResult::Unsupported),
			};

			Ok(Media::Uri(part[field].as_str().ok_or(AgentMediaResult::Unavailable)?))
		},
		Some("mcpToolCall") => {
			let part = item["result"]["content"]
				.as_array()
				.and_then(|parts| parts.get(index))
				.ok_or(AgentMediaResult::Unavailable)?;

			if !matches!(part["type"].as_str(), Some("image" | "audio")) {
				return Err(AgentMediaResult::Unsupported);
			}

			Ok(Media::Encoded(
				part["mimeType"].as_str().ok_or(AgentMediaResult::Unavailable)?,
				part["data"].as_str().ok_or(AgentMediaResult::Unavailable)?,
			))
		},
		// The public imageView path omits executor identity. A local app-server can
		// read remote environments; never substitute a same-named service-host file.
		Some("imageView") => Err(AgentMediaResult::Unsupported),
		Some("imageGeneration") if index == 0 => {
			// Native GeneratedImageRef selects fileId before a transitional result.
			if item["fileId"].is_string() {
				return Err(AgentMediaResult::Unsupported);
			}

			// savedPath can belong to a remote executor. The native result bytes
			// retain exact item ownership without interpreting that path locally.
			let data = item["result"]
				.as_str()
				.filter(|data| !data.is_empty())
				.ok_or(AgentMediaResult::Unsupported)?;

			if data.starts_with("data:image/") {
				Ok(Media::Uri(data))
			} else {
				Ok(Media::Encoded("image/png", data))
			}
		},
		_ => Err(AgentMediaResult::Unsupported),
	}
}

fn local_media_sync(path: &str) -> std::result::Result<(String, Vec<u8>), AgentMediaResult> {
	// The admitted Codex child runs on this service host (account_launch/agent_process).
	// Native fs/readFile returns an unbounded base64 frame. A separate metadata request cannot cap
	// that read. Read only the path recovered from the exact native item, never a UI-supplied path.
	if path.len() > 4_096 || path.contains('\0') || !Path::new(path).is_absolute() {
		return Err(AgentMediaResult::Unavailable);
	}

	let mut options = OpenOptions::new();

	options.read(true);
	#[cfg(unix)]
	options.custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC);

	let file = options.open(path).map_err(|_| AgentMediaResult::Unavailable)?;
	let metadata = file.metadata().map_err(|_| AgentMediaResult::Unavailable)?;

	if !metadata.is_file() {
		return Err(AgentMediaResult::Unsupported);
	}
	if metadata.len() > MAX_AGENT_MEDIA_BYTES as u64 {
		return Err(AgentMediaResult::CapacityExceeded);
	}

	let mut bytes = Vec::new();

	file.take((MAX_AGENT_MEDIA_BYTES + 1) as u64)
		.read_to_end(&mut bytes)
		.map_err(|_| AgentMediaResult::Unavailable)?;

	if bytes.len() > MAX_AGENT_MEDIA_BYTES {
		return Err(AgentMediaResult::CapacityExceeded);
	}

	let mime = sniff(&bytes).ok_or(AgentMediaResult::Unsupported)?;

	Ok((mime.into(), bytes))
}

fn client_error(error: ClientError) -> AgentMediaResult {
	match error {
		ClientError::CapacityExceeded
		| ClientError::FrameTooLarge
		| ClientError::RequestTooLarge
		| ClientError::RequestQueueFull => AgentMediaResult::CapacityExceeded,
		ClientError::Remote(error) if error.code == -32_601 => AgentMediaResult::Unsupported,
		_ => AgentMediaResult::Unavailable,
	}
}

fn decode(mime: &str, data: &str) -> std::result::Result<(String, Vec<u8>), AgentMediaResult> {
	if !matches!(
		mime,
		"image/png"
			| "image/jpeg"
			| "image/webp"
			| "image/gif"
			| "audio/wav"
			| "audio/mpeg"
			| "audio/ogg"
			| "audio/mp4"
			| "audio/webm"
	) {
		return Err(AgentMediaResult::Unsupported);
	}

	Ok((mime.into(), decode_bytes(data)?))
}

fn decode_bytes(data: &str) -> std::result::Result<Vec<u8>, AgentMediaResult> {
	if data.len() > MAX_AGENT_MEDIA_BYTES.div_ceil(3) * 4 {
		return Err(AgentMediaResult::CapacityExceeded);
	}

	let bytes = STANDARD.decode(data).map_err(|_| AgentMediaResult::Unavailable)?;

	if bytes.len() > MAX_AGENT_MEDIA_BYTES {
		return Err(AgentMediaResult::CapacityExceeded);
	}
	if bytes.is_empty() {
		return Err(AgentMediaResult::Unavailable);
	}

	Ok(bytes)
}

fn sniff(bytes: &[u8]) -> Option<&'static str> {
	if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
		Some("image/png")
	} else if bytes.starts_with(b"\xff\xd8\xff") {
		Some("image/jpeg")
	} else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
		Some("image/gif")
	} else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
		Some("image/webp")
	} else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WAVE") {
		Some("audio/wav")
	} else if bytes.starts_with(b"OggS") {
		Some("audio/ogg")
	} else if bytes.starts_with(b"ID3") {
		Some("audio/mpeg")
	} else {
		None
	}
}
async fn load(
	source: &Source,
	request: &AgentMediaRequest,
	directory: Option<String>,
) -> Result<(Attachment, bool), AgentMediaResult> {
	let item = source
		.client
		.thread_read_media_item(
			request.thread_id.as_str(),
			request.turn_id.as_str(),
			request.item_id.as_str(),
			request.index,
		)
		.await
		.map_err(client_error)?
		.ok_or(AgentMediaResult::Unavailable)?;
	let index = request.index as usize;
	let media = locate(&item, index)?;
	let (mime, bytes) = resolve(media, directory.as_deref()).await?;
	let reference = match item["type"].as_str() {
		Some("imageGeneration") => &item["imageRef"],
		Some("userMessage") if item["content"][index]["type"] == "image" =>
			&item["content"][index]["imageRef"],
		_ => &Value::Null,
	};
	let attachment = Attachment::new(
		&source.key,
		source.client.connection_identity(),
		request,
		reference["sourceKey"].as_str(),
		mime,
		bytes,
	);

	Ok((attachment, reference.is_object()))
}

async fn resolve(
	media: Media<'_>,
	directory: Option<&str>,
) -> std::result::Result<(String, Vec<u8>), AgentMediaResult> {
	match media {
		Media::Encoded(mime, data) => decode(mime, data),
		Media::Uri(uri) => {
			let data = uri.strip_prefix("data:").ok_or(AgentMediaResult::Unsupported)?;
			let (header, encoded) = data.split_once(',').ok_or(AgentMediaResult::Unavailable)?;
			let mime = header.strip_suffix(";base64").ok_or(AgentMediaResult::Unsupported)?;

			decode(mime, encoded)
		},
		Media::Local(path) => {
			let original = Path::new(path);

			if original.is_absolute() {
				return local_media(path).await;
			}

			// Relative user input is interpreted by the admitted native process,
			// not by this service or a child thread's configured directory.
			let base = directory
				.map(Path::new)
				.filter(|base| base.is_absolute())
				.ok_or(AgentMediaResult::Unavailable)?;
			let resolved = base.join(original);

			local_media(resolved.to_str().ok_or(AgentMediaResult::Unavailable)?).await
		},
	}
}

async fn local_media(path: &str) -> std::result::Result<(String, Vec<u8>), AgentMediaResult> {
	let path = path.to_owned();

	task::spawn_blocking(move || local_media_sync(&path))
		.await
		.map_err(|_| AgentMediaResult::Unavailable)?
}

#[cfg(test)]
#[path = "media_tests.rs"]
mod tests;
