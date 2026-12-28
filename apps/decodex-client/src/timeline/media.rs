//! Only a native user item can identify a picture. Labels are presentation text.
use std::{collections::VecDeque, rc::Rc, time::Duration};

use decodex_protocol::{
	AgentClient, AgentMediaRequest, AgentMediaResult, AgentTimelineAttachment as Part,
	AgentTimelineAttachmentSource as Source, ClientFailure, ClientProfile, EntityId,
	MAX_AGENT_MEDIA_BYTES,
};
use nsh_core::{
	ResizeMode,
	element::ImageSrc,
	platform::clipboard::{Image, data_uri},
	prelude::{
		AccessibilityRole, Accessible, FontWeight, Interactive, IntoElement, Memo, ParentElement,
		Stored, Styled, View, computed, dynamic, image, provide_context, px, resource, rgb, rgba,
		signal, stored, text, timer, untracked, use_context, view, when,
	},
};

use super::{Body, Client, Item, Key, Kind, Row, caption, control, icon, ink, muted, rail};
use crate::workspace::{Dialog, dialog, tile};

// The service returns the original, even for a thumbnail. Keep short reads for just a few
// visible images. Leave larger transfers to an explicit press.
const AUTO_BYTES: usize = 512 * 1024;
const AUTO_COUNT: usize = 4;
const CACHE_COUNT: usize = 12;

fn readable(part: &Part) -> bool {
	matches!(
		(part.kind.as_str(), part.source),
		("localImage", Source::Local) | ("image", Source::Inline)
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

#[derive(Clone, PartialEq)]
struct Picture {
	profile: ClientProfile,
	account: EntityId,
	request: AgentMediaRequest,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

// The protocol client validates the echoed coordinates, offset, chunk bounds and fingerprint.
// All chunks must also agree on the owning account, media type and original length.
async fn read<F: Future<Output = Result<AgentMediaResult, ClientFailure>>>(
	mut request: AgentMediaRequest,
	account: &EntityId,
	automatic: bool,
	mut query: impl FnMut(AgentMediaRequest) -> F,
) -> Result<String, Problem> {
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
			return Ok(data_uri(image.mime, &data));
		}
		request.offset = data.len() as u32;
		request.fingerprint = Some(fingerprint);
	}
}

type Preview = Result<ImageSrc, Problem>;

#[derive(Clone, Copy)]
struct Gallery {
	visible: Memo<Vec<(Key, u32)>>,
	cache: Stored<VecDeque<(Picture, Preview)>>,
}

pub(super) fn install(rows: Memo<Vec<Rc<Row>>>, viewport: rail::Viewport) {
	provide_context(Gallery {
		visible: computed(move || rows.with(|rows| visible(rows, viewport.visible.get()))),
		cache: stored(VecDeque::new()),
	});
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
			timer(Duration::from_millis(180)).await;
		}
		// Dropping the NSH resource cancels the detached Tokio job, including a queued read.
		let (cancel, cancelled) = tokio::sync::oneshot::channel::<()>();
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

pub(super) fn attachments(client: Client, item: Memo<Rc<Item>>) -> impl IntoElement {
	let gallery = use_context::<Gallery>();
	let parts = computed(move || item.with(|i| i.attachments.clone()));
	dynamic(move || {
		let parts = parts.get();
		if parts.is_empty() {
			return None;
		}
		let user = item.with_untracked(|i| (i.kind == Kind::User).then(|| i.key.clone()));
		let images = parts.iter().filter(|part| readable(part)).count();
		let mut number = 0;
		let mut group = view().min_w_0().gap(px(6.));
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
				let eligible =
					computed(move || gallery.visible.with(|items| items.contains(&coordinate)));
				group = group.child(thumbnail(gallery, picture, eligible, label, images > 1));
			} else {
				let symbol =
					if part.kind == "taskReference" { "navigation-chats" } else { "document" };
				group = group.child(
					view()
						.flex_row()
						.items_center()
						.gap(px(6.))
						.min_w_0()
						.max_w_full()
						.min_h(px(24.))
						.child(icon(symbol, 13., muted))
						.child(caption(part.label).min_w_0()),
				);
			}
		}
		Some(group)
	})
}

