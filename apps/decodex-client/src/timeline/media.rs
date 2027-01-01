//! Only a native user item can identify a picture. Labels are presentation text.
use std::{collections::VecDeque, rc::Rc, time::Duration};

use nsh_core::{
	ResizeMode,
	element::ImageSrc,
	platform::{clipboard, clipboard::Image},
	prelude::{
		self, AccessibilityRole, Accessible, FontWeight, Interactive, IntoElement, Memo,
		ParentElement, Stored, Styled, View,
	},
};
use tokio::sync::oneshot;

use crate::{
	overlay, settings,
	timeline::{self, Body, Client, Item, Key, Kind, Row, rail::Viewport},
	workspace::{self, Dialog},
};
use decodex_protocol::{
	AgentClient, AgentMediaRequest, AgentMediaResult, AgentTimelineAttachment,
	AgentTimelineAttachmentSource, ClientFailure, ClientProfile, EntityId, MAX_AGENT_MEDIA_BYTES,
};

type Preview = Result<ImageSrc, Problem>;

// The service returns the original, even for a thumbnail. Keep short reads for just a few
// visible images. Leave larger transfers to an explicit press.
const AUTO_BYTES: usize = 512 * 1_024;
const AUTO_COUNT: usize = 4;
const CACHE_COUNT: usize = 12;

#[derive(Clone, PartialEq)]
struct Picture {
	profile: ClientProfile,
	account: EntityId,
	request: AgentMediaRequest,
}

#[derive(Clone, Copy)]
struct Gallery {
	visible: Memo<Vec<(Key, u32)>>,
	cache: Stored<VecDeque<(Picture, Preview)>>,
}
impl Gallery {
	async fn load(self, picture: Picture, automatic: bool) -> Preview {
		if let Some(value) = self.cache.with(|cache| {
			cache.iter().find(|(key, _)| key == &picture).map(|(_, value)| value.clone())
		}) && (automatic || value.is_ok())
		{
			return value;
		}

		if automatic {
			// A row scrolled past before this timer fires never starts a service read.
			prelude::timer(Duration::from_millis(180)).await;
		}

		// Dropping the NSH resource cancels the detached Tokio job, including a queued read.
		let (cancel, cancelled) = oneshot::channel::<()>();
		let Picture { profile, account, request } = picture.clone();
		let result = crate::background(async move {
			// The native service keeps one deferred transfer per host.
			static READER: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
			tokio::select! {
				_ = cancelled => Err(Problem::Unavailable),
				result = async {
					let _guard = READER.lock().await;
					let client = AgentClient::new(profile);

					read(request, &account, automatic, |request| client.media(request)).await
				} => result,
			}
		})
		.await
		.map_err(|_| Problem::Unavailable)?
		.map(ImageSrc::from);

		drop(cancel);

		// Only small images and on-demand markers survive list recycling, in this reader.
		if automatic && !matches!(result, Err(Problem::Unavailable)) {
			self.cache.with(|cache| {
				cache.push_back((picture, result.clone()));

				if cache.len() > CACHE_COUNT {
					cache.pop_front();
				}
			});
		}

		result
	}
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Problem {
	OnDemand,
	TooLarge,
	Unsupported,
	Unavailable,
}
impl Problem {
	fn note(self) -> &'static str {
		match self {
			Self::OnDemand => "Open image",
			Self::TooLarge => "This image is too large to preview.",
			Self::Unsupported => "This image format cannot be displayed.",
			Self::Unavailable => "Could not load the image.",
		}
	}
}

pub(super) fn install(rows: Memo<Vec<Rc<Row>>>, viewport: Viewport) {
	prelude::provide_context(Gallery {
		visible: prelude::computed(move || rows.with(|rows| visible(rows, viewport.visible.get()))),
		cache: prelude::stored(VecDeque::new()),
	});
}

pub(super) fn attachments(client: Client, item: Memo<Rc<Item>>) -> impl IntoElement {
	let gallery = prelude::use_context::<Gallery>();
	let parts = prelude::computed(move || item.with(|i| i.attachments.clone()));

	prelude::dynamic(move || {
		let parts = parts.get();

		if parts.is_empty() {
			return None;
		}

		let user = item.with_untracked(|i| (i.kind == Kind::User).then(|| i.key.clone()));
		let images = parts.iter().filter(|part| readable(part)).count();
		let mut number = 0;
		let mut group = prelude::view().min_w_0().gap(prelude::px(6.));

		if user.is_some() && images > 0 {
			group = group.flex_row().flex_wrap().items_center();
		}

		for part in parts {
			if let (Some(key), Some(gallery)) = (&user, gallery)
				&& readable(&part)
				&& let Some(work) = client.selected.get()
				&& let Some(request) = request(&work, key, part.index)
				&& let Some(account) = client.timeline_mode.with(|mode| mode.account().cloned())
				&& let Some(profile) = client.profile.get()
			{
				number += 1;

				let label = if images > 1 && part.label == "Image" {
					format!("Image {number}")
				} else {
					part.label
				};
				let picture = Picture { profile, account, request };
				let coordinate = (key.clone(), part.index);
				let eligible = prelude::computed(move || {
					gallery.visible.with(|items| items.contains(&coordinate))
				});

				group = group.child(thumbnail(gallery, picture, eligible, label, images > 1));
			} else {
				let symbol =
					if part.kind == "taskReference" { "navigation-chats" } else { "document" };

				group = group.child(
					prelude::view()
						.flex_row()
						.items_center()
						.gap(prelude::px(6.))
						.min_w_0()
						.max_w_full()
						.min_h(prelude::px(24.))
						.child(crate::icon(symbol, 13., crate::settings::muted))
						.child(timeline::caption(part.label).min_w_0()),
				);
			}
		}

		Some(group)
	})
}

