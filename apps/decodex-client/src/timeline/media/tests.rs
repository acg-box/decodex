//! Synthetic images and isolated profiles. No reader may resolve a label or a remote URL.
use std::{future, rc::Rc};

use nsh_core::{
	ApproxTextEngine, Core, MountItem,
	element::Root,
	image,
	prelude::{
		self, Component, EventKind, EventPayload, IntoElement, NoEvent, ParentElement as _, Scope,
		Styled as _, view,
	},
};
use tempfile::TempDir;

use crate::timeline::{
	Mode, delivery,
	media::{
		self, AUTO_BYTES, AUTO_COUNT, AgentMediaRequest, AgentMediaResult, AgentTimelineAttachment,
		AgentTimelineAttachmentSource, Body, Client, ClientProfile, EntityId, Gallery, ImageSrc,
		Item, Key, Picture, Problem, ResizeMode, Row,
	},
	pages::tests,
	rail::Viewport,
};
use decodex_core::{DecodexClientConfig, DecodexRoot};
use decodex_protocol::{AGENT_MEDIA_CHUNK_BYTES, AgentTimelineContent};

struct PictureMessage;
impl Component for PictureMessage {
	type Event = NoEvent;
	type Props = ();

	fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
		let home = TempDir::new_in("/private/tmp").expect("temporary home");
		let root = DecodexRoot::from_home(home.path()).expect("isolated client");

		DecodexClientConfig::load_or_initialize_local(&root.paths()).expect("profile");

		let profile = ClientProfile::load(root.as_path(), None).expect("read profile");

		prelude::cleanup(move || drop(home));

		let account = EntityId::new("amber").expect("account");
		let client = Client::new();

		client.selected.set(Some("holiday".into()));
		client.profile.set(Some(profile.clone()));
		client.timeline_mode.set(Mode::Timeline(account.clone()));

		let message = Rc::new(item(
			"earlier",
			vec![
				part(1, "file", AgentTimelineAttachmentSource::Reference, "Itinerary.pdf"),
				part(3, "localImage", AgentTimelineAttachmentSource::Local, "map.png"),
				part(4, "taskReference", AgentTimelineAttachmentSource::Reference, "@Planning"),
			],
		));
		let picture = Picture {
			profile,
			account,
			request: media::request("holiday", &message.key, 3).expect("location"),
		};
		let row = Rc::new(Row {
			key: message.key.clone(),
			body: Body::Message(message.clone()),
			compact: false,
		});
		let viewport = Viewport::new();

		viewport.visible.set(Some((0, 0)));

		media::install(prelude::computed(move || vec![row.clone()]), viewport);

		let gallery = prelude::use_context::<Gallery>().expect("conversation gallery");

		gallery
			.cache
			.with(|cache| cache.push_back((picture, Ok(ImageSrc::rgba(2, 1, vec![255; 8])))));

		view().size_full().child(
			view().self_end().max_w(prelude::relative(0.78)).child(
				delivery::surface(view().self_end().min_w_0())
					.child(media::attachments(client, prelude::computed(move || message.clone()))),
			),
		)
	}
}

fn part(
	index: u32,
	kind: &str,
	source: AgentTimelineAttachmentSource,
	label: &str,
) -> AgentTimelineAttachment {
	AgentTimelineAttachment { index, kind: kind.into(), label: label.into(), source }
}

fn item(thread: &str, parts: Vec<AgentTimelineAttachment>) -> Item {
	let mut content = tests::message("walk", "map", "userMessage", "");
	let AgentTimelineContent::Item { attachments, .. } = &mut content else { unreachable!() };

	*attachments = parts;

	Item::native(thread, &content).expect("user message")
}

#[test]
fn only_visible_user_images_can_start_automatic_reads_at_their_native_indices() {
	let user = item(
		"earlier",
		vec![
			part(1, "image", AgentTimelineAttachmentSource::Remote, "https://example.org/private"),
			part(3, "localImage", AgentTimelineAttachmentSource::Local, "/private/walk.png"),
			part(5, "image", AgentTimelineAttachmentSource::Stored, "Stored image"),
			part(8, "image", AgentTimelineAttachmentSource::Inline, "Image"),
			part(9, "localAudio", AgentTimelineAttachmentSource::Local, "Recording"),
		],
	);

	assert_eq!(user.attachments[0].label, "Image");
	assert_eq!(user.attachments[1].label, "Image");
	assert_eq!(user.attachments.iter().filter(|a| media::readable(a)).count(), 2);

	let first = media::request("holiday", &user.key, 3).expect("native binding");

	assert_eq!(first.thread_id.as_str(), "earlier");
	assert_eq!(first.turn_id.as_str(), "walk");
	assert_eq!(first.item_id.as_str(), "map");
	assert_eq!(first.index, 3);
	assert!(media::request("holiday", &Key::Local(7), 3).is_none());

	let many = item(
		"later",
		(0..16).map(|i| part(i, "image", AgentTimelineAttachmentSource::Inline, "Image")).collect(),
	);
	let row = |item: Item| {
		Rc::new(Row { key: item.key.clone(), body: Body::Message(Rc::new(item)), compact: false })
	};
	let rows = vec![row(user), row(many)];

	assert!(media::visible(&rows, None).is_empty());
	assert_eq!(
		media::visible(&rows, Some((0, 0))),
		[(rows[0].key.clone(), 3), (rows[0].key.clone(), 8)]
	);

	let candidates = media::visible(&rows, Some((0, 2)));

	assert_eq!(candidates.len(), AUTO_COUNT);
	assert!(candidates.iter().all(|(key, _)| *key == rows[1].key));
}