fn thumbnail(
	gallery: Gallery,
	picture: Picture,
	eligible: Memo<bool>,
	label: String,
	multiple: bool,
) -> View {
	let open = signal(false);
	let input = picture.clone();
	let thumb = resource(
		move || (eligible.get() && !open.get()).then(|| input.clone()),
		move |picture, _| gallery.load(picture, true),
	);
	let failed = signal(false);
	let title =
		if label == "Image" { "Open image".into() } else { format!("Open image ({label})") };
	let preview = label.clone();
	let button = control(&title)
		.test_id("user-image")
		.role(AccessibilityRole::ImageButton)
		.tooltip(crate::overlay::hint(title))
		.flex_col()
		.min_w_0()
		.max_w_full()
		.w(px(if multiple { 138. } else { 204. }))
		.gap(px(4.))
		.p(px(3.))
		.border(px(1.))
		.border_color(rgba(0x8897ad33))
		.focus_visible(|s| s.border_color(rgb(crate::settings::accent())))
		.on_press(move || open.set(true))
		.child(
			view()
				.w_full()
				.h(px(if multiple { 88. } else { 124. }))
				.justify_center()
				.items_center()
				.child(dynamic(move || {
					if let Some(source) = thumb.get()
						&& !failed.get()
					{
						return image(source)
							.size_full()
							.object_fit(ResizeMode::Contain)
							.rounded(px(5.))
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
					view()
						.gap(px(5.))
						.items_center()
						.child(icon("expand", 16., muted))
						.child(caption(hint))
						.into_element()
				})),
		)
		.child(caption(label).min_w_0().max_w_full().truncate());
	view().min_w_0().max_w_full().child(button).child(when(
		move || open.get(),
		move || {
			let close = move || open.set(false);
			if let Some(source) = untracked(|| thumb.get()) {
				return image_preview(source, preview.clone(), close).into_element();
			}
			let input = picture.clone();
			let full = resource(
				move || Some(input.clone()),
				move |picture, _| gallery.load(picture, false),
			);
			let name = preview.clone();
			let contents = dynamic(move || {
				if let Some(source) = full.get() {
					return photo(source, name.clone());
				}
				if full.loading() {
					return view().child(caption("Opening image…").role(AccessibilityRole::Status));
				}
				let problem = full.error().unwrap_or(Problem::Unavailable);
				let mut area = view()
					.items_center()
					.gap(px(6.))
					.child(caption(problem.note()).role(AccessibilityRole::Alert));
				if problem == Problem::Unavailable {
					area = area.child(crate::settings::action("Try again", move || full.refetch()));
				}
				area
			});
			viewer(preview.clone(), close, contents).into_element()
		},
	))
}

pub(crate) fn image_preview(
	source: ImageSrc,
	label: String,
	close: impl Fn() + Copy + 'static,
) -> impl IntoElement {
	viewer(label.clone(), close, photo(source, label))
}

fn photo(source: ImageSrc, label: String) -> View {
	let failed = signal(false);
	view().size_full().justify_center().items_center().child(dynamic(move || {
		if failed.get() {
			return caption("Could not display the image.")
				.role(AccessibilityRole::Alert)
				.into_element();
		}
		image(source.clone())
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
	let heading = view()
		.flex_row()
		.h(px(40.))
		.px(px(14.))
		.gap(px(8.))
		.items_center()
		.child(
			text(label)
				.flex_1()
				.min_w_0()
				.truncate()
				.font_weight(FontWeight::MEDIUM)
				.text_size(px(13.))
				.text_color(|| rgb(ink())),
		)
		.child(tile("close", "Close image preview", || false, close));
	dialog(
		"Image preview",
		Dialog::Report,
		close,
		view().size_full().child(heading).child(
			view()
				.flex_1()
				.min_h_0()
				.min_w_0()
				.px(px(14.))
				.pb(px(14.))
				.items_center()
				.justify_center()
				.child(content),
		),
	)
}

#[cfg(test)] mod tests;