pub(crate) fn image_preview(
	source: ImageSrc,
	label: String,
	close: impl Fn() + Copy + 'static,
) -> impl IntoElement {
	viewer(label.clone(), close, photo(source, label))
}

fn readable(part: &AgentTimelineAttachment) -> bool {
	matches!(
		(part.kind.as_str(), part.source),
		("localImage", AgentTimelineAttachmentSource::Local)
			| ("image", AgentTimelineAttachmentSource::Inline)
	)
}

fn visible(rows: &[Rc<Row>], range: Option<(usize, usize)>) -> Vec<(Key, u32)> {
	let Some((first, last)) = range else { return Vec::new() };

	rows.iter()
		.take(last.saturating_add(1))
		.skip(first)
		.rev()
		.filter_map(|row| match &row.body {
			Body::Message(item) if item.kind == Kind::User => Some(item),
			_ => None,
		})
		.flat_map(|item| {
			item.attachments
				.iter()
				.filter(|part| readable(part))
				.map(|part| (item.key.clone(), part.index))
		})
		.take(AUTO_COUNT)
		.collect()
}

fn request(work: &str, key: &Key, index: u32) -> Option<AgentMediaRequest> {
	let Key::Native(turn, item) = key else { return None };

	if [work, &turn.thread, &turn.turn, item].iter().any(|id| id.is_empty()) {
		return None;
	}

	Some(AgentMediaRequest {
		work_id: EntityId::new(work).ok()?,
		thread_id: EntityId::new(&turn.thread).ok()?,
		turn_id: EntityId::new(&turn.turn).ok()?,
		item_id: EntityId::new(item).ok()?,
		index,
		offset: 0,
		fingerprint: None,
	})
}

fn thumbnail(
	gallery: Gallery,
	picture: Picture,
	eligible: Memo<bool>,
	label: String,
	multiple: bool,
) -> View {
	let open = prelude::signal(false);
	let input = picture.clone();
	let thumb = prelude::resource(
		move || (eligible.get() && !open.get()).then(|| input.clone()),
		move |picture, _| gallery.load(picture, true),
	);
	let failed = prelude::signal(false);
	let title =
		if label == "Image" { "Open image".into() } else { format!("Open image ({label})") };
	let preview = label.clone();
	let button = timeline::control(&title)
		.test_id("user-image")
		.role(AccessibilityRole::ImageButton)
		.tooltip(overlay::hint(title))
		.flex_col()
		.min_w_0()
		.max_w_full()
		.w(prelude::px(if multiple { 138. } else { 204. }))
		.gap(prelude::px(4.))
		.p(prelude::px(3.))
		.border(prelude::px(1.))
		.border_color(prelude::rgba(0x8897ad33))
		.focus_visible(|s| s.border_color(prelude::rgb(settings::accent())))
		.on_press(move || open.set(true))
		.child(
			prelude::view()
				.w_full()
				.h(prelude::px(if multiple { 88. } else { 124. }))
				.justify_center()
				.items_center()
				.child(prelude::dynamic(move || {
					if let Some(source) = thumb.get()
						&& !failed.get()
					{
						return prelude::image(source)
							.size_full()
							.object_fit(ResizeMode::Contain)
							.rounded(prelude::px(5.))
							.on_error(move |_: &str| failed.set(true))
							.into_element();
					}

					let hint =
						if failed.get() || thumb.error().is_some_and(|e| e != Problem::OnDemand) {
							"Preview unavailable"
						} else if thumb.loading() {
							"Loading image…"
						} else {
							"Open image"
						};

					prelude::view()
						.gap(prelude::px(5.))
						.items_center()
						.child(crate::icon("expand", 16., crate::settings::muted))
						.child(timeline::caption(hint))
						.into_element()
				})),
		)
		.child(timeline::caption(label).min_w_0().max_w_full().truncate());

	prelude::view().min_w_0().max_w_full().child(button).child(prelude::when(
		move || open.get(),
		move || {
			let close = move || open.set(false);

			if let Some(source) = prelude::untracked(|| thumb.get()) {
				return image_preview(source, preview.clone(), close).into_element();
			}

			let input = picture.clone();
			let full = prelude::resource(
				move || Some(input.clone()),
				move |picture, _| gallery.load(picture, false),
			);
			let name = preview.clone();
			let contents = prelude::dynamic(move || {
				if let Some(source) = full.get() {
					return photo(source, name.clone());
				}

				if full.loading() {
					return prelude::view().child(
						timeline::caption("Opening image…").role(AccessibilityRole::Status),
					);
				}

				let problem = full.error().unwrap_or(Problem::Unavailable);
				let mut area = prelude::view()
					.items_center()
					.gap(prelude::px(6.))
					.child(timeline::caption(problem.note()).role(AccessibilityRole::Alert));

				if problem == Problem::Unavailable {
					area = area.child(settings::action("Try again", move || full.refetch()));
				}

				area
			});

			viewer(preview.clone(), close, contents).into_element()
		},
	))
}