fn chunk(
	request: AgentMediaRequest,
	account: &str,
	bytes: &[u8],
	total: usize,
) -> AgentMediaResult {
	AgentMediaResult::Available {
		request: Box::new(request),
		account_id: EntityId::new(account).expect("account"),
		fingerprint: EntityId::new("a".repeat(64)).expect("digest"),
		mime_type: "image/png".into(),
		total_bytes: total as u32,
		bytes: bytes.to_vec(),
	}
}

#[test]
fn a_thumbnail_opens_an_uncropped_preview_and_cancel_closes_it_even_after_decode_failure() {
	let mut core = Core::new(ApproxTextEngine, prelude::size(prelude::px(520.), prelude::px(420.)));

	core.mount_root(&Root::new::<PictureMessage>(|| ()));

	let first = core.commit().expect("timeline");
	let button = first
		.items
		.iter()
		.find_map(|entry| match entry {
			MountItem::ViewProps { id, props }
				if props.accessibility.label.as_deref() == Some("Open image (map.png)") =>
				Some(*id),
			_ => None,
		})
		.expect("image button");

	core.run_component_tasks();

	let _ = core.commit();
	let bounds = core.measure(button).expect("thumbnail").frame.size;

	assert!(bounds.width.0 >= 160. && bounds.height.0 >= 120., "{bounds:?}");
	assert!(core.component_event(button, EventKind::Press, &EventPayload::None));

	let opened = core.commit().expect("image viewer");
	let modal = opened
		.items
		.iter()
		.find_map(|entry| match entry {
			MountItem::ModalConfig { id, config } if config.close_on_escape => Some(*id),
			_ => None,
		})
		.expect("Escape closes the image");
	let image = opened
		.items
		.iter()
		.find_map(|entry| match entry {
			MountItem::Image {
				id, resize_mode: ResizeMode::Contain, source: Some(source), ..
			} if source.data.as_ref().is_some_and(|d| d.rgba().is_some()) => Some(*id),
			_ => None,
		})
		.expect("full picture");

	assert!(core.measure(image).expect("picture frame").frame.size.width > bounds.width);

	let error = EventPayload::Error { message: "/private/path/to/map.png".into() };

	assert!(core.component_event(image, EventKind::Error, &error));

	let failed = core.commit().expect("failure fallback");

	assert!(failed.items.iter().any(
		|m| matches!(m, MountItem::Text { text, .. } if text.text == "Could not display the image.")
	));
	assert!(
		!failed
			.items
			.iter()
			.any(|m| matches!(m, MountItem::Text { text, .. } if text.text.contains("/private")))
	);
	assert!(core.component_event(modal, EventKind::RequestClose, &EventPayload::None));

	let _ = core.commit();

	assert!(core.measure(modal).is_none());
	assert!(core.measure(button).is_some());
}

#[tokio::test]
async fn large_originals_require_a_press_and_each_chunk_must_stay_with_its_account() {
	let owner = EntityId::new("amber").expect("owner");
	let start = media::request("holiday", &item("now", vec![]).key, 7).expect("item");
	let mut png = image::rgba_png(2, 1, &[0xff; 8]);

	png.resize(AUTO_BYTES + 1, 0);

	for (automatic, changed) in [(true, false), (false, true), (false, false)] {
		let mut reads = 0;
		let result = media::read(start.clone(), &owner, automatic, |query| {
			let offset = reads * AGENT_MEDIA_CHUNK_BYTES;

			assert_eq!(query.offset as usize, offset);
			assert_eq!(
				query.fingerprint.as_ref().map(EntityId::as_str),
				(offset != 0).then(|| "a".repeat(64)).as_deref()
			);

			let account = if changed && offset != 0 { "blue" } else { "amber" };

			reads += 1;

			let range = offset..(offset + AGENT_MEDIA_CHUNK_BYTES).min(png.len());

			future::ready(Ok(chunk(query, account, &png[range], png.len())))
		})
		.await;

		if automatic {
			assert_eq!(result, Err(Problem::OnDemand));
			assert_eq!(reads, 1);
		} else if changed {
			assert_eq!(result, Err(Problem::Unavailable));
			assert_eq!(reads, 2);
		} else {
			let uri = result.expect("complete image");
			let (mime, bytes) = image::decode_data_uri(&uri).expect("raster data URI");

			assert_eq!(mime, "image/png");
			assert_eq!(bytes.len(), png.len());
			assert!(bytes == png);
		}
	}
}

#[tokio::test]
async fn a_declared_png_must_be_a_bounded_raster_image() {
	let owner = EntityId::new("amber").expect("owner");
	let start = media::request("holiday", &item("now", vec![]).key, 7).expect("item");
	let mut huge = image::rgba_png(2, 1, &[0xff; 8]);

	huge[16..20].copy_from_slice(&u32::MAX.to_be_bytes());

	for (bytes, problem) in
		[(b"<svg/>".as_slice(), Problem::Unsupported), (&huge, Problem::TooLarge)]
	{
		let result = media::read(start.clone(), &owner, false, |q| {
			future::ready(Ok(chunk(q, "amber", bytes, bytes.len())))
		})
		.await;

		assert_eq!(result, Err(problem));
	}
}
