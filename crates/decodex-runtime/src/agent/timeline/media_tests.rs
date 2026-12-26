#[cfg(unix)] use std::ffi::CString;
use std::{
	fs, future,
	sync::atomic::{AtomicUsize, Ordering},
	time::Duration,
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::Value;
use tempfile::NamedTempFile;
use tokio::{
	io::{self, AsyncBufReadExt as _, AsyncWriteExt as _, BufReader, DuplexStream},
	time,
};

use crate::{
	agent::{
		image_generation,
		timeline::{
			attachments,
			media::{self, Attachment, Media, TRANSFER_LIFETIME, Transfers},
		},
	},
	agent_usage_estimate::{Source, SourceKey},
};
use decodex_codex::app_server_client::AppServerClient;
use decodex_core::{AccountId, ProcessGenerationId};
use decodex_protocol::{
	AGENT_MEDIA_CHUNK_BYTES, AgentMediaRequest, AgentMediaResult, AgentTimelineAttachmentSource,
	EntityId, MAX_AGENT_MEDIA_BYTES,
};

type MediaReply = (Value, Option<(Value, Value)>);

fn key() -> SourceKey {
	SourceKey {
		history_revision: 0,
		generation: ProcessGenerationId::new("10000000-0000-4000-8000-000000000001").unwrap(),
		account: AccountId::new("30000000-0000-4000-8000-000000000003").unwrap(),
		revision: 1,
		thread: "thread".into(),
		work: "work".into(),
	}
}

fn request() -> AgentMediaRequest {
	AgentMediaRequest {
		work_id: EntityId::new("work").unwrap(),
		thread_id: EntityId::new("thread").unwrap(),
		turn_id: EntityId::new("turn").unwrap(),
		item_id: EntityId::new("item").unwrap(),
		index: 1,
		offset: 0,
		fingerprint: None,
	}
}

#[test]
fn continuation_rejects_changed_bytes_binding_and_out_of_range_offsets() {
	let bytes = vec![255; AGENT_MEDIA_CHUNK_BYTES + 17];
	let mut request = request();
	let source = Some("upload:0");
	let chunk = |key: &SourceKey,
	             request: &AgentMediaRequest,
	             source: Option<&str>,
	             mime: String,
	             bytes: Vec<u8>| {
		Attachment::new(key, "connection", request, source, mime, bytes).chunk(key, request)
	};
	let first = chunk(&key(), &request, source, "image/png".into(), bytes.clone());

	assert!(serde_json::to_vec(&first).unwrap().len() < 256 * 1_024);

	let AgentMediaResult::Available { fingerprint, bytes: first_bytes, total_bytes, .. } = first
	else {
		panic!("available")
	};

	assert_eq!(first_bytes.len(), AGENT_MEDIA_CHUNK_BYTES);
	assert_eq!(total_bytes as usize, bytes.len());

	request.offset = AGENT_MEDIA_CHUNK_BYTES as u32;
	request.fingerprint = Some(fingerprint);

	assert!(
		matches!(chunk(&key(), &request, source, "image/png".into(), bytes.clone()), AgentMediaResult::Available { bytes, .. } if bytes == vec![255;17])
	);
	assert_eq!(
		chunk(&key(), &request, source, "image/jpeg".into(), bytes.clone()),
		AgentMediaResult::Unavailable
	);
	assert_eq!(
		chunk(&key(), &request, Some("replacement:0"), "image/png".into(), bytes.clone()),
		AgentMediaResult::Unavailable
	);
	assert_eq!(
		Attachment::new(&key(), "reconnected", &request, source, "image/png".into(), bytes.clone())
			.chunk(&key(), &request),
		AgentMediaResult::Unavailable
	);

	let mut changed = bytes.clone();

	changed[0] = 0;

	assert_eq!(
		chunk(&key(), &request, source, "image/png".into(), changed),
		AgentMediaResult::Unavailable
	);

	let mut other = key();

	other.revision += 1;

	assert_eq!(
		chunk(&other, &request, source, "image/png".into(), bytes.clone()),
		AgentMediaResult::Unavailable
	);

	request.offset = total_bytes;

	assert_eq!(
		chunk(&key(), &request, source, "image/png".into(), bytes),
		AgentMediaResult::Unavailable
	);
}

#[test]
fn exact_item_indices_and_supported_payloads_are_required() {
	let item = serde_json::json!({"id":"item","type":"userMessage","content":[{"type":"text","text":"literal"},{"type":"image","url":"data:image/png;base64,AQID"}]});

	assert!(matches!(media::locate(&item, 1), Ok(Media::Uri("data:image/png;base64,AQID"))));
	assert!(matches!(media::locate(&item, 0), Err(AgentMediaResult::Unsupported)));
	assert!(matches!(media::locate(&item, 2), Err(AgentMediaResult::Unavailable)));
	assert_eq!(media::decode("image/svg+xml", "AQID"), Err(AgentMediaResult::Unsupported));
	assert_eq!(media::decode("image/png", "INVALID"), Err(AgentMediaResult::Unavailable));
	assert_eq!(media::decode("image/png", ""), Err(AgentMediaResult::Unavailable));
	assert_eq!(
		media::decode("image/png", &"A".repeat(MAX_AGENT_MEDIA_BYTES.div_ceil(3) * 4 + 4)),
		Err(AgentMediaResult::CapacityExceeded)
	);
	assert_eq!(media::sniff(b"<html>not an image</html>"), None);

	for (item, index) in [
		(
			serde_json::json!({"type":"dynamicToolCall","contentItems":[{"type":"inputAudio","audioUrl":"data:audio/wav;base64,AQID"}]}),
			0,
		),
		(
			serde_json::json!({"type":"mcpToolCall","result":{"content":[{"type":"image","mimeType":"image/png","data":"AQID"}]}}),
			0,
		),
		(serde_json::json!({"type":"imageGeneration","savedPath":null,"result":"AQID"}), 0),
	] {
		assert!(media::locate(&item, index).is_ok());
	}
}

#[test]
fn standalone_tool_media_uses_native_indices_without_exposing_encrypted_parts() {
	let item = serde_json::json!({"type":"functionCallOutput","output":[
		{"type":"input_text","text":"Description"},
		{"type":"input_image","image_url":"data:image/png;base64,AQID"},
		{"type":"input_audio","audio_url":"data:audio/wav;base64,AQID"},
		{"type":"encrypted_content","encrypted_content":"opaque"}
	]});

	assert!(matches!(media::locate(&item, 1), Ok(Media::Uri("data:image/png;base64,AQID"))));
	assert!(matches!(media::locate(&item, 2), Ok(Media::Uri("data:audio/wav;base64,AQID"))));

	for index in [0, 3] {
		assert!(matches!(media::locate(&item, index), Err(AgentMediaResult::Unsupported)));
	}

	assert!(matches!(media::locate(&item, 4), Err(AgentMediaResult::Unavailable)));
}

#[test]
fn executor_image_path_cannot_read_a_same_named_host_file() {
	let directory = tempfile::tempdir().unwrap();
	let path = directory.path().join("remote-image.png");

	fs::write(&path, b"\x89PNG\r\n\x1a\nlocal-private-content").unwrap();

	let item = serde_json::json!({"id":"image","type":"imageView","path":path});

	assert!(matches!(media::locate(&item, 0), Err(AgentMediaResult::Unsupported)));

	let (descriptors, _) = attachments::project(&item);

	assert_eq!(descriptors[0].source, decodex_protocol::AgentTimelineAttachmentSource::Unknown);
	assert!(!serde_json::to_string(&descriptors).unwrap().contains(path.to_str().unwrap()));
}

#[test]
fn generated_file_reference_preserves_attachment_without_using_stale_inline_bytes() {
	for result in [None, Some(""), Some("AQID")] {
		let mut item = serde_json::json!({
			"type":"imageGeneration", "fileId":"stored-image-private", "savedPath":null
		});

		if let Some(result) = result {
			item["result"] = serde_json::json!(result);
		}

		let (parts, omitted) = attachments::project(&item);

		assert!(!omitted);
		assert_eq!(parts.len(), 1);
		assert_eq!(parts[0].source, decodex_protocol::AgentTimelineAttachmentSource::Stored);
		assert_eq!(parts[0].label, "Generated image");
		assert!(!serde_json::to_string(&parts).unwrap().contains("stored-image-private"));
		assert!(matches!(media::locate(&item, 0), Err(AgentMediaResult::Unsupported)));
	}
}

fn user_image(part: Value) -> Value {
	serde_json::json!({"id":"item","type":"userMessage","content":[{"type":"text","text":"image"},part]})
}

fn deferred_image(index: u32, bytes: &[u8]) -> MediaReply {
	let mut params =
		serde_json::json!({"threadId":"thread","turnId":"turn","itemId":"item","index":index});
	let encoded = STANDARD.encode(bytes);
	let (item, image) = if index == 0 {
		(
			serde_json::json!({"type":"imageGeneration","id":"item","imageRef":{"turnId":"turn","itemId":"item","index":0}}),
			serde_json::json!({"result":encoded}),
		)
	} else {
		params["sourceKey"] = "upload:0".into();

		(
			user_image(
				serde_json::json!({"type":"image","imageRef":{"turnId":"turn","itemId":"item","index":1,"sourceKey":"upload:0"}}),
			),
			serde_json::json!({"url":format!("data:image/png;base64,{encoded}")}),
		)
	};

	(item, Some((params, image)))
}

async fn server(remote: DuplexStream, item: Value, image: Option<(Value, Value)>) {
	serve_reads(remote, [(item, image)]).await;
}

async fn serve_reads(remote: DuplexStream, reads: impl IntoIterator<Item = MediaReply>) {
	let (reader, mut writer) = io::split(remote);
	let mut lines = BufReader::new(reader).lines();

	for (item, image) in reads {
		let mut replies = vec![(
			"thread/items/read",
			serde_json::json!({"threadId":"thread","turnId":"turn","itemIds":["item"],"deferImages":true,
				"deferOutput":{"commandExecution":true,"mcpToolCall":true}}),
			serde_json::json!({"data":[{"turnId":"turn","item":item}]}),
		)];

		if let Some((params, result)) = image {
			replies.push(("thread/images/read", params, result));
		}

		for (method, params, result) in replies {
			let request: Value =
				serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();

			assert_eq!(request["method"], method);
			assert_eq!(request["params"], params);

			writer
				.write_all(
					format!("{}\n", serde_json::json!({"id":request["id"],"result":result}))
						.as_bytes(),
				)
				.await
				.unwrap();
		}
	}

	assert!(lines.next_line().await.expect("end of requests").is_none());
}

async fn read_item(item: Value, index: u32, image: Option<(Value, Value)>) -> AgentMediaResult {
	let (local, remote) = io::duplex(65_536);
	let (reader, writer) = io::split(local);
	let (client, _events) = AppServerClient::from_io(reader, writer);
	let server = tokio::spawn(server(remote, item, image));
	let result = Transfers::default()
		.read(
			|| future::ready(Some(Source { key: key(), client: client.clone() })),
			|_| None,
			&AgentMediaRequest { index, ..request() },
		)
		.await;

	client.close();
	server.await.expect("native attachment requests");

	result
}

#[tokio::test]
async fn deferred_image_chunks_use_one_native_read_and_release_on_completion() {
	for index in [0, 1] {
		let (local, remote) = io::duplex(65_536);
		let (reader, writer) = io::split(local);
		let (client, _events) = AppServerClient::from_io(reader, writer);
		let expected: Vec<_> =
			(0..32 * AGENT_MEDIA_CHUNK_BYTES + 17).map(|n| (n % 251) as u8).collect();
		let server = tokio::spawn(serve_reads(remote, [deferred_image(index, &expected)]));
		let source = || future::ready(Some(Source { key: key(), client: client.clone() }));
		let transfers = Transfers::default();
		let mut request = AgentMediaRequest { index, ..request() };
		let mut received = Vec::new();
		let expected_id = Attachment::new(
			&key(),
			client.connection_identity(),
			&request,
			(index == 1).then_some("upload:0"),
			"image/png".into(),
			expected.clone(),
		)
		.fingerprint;

		for _ in 0..expected.len().div_ceil(AGENT_MEDIA_CHUNK_BYTES) {
			let AgentMediaResult::Available { fingerprint, bytes, total_bytes, .. } =
				transfers.clone().read(source, |_| None, &request).await
			else {
				panic!("missing image chunk at {}", request.offset);
			};

			assert_eq!(total_bytes as usize, expected.len());
			assert_eq!(fingerprint, expected_id);

			received.extend(bytes);

			request.fingerprint = Some(fingerprint);
			request.offset = received.len() as u32;
		}

		assert_eq!(received, expected);
		assert!(transfers.0.lock().await.is_none());

		client.close();
		server.await.expect("one item read and one image read");
	}
}

#[tokio::test(start_paused = true)]
async fn deferred_continuation_checks_coordinates_source_and_fingerprint_then_expires() {
	let (local, remote) = io::duplex(65_536);
	let (reader, writer) = io::split(local);
	let (client, _events) = AppServerClient::from_io(reader, writer);
	let (local, _peer) = io::duplex(1_024);
	let (reader, writer) = io::split(local);
	let (other, _events2) = AppServerClient::from_io(reader, writer);
	let server = tokio::spawn(serve_reads(
		remote,
		[deferred_image(1, &vec![42; 2 * AGENT_MEDIA_CHUNK_BYTES + 17])],
	));
	let source = || future::ready(Some(Source { key: key(), client: client.clone() }));
	let transfers = Transfers::default();
	let mut request = request();
	let AgentMediaResult::Available { fingerprint, .. } =
		transfers.read(source, |_| None, &request).await
	else {
		panic!("missing first image chunk");
	};

	request.offset = AGENT_MEDIA_CHUNK_BYTES as u32;
	request.fingerprint = Some(fingerprint);

	for change in [
		"work",
		"thread",
		"turn",
		"item",
		"index",
		"missing",
		"fingerprint",
		"account",
		"generation",
		"revision",
		"history",
		"connection",
		"late connection",
		"late revision",
	] {
		let mut next = request.clone();
		let mut owner = key();
		let other_id = EntityId::new("other").unwrap();

		match change {
			"work" => {
				next.work_id = other_id;
				owner.work = "other".into();
			},
			"thread" => {
				next.thread_id = other_id;
				owner.thread = "other".into();
			},
			"turn" => next.turn_id = other_id,
			"item" => next.item_id = other_id,
			"index" => next.index = 2,
			"missing" => next.fingerprint = None,
			"fingerprint" => next.fingerprint = Some(EntityId::new("0".repeat(64)).unwrap()),
			"account" =>
				owner.account = AccountId::new("40000000-0000-4000-8000-000000000004").unwrap(),
			"generation" =>
				owner.generation =
					ProcessGenerationId::new("20000000-0000-4000-8000-000000000002").unwrap(),
			"revision" => owner.revision += 1,
			"history" => owner.history_revision += 1,
			_ => {},
		}

		let calls = AtomicUsize::new(0);
		let changed = || {
			let later = calls.fetch_add(1, Ordering::SeqCst) > 0;
			let client = if change == "connection" || (later && change == "late connection") {
				other.clone()
			} else {
				client.clone()
			};
			let mut key = owner.clone();

			if later && change == "late revision" {
				key.revision += 1;
			}

			future::ready(Some(Source { key, client }))
		};

		assert_eq!(
			transfers.read(changed, |_| None, &next).await,
			AgentMediaResult::Unavailable,
			"{change}"
		);
	}

	assert!(transfers.0.lock().await.is_some());

	time::sleep(TRANSFER_LIFETIME + Duration::from_secs(1)).await;

	assert!(transfers.0.lock().await.is_none());

	client.close();
	server.await.expect("rejected continuations cannot reread the image");
}

#[tokio::test(start_paused = true)]
async fn interleaved_and_expired_image_transfers_resume_with_exact_native_reads() {
	let (local, remote) = io::duplex(65_536);
	let (reader, writer) = io::split(local);
	let (client, _events) = AppServerClient::from_io(reader, writer);
	let source = || future::ready(Some(Source { key: key(), client: client.clone() }));
	let transfers = Transfers::default();
	let first = deferred_image(0, &vec![11; AGENT_MEDIA_CHUNK_BYTES + 17]);
	let second = deferred_image(1, &vec![22; AGENT_MEDIA_CHUNK_BYTES + 17]);
	// The first image is evicted, then the second image expires.
	let server = tokio::spawn(serve_reads(remote, [first.clone(), second.clone(), first, second]));
	let mut a = AgentMediaRequest { index: 0, ..request() };
	let mut b = request();

	for request in [&mut a, &mut b] {
		let AgentMediaResult::Available { fingerprint, bytes, .. } =
			transfers.read(source, |_| None, request).await
		else {
			panic!("missing image start");
		};

		request.offset = bytes.len() as u32;
		request.fingerprint = Some(fingerprint);
	}
	for (request, byte) in [(&a, 11), (&b, 22)] {
		if request.index == 1 {
			time::advance(TRANSFER_LIFETIME).await;
		}

		let AgentMediaResult::Available { fingerprint, bytes, .. } =
			transfers.read(source, |_| None, request).await
		else {
			panic!("missing image continuation");
		};

		assert_eq!(Some(&fingerprint), request.fingerprint.as_ref());
		assert_eq!(bytes, vec![byte; 17]);
	}

	client.close();
	server.await.expect("each missing image gets one exact read");
}

#[tokio::test]
async fn local_continuation_reopens_the_file_and_rejects_replaced_content() {
	let file = NamedTempFile::new().unwrap();
	let mut data = b"\x89PNG\r\n\x1a\n".to_vec();

	data.resize(AGENT_MEDIA_CHUNK_BYTES + 1, 42);

	fs::write(file.path(), &data).unwrap();

	let item = user_image(serde_json::json!({"type":"localImage","path":file.path()}));
	let (local, remote) = io::duplex(65_536);
	let (reader, writer) = io::split(local);
	let (client, _events) = AppServerClient::from_io(reader, writer);
	let server = tokio::spawn(serve_reads(remote, [(item.clone(), None), (item, None)]));
	let transfers = Transfers::default();
	let source = || future::ready(Some(Source { key: key(), client: client.clone() }));
	let mut request = request();
	let AgentMediaResult::Available { fingerprint, .. } =
		transfers.read(source, |_| None, &request).await
	else {
		panic!("missing local image");
	};

	assert!(transfers.0.lock().await.is_none());

	request.offset = AGENT_MEDIA_CHUNK_BYTES as u32;
	request.fingerprint = Some(fingerprint);
	data[10] += 1;

	fs::write(file.path(), data).unwrap();

	assert_eq!(
		Transfers::default().read(source, |_| None, &request).await,
		AgentMediaResult::Unavailable
	);

	client.close();
	server.await.expect("reopen the exact local file");
}

#[tokio::test]
async fn deferred_image_fetches_only_the_selected_content_slot_with_its_native_key() {
	let item = serde_json::json!({"id":"item","type":"userMessage","content":[
		{"type":"text","text":"Compare the two recipes."},
		{"type":"image","fileId":"private-id"},
		{"type":"image","imageRef":{"turnId":"turn","itemId":"item","index":2,
			"sourceKey":"private-upload:1","width":200,"height":100}},
		{"type":"image","imageRef":{"turnId":"turn","itemId":"item","index":3,
			"sourceKey":"private-upload:2"}}
	]});
	let (parts, omitted) = attachments::project(&item);

	assert!(!omitted);
	assert_eq!(parts[1].index, 2);
	assert_eq!(parts[1].source, AgentTimelineAttachmentSource::Inline);
	assert!(!serde_json::to_string(&parts).expect("public descriptors").contains("private"));

	let params = serde_json::json!({"threadId":"thread","turnId":"turn","itemId":"item",
		"index":2,"sourceKey":"private-upload:1"});
	let image = serde_json::json!({"url":"data:image/jpeg;base64,AQID"});
	let result = read_item(item, 2, Some((params, image))).await;

	assert!(matches!(&result, AgentMediaResult::Available { request, mime_type, bytes, .. }
		if request.index == 2 && mime_type == "image/jpeg" && bytes == &[1, 2, 3]));
	assert!(!serde_json::to_string(&result).expect("public chunk").contains("private"));
}

#[tokio::test]
async fn deferred_generated_image_accepts_native_bytes_and_image_data_urls() {
	let item = serde_json::json!({"type":"imageGeneration","id":"item","status":"completed",
		"imageRef":{"turnId":"turn","itemId":"item","index":0,"sourceKey":null}});
	let (parts, omitted) = attachments::project(&item);

	assert!(!omitted);
	assert_eq!(parts[0].source, AgentTimelineAttachmentSource::Inline);
	assert!(image_generation::inline_only(&item));

	for (data, mime) in [("AQID", "image/png"), ("data:image/webp;base64,AQID", "image/webp")] {
		let params =
			serde_json::json!({"threadId":"thread","turnId":"turn","itemId":"item","index":0});
		let image = serde_json::json!({"result":data});
		let result = read_item(item.clone(), 0, Some((params, image))).await;

		assert!(matches!(result,AgentMediaResult::Available { mime_type, bytes, .. }
			if mime_type == mime && bytes == [1,2,3]));
	}
}

#[tokio::test]
async fn invalid_deferred_images_never_redirect_the_read_or_fall_back_to_other_bytes() {
	let reference = serde_json::json!({"turnId":"turn","itemId":"item","index":1});

	for (field, invalid) in [
		("threadId", serde_json::json!("other")),
		("turnId", serde_json::json!("other")),
		("itemId", serde_json::json!("other")),
		("index", serde_json::json!(0)),
		("sourceKey", serde_json::json!(false)),
	] {
		let mut part = serde_json::json!({"type":"image","imageRef":reference});

		part["imageRef"][field] = invalid;

		assert_eq!(read_item(user_image(part), 1, None).await, AgentMediaResult::Unavailable);
	}

	let item = user_image(serde_json::json!({"type":"image","imageRef":reference}));

	for (field, value) in [("fileId", "stored"), ("url", "data:image/png;base64,AQID")] {
		let mut ambiguous = item.clone();

		ambiguous["content"][1][field] = value.into();

		assert_eq!(read_item(ambiguous, 1, None).await, AgentMediaResult::Unavailable);
	}
	for image in [
		serde_json::json!({"result":"AQID"}),
		serde_json::json!({"url":"data:audio/wav;base64,AQID"}),
		serde_json::json!({"url":"https://example.invalid/private"}),
		serde_json::json!({"url":"data:image/png;base64,AQID","result":"AQID"}),
	] {
		let params =
			serde_json::json!({"threadId":"thread","turnId":"turn","itemId":"item","index":1});

		assert_eq!(
			read_item(item.clone(), 1, Some((params, image))).await,
			AgentMediaResult::Unavailable
		);
	}
}

#[tokio::test]
async fn native_reads_use_exact_item_and_discard_bytes_after_source_changes() {
	let directory = tempfile::tempdir().unwrap();
	let path = directory.path().join("photo.png");

	fs::write(&path, b"\x89PNG\r\n\x1a\nfixture").unwrap();

	for change in
		["none", "revision", "history", "account", "process", "thread", "connection", "closed"]
	{
		for local in ["inline", "absolute", "relative", "deferred"] {
			let (io, remote) = io::duplex(65_536);
			let (reader, writer) = io::split(io);
			let (client, _events) = AppServerClient::from_io(reader, writer);
			let (replacement, _peer) = io::duplex(1_024);
			let (reader, writer) = io::split(replacement);
			let (replacement, _replacement_events) = AppServerClient::from_io(reader, writer);
			let part = match local {
				"absolute" => serde_json::json!({"type":"localImage","path":path}),
				"relative" => serde_json::json!({"type":"localImage","path":"photo.png"}),
				"deferred" =>
					serde_json::json!({"type":"image","imageRef":{"turnId":"turn","itemId":"item","index":1}}),
				_ => serde_json::json!({"type":"image","url":"data:image/png;base64,AQID"}),
			};
			let image = (local == "deferred").then(|| {
				(
					serde_json::json!({"threadId":"thread","turnId":"turn","itemId":"item","index":1}),
					serde_json::json!({"url":"data:image/png;base64,AQID"}),
				)
			});
			let server = tokio::spawn(server(remote, user_image(part), image));
			let calls = AtomicUsize::new(0);
			let result = Transfers::default()
				.read(
					|| {
						let later = calls.fetch_add(1, Ordering::SeqCst) > 0;
						let client = if later && change == "connection" {
							replacement.clone()
						} else {
							client.clone()
						};

						async move {
							let mut key = key();

							if later {
								match change {
									"revision" => key.revision += 1,
									"history" => key.history_revision += 1,
									"account" =>
										key.account =
											AccountId::new("40000000-0000-4000-8000-000000000004")
												.unwrap(),
									"process" =>
										key.generation = ProcessGenerationId::new(
											"20000000-0000-4000-8000-000000000002",
										)
										.unwrap(),
									"thread" => key.thread = "other".into(),
									"closed" => return None,
									_ => {},
								}
							}

							Some(Source { key, client })
						}
					},
					|source| {
						assert_eq!(source, &key());

						Some(directory.path().to_str().unwrap().into())
					},
					&request(),
				)
				.await;

			client.close();
			server.await.unwrap();

			if change == "none" {
				assert!(
					matches!(result,AgentMediaResult::Available { mime_type, bytes, .. } if mime_type == "image/png" && !bytes.is_empty())
				);
			} else {
				assert_eq!(result, AgentMediaResult::Unavailable, "{change}");
			}
		}
	}
}

#[tokio::test]
async fn oversized_local_attachment_does_not_send_file_bytes_through_native_transport() {
	let file = NamedTempFile::new().unwrap();

	file.as_file().set_len((MAX_AGENT_MEDIA_BYTES + 1) as u64).unwrap();

	let (io, remote) = io::duplex(65_536);
	let (reader, writer) = io::split(io);
	let (client, _events) = AppServerClient::from_io(reader, writer);
	let path = file.path().to_str().unwrap().to_owned();
	// Keep the same native connection after the exact read.
	let server = tokio::spawn(async move {
		let (reader, mut writer) = io::split(remote);
		let mut lines = BufReader::new(reader).lines();

		for (method, result) in [
			(
				"thread/items/read",
				serde_json::json!({"data":[{"turnId":"turn","item":{"id":"item","type":"userMessage","content":[{"type":"text","text":"image"},{"type":"localImage","path":path}]}}],"nextCursor":null}),
			),
			("thread/read", serde_json::json!({"thread":{"id":"peer","historyMode":"paginated"}})),
		] {
			let request: Value =
				serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();

			assert_eq!(request["method"], method);

			writer
				.write_all(
					format!("{}\n", serde_json::json!({"id":request["id"],"result":result}))
						.as_bytes(),
				)
				.await
				.unwrap();
		}
	});
	let result = Transfers::default()
		.read(
			|| future::ready(Some(Source { key: key(), client: client.clone() })),
			|_| None,
			&request(),
		)
		.await;

	assert_eq!(result, AgentMediaResult::CapacityExceeded);

	let peer = client.thread_read(serde_json::json!({"threadId":"peer"})).await.unwrap();

	assert_eq!(peer["thread"]["id"], "peer");

	server.await.unwrap();
}

#[tokio::test]
async fn local_reads_reject_relative_paths_and_non_files() {
	assert_eq!(media::local_media("relative.png").await, Err(AgentMediaResult::Unavailable));

	let directory = tempfile::tempdir().unwrap();

	assert_eq!(
		media::local_media(directory.path().to_str().unwrap()).await,
		Err(AgentMediaResult::Unsupported)
	);

	#[cfg(unix)]
	{
		let path = directory.path().join("pipe");
		let native = CString::new(path.as_os_str().as_encoded_bytes()).unwrap();

		// Fixture-only FIFO demonstrates that opening an attachment cannot block waiting for a
		// writer.
		assert_eq!(unsafe { libc::mkfifo(native.as_ptr(), 0o600) }, 0);
		assert_eq!(
			time::timeout(Duration::from_secs(1), media::local_media(path.to_str().unwrap()))
				.await
				.unwrap(),
			Err(AgentMediaResult::Unsupported)
		);
	}
}

#[tokio::test]
async fn generated_image_uses_native_bytes_even_when_saved_path_exists() {
	let directory = tempfile::tempdir().unwrap();
	let path = directory.path().join("generated.png");

	fs::write(&path, b"\x89PNG\r\n\x1a\nwrong-host-image").unwrap();

	let expected = b"\x89PNG\r\n\x1a\nnative-image";
	let mut item = serde_json::json!({"type":"imageGeneration","savedPath":path,"result":STANDARD.encode(expected)});

	assert_eq!(
		media::resolve(media::locate(&item, 0).unwrap(), None).await,
		Ok(("image/png".into(), expected.to_vec()))
	);

	fs::remove_file(&path).unwrap();

	assert_eq!(
		media::resolve(media::locate(&item, 0).unwrap(), None).await,
		Ok(("image/png".into(), expected.to_vec()))
	);

	item["result"] = serde_json::json!("");

	assert!(matches!(media::locate(&item, 0), Err(AgentMediaResult::Unsupported)));
}

#[tokio::test]
async fn relative_media_requires_an_absolute_admitted_process_directory() {
	let directory = tempfile::tempdir().unwrap();
	let expected = b"\x89PNG\r\n\x1a\nrelative-native-image";

	fs::write(directory.path().join("photo.png"), expected).unwrap();

	for base in [None, Some("relative-base")] {
		assert_eq!(
			media::resolve(Media::Local("photo.png"), base).await,
			Err(AgentMediaResult::Unavailable)
		);
	}

	assert_eq!(
		media::resolve(Media::Local("photo.png"), directory.path().to_str()).await,
		Ok(("image/png".into(), expected.to_vec()))
	);
}