fn photo(source: ImageSrc, label: String) -> View {
	let failed = prelude::signal(false);

	prelude::view().size_full().justify_center().items_center().child(prelude::dynamic(move || {
		if failed.get() {
			return timeline::caption("Could not display the image.")
				.role(AccessibilityRole::Alert)
				.into_element();
		}

		prelude::image(source.clone())
			.test_id("image-preview-content")
			.size_full()
			.object_fit(ResizeMode::Contain)
			.role(AccessibilityRole::Image)
			.label(label.clone())
			.on_error(move |_: &str| failed.set(true))
			.into_element()
	}))
}

fn viewer(
	label: String,
	close: impl Fn() + Copy + 'static,
	content: impl IntoElement,
) -> impl IntoElement {
	let heading = prelude::view()
		.flex_row()
		.h(prelude::px(40.))
		.px(prelude::px(14.))
		.gap(prelude::px(8.))
		.items_center()
		.child(
			prelude::text(label)
				.flex_1()
				.min_w_0()
				.truncate()
				.font_weight(FontWeight::MEDIUM)
				.text_size(prelude::px(13.))
				.text_color(|| prelude::rgb(settings::ink())),
		)
		.child(workspace::tile("close", "Close image preview", || false, close));

	workspace::dialog(
		"Image preview",
		Dialog::Report,
		close,
		prelude::view().size_full().child(heading).child(
			prelude::view()
				.flex_1()
				.min_h_0()
				.min_w_0()
				.px(prelude::px(14.))
				.pb(prelude::px(14.))
				.items_center()
				.justify_center()
				.child(content),
		),
	)
}

// The protocol client validates the echoed coordinates, offset, chunk bounds and fingerprint.
// All chunks must also agree on the owning account, media type and original length.
async fn read<F>(
	mut request: AgentMediaRequest,
	account: &EntityId,
	automatic: bool,
	mut query: impl FnMut(AgentMediaRequest) -> F,
) -> Result<String, Problem>
where
	F: Future<Output = Result<AgentMediaResult, ClientFailure>>,
{
	let mut data = Vec::new();
	let mut format: Option<(String, u32)> = None;

	loop {
		let result = query(request.clone()).await.map_err(|_| Problem::Unavailable)?;
		let AgentMediaResult::Available {
			account_id,
			mime_type,
			total_bytes,
			bytes,
			fingerprint,
			..
		} = result
		else {
			return Err(match result {
				AgentMediaResult::CapacityExceeded => Problem::TooLarge,
				AgentMediaResult::Unsupported => Problem::Unsupported,
				_ => Problem::Unavailable,
			});
		};

		if &account_id != account
			|| bytes.is_empty()
			|| total_bytes as usize > MAX_AGENT_MEDIA_BYTES
			|| data.len() + bytes.len() > total_bytes as usize
			|| format.as_ref().is_some_and(|(mime, len)| *mime != mime_type || *len != total_bytes)
		{
			return Err(Problem::Unavailable);
		}
		if !matches!(mime_type.as_str(), "image/png" | "image/jpeg" | "image/gif" | "image/webp") {
			return Err(Problem::Unsupported);
		}
		if automatic && total_bytes as usize > AUTO_BYTES {
			return Err(Problem::OnDemand);
		}
		if data.is_empty() {
			data.reserve_exact(total_bytes as usize);

			format = Some((mime_type.clone(), total_bytes));
		}

		data.extend_from_slice(&bytes);

		if data.len() == total_bytes as usize {
			let image = Image::sniff(&data)
				.filter(|image| image.mime == mime_type)
				.ok_or(Problem::Unsupported)?;

			if image.width == 0
				|| image.height == 0
				|| image.width.max(image.height) > 16_384
				|| u64::from(image.width) * u64::from(image.height) > 48_000_000
			{
				return Err(Problem::TooLarge);
			}

			return Ok(clipboard::data_uri(image.mime, &data));
		}

		request.offset = data.len() as u32;
		request.fingerprint = Some(fingerprint);
	}
}

#[cfg(test)] mod tests;
