//! Local files, native skills and conversation references belong to the current draft.
use std::{
	env,
	fs::{self, DirBuilder, OpenOptions},
	io::{self, Write},
	os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _},
	path::{Path, PathBuf},
};

use decodex_protocol::{
	AgentAttachmentDto, AgentClient, AgentSkillsPage, AgentSkillsResult, AgentSkillsTarget,
	AgentTaskReferenceDto, ConversationWorkingDirectory, EntityId, WireText,
};
use nsh_core::{
	ImageData,
	access::file_url_path,
	element::input,
	prelude::{
		Accessible as _, AnyElement, Bounds, FileDropEvent, Input, Interactive as _, IntoElement,
		KeyEvent, Memo, ParentElement as _, PasteEvent, Points, Signal, Styled as _,
		SubmitBehavior, Text, View, blocking, cleanup, computed, dynamic, each, font_scale, image,
		measure_text, px, resource, rgb, rgba, run_on_main_thread, scroll, signal, spawn, text,
		view, when,
	},
};

use super::{
	CONTROL, GAP, TEXT_BOTTOM, TEXT_INSET, TEXT_TOP, button, hint, initial_request, ink, muted,
	palette, row,
};
use crate::Client;

const LIMIT: usize = 16;
const FULL: &str = "Attach at most 16 files, folders or skills.";

/// The file dialog and disk operations outlive the menu. Ignore late results after navigation.
#[derive(Clone, Copy)]
pub(super) struct Imports {
	generation: Signal<u64>,
	active: Signal<usize>,
}

impl Imports {
	pub(super) fn new() -> Self {
		Self { generation: signal(0), active: signal(0) }
	}

	pub(super) fn reset(self) {
		self.generation.update(|n| *n += 1);
		self.active.set(0);
	}

	pub(super) fn busy(self) -> bool {
		self.active.get() > 0
	}
}

// NSH 0.11 selects either files or folders. A single message can include both.
async fn pick_attachments() -> Result<Vec<PathBuf>, &'static str> {
	use std::cell::Cell;

	use objc2::MainThreadMarker;
	use objc2_app_kit::{NSModalResponse, NSModalResponseCancel, NSModalResponseOK, NSOpenPanel};
	use objc2_foundation::NSString;

	let (reply, selection) = tokio::sync::oneshot::channel();
	run_on_main_thread(move || -> Result<(), &'static str> {
		let mtm = MainThreadMarker::new().ok_or("The main thread is unavailable.")?;
		// The closing attachment menu can still own the key window.
		let window = nsh_platform_macos::presenting_view(mtm)
			.and_then(|view| view.window())
			.ok_or("No active window.")?;
		let panel = NSOpenPanel::openPanel(mtm);
		panel.setCanChooseFiles(true);
		panel.setCanChooseDirectories(true);
		panel.setCanCreateDirectories(true);
		panel.setAllowsMultipleSelection(true);
		panel.setPrompt(Some(&NSString::from_str("Add to message")));
		let chosen = panel.clone();
		let reply = Cell::new(Some(reply));
		let done = block2::RcBlock::new(move |response: NSModalResponse| {
			let Some(reply) = reply.take() else { return };
			let result = if response == NSModalResponseOK {
				Ok(chosen.URLs().iter().filter_map(|url| url.to_file_path()).collect())
			} else if response == NSModalResponseCancel {
				Ok(Vec::new())
			} else {
				Err("macOS could not display the panel.")
			};
			let _ = reply.send(result);
		});
		panel.beginSheetModalForWindow_completionHandler(&window, &done);
		Ok(())
	})
	.await
	.map_err(|_| "The main thread is unavailable.")??;
	selection.await.map_err(|_| "The panel closed unexpectedly.")?
}

pub(super) fn pick(client: Client) {
	let generation = client.composer.imports.generation.get();
	client.composer.menu.set(None);
	client.composer.owner.run(|| {
		spawn(async move {
			let result = pick_attachments().await;
			if client.composer.imports.generation.get() != generation {
				return;
			}
			match result {
				Ok(paths) => import(client, paths.into_iter().map(Source::Path)),
				Err(error) => client.error(format!("Could not open the file picker. {error}")),
			}
		});
	});
}

pub(super) fn paste(client: Client, event: &PasteEvent) {
	// AppKit inserts ordinary text at the selection, including in a mixed paste.
	if !event.too_large.is_empty() {
		client.error("An image was too large to paste. Attach the file instead.".into());
	}
	let images = event.files.iter().map(|f| Source::Image(f.mime.clone(), f.data.clone().into()));
	import(client, paths(&event.uris).chain(images));
}

pub(super) fn drop_files(client: Client, event: &FileDropEvent) {
	if !event.links.is_empty() {
		client.error("Paste web links into your message to include them.".into());
	}
	// A drag from another app can promise a file with no durable local URL.
	let files = event.files.iter().map(|f| Source::Promised(f.name.clone(), f.data.clone()));
	import(client, paths(&event.uris).chain(files));
}

fn paths(uris: &[String]) -> impl Iterator<Item = Source> {
	uris.iter().filter_map(|uri| file_url_path(uri).map(Source::Path))
}

enum Source {
	Path(PathBuf),
	Image(String, ImageData),
	Promised(String, ImageData),
}

fn import(client: Client, sources: impl Iterator<Item = Source>) {
	if client.pending.get().is_some() {
		return;
	}
	let files: Vec<_> = sources.take(LIMIT + 1).collect();
	if files.is_empty() {
		return;
	}
	let imports = client.composer.imports;
	let generation = imports.generation.get();
	imports.active.update(|n| *n += 1);
	client.composer.owner.run(|| {
		spawn(async move {
			for file in files {
				if imports.generation.get() != generation {
					return;
				}
				if client.composer.attachments.with(|a| a.len() >= LIMIT) {
					client.error(FULL.into());
					break;
				}
				let result = blocking(move || prepare(file)).await;
				if imports.generation.get() != generation {
					return;
				}
				match result {
					Ok(Ok(mut ready)) =>
						if add(client, ready.attachment.clone()) {
							ready.temporary = None;
						},
					Ok(Err(error)) => client.error(format!("Could not attach the file. {error}")),
					Err(_) => client.error("Could not read the file. Try again.".into()),
				}
			}
			imports.active.update(|n| *n -= 1);
		});
	});
}

// Only discard a new image that never reached the draft. A sent path may still be in use.
struct Prepared {
	attachment: AgentAttachmentDto,
	temporary: Option<PathBuf>,
}
impl Drop for Prepared {
	fn drop(&mut self) {
		if let Some(path) = &self.temporary {
			let _ = fs::remove_file(path);
		}
	}
}

fn prepare(file: Source) -> io::Result<Prepared> {
	let folder = || {
		env::var_os("HOME")
			.map(|home| PathBuf::from(home).join(".decodex/attachments"))
			.ok_or_else(|| io::Error::other("Home directory unavailable."))
	};
	match file {
		Source::Path(path) => Ok(Prepared { attachment: attachment(&path)?, temporary: None }),
		Source::Image(mime, bytes) => save_image(&folder()?, &mime, bytes.bytes()),
		Source::Promised(name, bytes) => save_copy(&folder()?, &name, bytes.bytes()),
	}
}

fn save_image(dir: &Path, mime: &str, bytes: &[u8]) -> io::Result<Prepared> {
	let ext = match mime {
		"image/png" => "png",
		"image/jpeg" => "jpg",
		"image/webp" => "webp",
		"image/gif" => "gif",
		_ => return Err(io::Error::other("Choose a PNG, JPEG, WebP or GIF image.")),
	};
	save_copy(dir, &format!("image.{ext}"), bytes)
}

fn save_copy(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<Prepared> {
	if Path::new(name).file_name().and_then(|n| n.to_str()) != Some(name) {
		return Err(io::Error::other("The file name is invalid."));
	}
	let id = crate::request_id();
	DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
	let path = dir.join(format!("{id}-{name}"));
	let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path)?;
	let saved = file.write_all(bytes).and_then(|()| attachment(&path)).inspect_err(|_| {
		let _ = fs::remove_file(&path);
	})?;
	Ok(Prepared { attachment: saved, temporary: Some(path) })
}

fn attachment(path: &Path) -> io::Result<AgentAttachmentDto> {
	let path = path.canonicalize()?;
	let kind = path.metadata()?;
	if !kind.is_file() && !kind.is_dir() {
		return Err(io::Error::other("Choose a file or folder."));
	}
	let image = kind.is_file()
		&& path.extension().and_then(|v| v.to_str()).is_some_and(|ext| {
			["png", "jpg", "jpeg", "webp", "gif"].iter().any(|v| ext.eq_ignore_ascii_case(v))
		});
	let path = path
		.to_str()
		.and_then(|p| ConversationWorkingDirectory::new(p).ok())
		.ok_or_else(|| io::Error::other("The path is invalid or too long."))?;
	Ok(AgentAttachmentDto { path, image, skill_name: None })
}

fn add(client: Client, file: AgentAttachmentDto) -> bool {
	let attachments = client.composer.attachments;
	if client.pending.get().is_some() {
		return false;
	}
	if attachments.with(|items| items.contains(&file)) {
		return true;
	}
	if attachments.with(|items| items.len() >= LIMIT) {
		client.error(FULL.into());
		return false;
	}
	attachments.update(|items| items.push(file));
	true
}

fn tint() -> u32 {
	if crate::dark() { 0xffffff0a } else { 0x2619300d }
}

const CHIP_HEIGHT: f32 = CONTROL;
const PREVIEW: f32 = 20.;
const LABEL_SIZE: f32 = 11.5;
const MAX_WIDTH: f32 = 220.;
const REMOVE: f32 = 12.;
const LEADING: f32 = (CHIP_HEIGHT - PREVIEW) / 2.;
const TRAILING: f32 = 6.;
const THREE_ROWS: f32 = 3. * CHIP_HEIGHT + 2. * GAP;

// Let NSH allocate the model, usage and send controls first. Only a single
// complete file name can use the remaining space. Never displace those controls.
#[derive(Clone, Copy)]
pub(super) struct Placement {
	space: Signal<f32>,
	inline: Memo<Option<AgentAttachmentDto>>,
}

impl Placement {
	pub(super) fn new(client: Client) -> Self {
		let state = client.composer;
		let space = signal(0.);
		let candidate = computed(move || {
			state.attachments.with(|files| {
				let [file] = files.as_slice() else { return None };
				if file.skill_name.is_some() || state.references.with(|refs| !refs.is_empty()) {
					return None;
				}
				let font =
					format!("{}px {}", LABEL_SIZE * font_scale(), crate::settings::font_family());
				let title = measure_text(&font, &file_label(file)).0.ceil();
				let width = LEADING + PREVIEW + 2. * GAP + title + REMOVE + TRAILING;
				(width <= MAX_WIDTH).then(|| (file.clone(), width))
			})
		});
		let inline = computed(move || {
			let (file, width) = candidate.get()?;
			(space.get() >= width + 3. * GAP && !super::voice::active(client)).then_some(file)
		});
		Self { space, inline }
	}

	pub(super) fn toolbar(self, client: Client) -> View {
		cleanup(move || self.space.set(0.));
		view()
			.flex_1()
			.min_w_0()
			.h(px(CONTROL))
			.items_end()
			.overflow_hidden()
			.on_layout(move |bounds: &Bounds<Points>| self.space.set(bounds.size.width.0))
			.child(dynamic(move || {
				self.inline.get().map(|file| file_chip(client, file, true).mr(px(GAP)))
			}))
	}
}

fn chip(
	label: String,
	detail: String,
	preview: Option<AnyElement>,
	inline: bool,
	remove: impl Fn() + Clone + 'static,
) -> View {
	button(format!("Remove {label}"))
		.gap(px(GAP))
		.h(px(CHIP_HEIGHT))
		.flex_shrink(1.)
		.min_w(px(0.))
		.max_w(px(MAX_WIDTH))
		.pl(px(if preview.is_some() { LEADING } else { 8. }))
		.pr(px(TRAILING))
		.bg(move || rgba(if inline { (palette().blue << 8) | 0x24 } else { 0 }))
		.tooltip(hint(detail))
		.on_press(remove.clone())
		.on_key_down(move |event: &KeyEvent| {
			if !event.repeat && event.key.as_str() == "Backspace" {
				remove();
			}
		})
		.children(preview.map(|preview| {
			view().size(px(PREVIEW)).items_center().justify_center().flex_none().child(preview)
		}))
		.child(
			text(label)
				.text_color(move || rgb(if inline { ink() } else { muted() }))
				.text_size(px(LABEL_SIZE))
				.line_height(px(16.))
				.flex_shrink(1.)
				.min_w(px(0.))
				.truncate(),
		)
		.child(view().flex_none().child(crate::icon("close", REMOVE, muted)))
}

fn file_label(file: &AgentAttachmentDto) -> String {
	file.skill_name.as_ref().map_or_else(
		|| {
			Path::new(file.path.as_str())
				.file_name()
				.unwrap_or_default()
				.to_string_lossy()
				.into_owned()
		},
		|name| format!("Skill ({})", name.as_str()),
	)
}

fn file_chip(client: Client, file: AgentAttachmentDto, inline: bool) -> View {
	let path = file.path.as_str();
	let preview = if file.image {
		Some(image(path.to_owned()).size(px(PREVIEW)).rounded(px(4.)).into_element())
	} else if file.skill_name.is_none() {
		// A restored draft carries the path, but not its kind. Resolve it once
		// per mounted path off the UI thread without changing the chip width.
		let path = PathBuf::from(path);
		let folder = resource(
			move || Some(path.clone()),
			|path, _| async move { blocking(move || path.is_dir()).await },
		);
		Some(
			dynamic(move || {
				if folder.get() == Some(true) {
					crate::icon("navigation-folder", 17., || palette().blue)
				} else {
					crate::icon("document", 17., muted)
				}
			})
			.into_element(),
		)
	} else {
		None
	};
	chip(file_label(&file), path.into(), preview, inline, move || {
		if client.pending.get().is_none() {
			client.composer.attachments.update(|files| files.retain(|f| f != &file));
		}
	})
}

pub(super) fn chips(client: Client, placement: Placement) -> impl IntoElement {
	let state = client.composer;
	when(
		move || placement.inline.with(Option::is_none) && state.has_attachments_or_references(),
		move || {
			let items = view()
				.w_full()
				.flex_row()
				.flex_wrap()
				.items_center()
				.gap(px(GAP))
				.child(each(
					state.attachments,
					|file| (file.path.as_str().to_owned(), file.image, file.skill_name.clone()),
					move |file, _| file_chip(client, file.get_untracked(), false),
				))
				.child(each(
					state.references,
					|r| (r.work_id.clone(), r.thread_id.clone(), r.title.clone()),
					move |item, _| {
						let reference = item.get_untracked();
						let label = format!("@{}", reference.title.as_str());
						chip(label, reference.work_id.as_str().into(), None, false, move || {
							if client.pending.get().is_none() {
								state.references.update(|refs| refs.retain(|r| r != &reference));
							}
						})
					},
				));
			view().child(scroll().w_full().max_h(px(THREE_ROWS)).child(items)).child(
				view()
					.h(px(0.5))
					.mx(px(TEXT_INSET))
					.mt(px(TEXT_BOTTOM - TEXT_TOP))
					.mb(px(TEXT_BOTTOM))
					.bg(|| rgb(muted()).alpha(0.2)),
			)
		},
	)
}

fn note(label: impl Into<String>) -> Text {
	text(label.into()).text_size(px(11.)).line_height(px(16.)).text_color(|| rgb(muted()))
}

fn search(label: &'static str, query: Signal<String>) -> Input {
	input()
		.label(label)
		.placeholder(label)
		.auto_focus(true)
		.auto_correct(false)
		.value(query)
		.on_change(move |value: &str| query.set(value.to_owned()))
		.h(px(32.))
		.px(px(8.))
		.rounded(px(6.))
		.bg(rgba(tint()))
		.text_size(px(12.5))
		.text_color(|| rgb(ink()))
}

fn option(
	title: String,
	description: Option<String>,
	detail: String,
	select: impl Fn() + 'static,
) -> View {
	button(title.clone())
		.flex_col()
		.items_stretch()
		.accessibility_description(detail.clone())
		.px(px(8.))
		.py(px(5.))
		.rounded(px(6.))
		.on_press(select)
		.child(text(title).text_size(px(12.)).text_color(|| rgb(ink())).truncate())
		.children(description.map(|value| note(value).number_of_lines(3)))
		.child(note(detail))
}

pub(super) fn references(client: Client) -> impl IntoElement {
	let query = signal(String::new());
	view()
		.gap(px(8.))
		.child(search("Search conversations", query))
		.child(note("Sending shares the selected conversation’s history with this chat."))
		.child(dynamic(move || {
			let filter = query.get().trim().to_lowercase();
			let snapshot = client.snapshot.get();
			let mut options = Vec::new();
			if let Some(snapshot) = snapshot {
				for work in &snapshot.work_items {
					let Some(thread) = work.codex_thread_id.as_ref() else { continue };
					let title = snapshot
						.conversation_titles
						.get(thread)
						.filter(|title| !title.trim().is_empty())
						.unwrap_or(&work.title);
					let title = if title.trim().is_empty() { &work.id } else { title };
					if !title.to_lowercase().contains(&filter)
						&& !work.id.to_lowercase().contains(&filter)
					{
						continue;
					}
					let (Ok(work_id), Ok(thread_id), Ok(title)) = (
						EntityId::new(work.id.clone()),
						WireText::new(thread.clone()),
						WireText::new(title.chars().take(160).collect::<String>()),
					) else {
						continue;
					};
					let reference = AgentTaskReferenceDto { work_id, thread_id, title };
					options.push(option(
						reference.title.as_str().into(),
						None,
						work.id.clone(),
						move || {
							select_reference(client, &reference);
						},
					));
					if options.len() == 50 {
						break;
					}
				}
			}
			if options.is_empty() {
				return note("No matching conversations.").into_element();
			}
			scroll().max_h(px(280.)).child(view().children(options)).into_element()
		}))
}

fn select_reference(client: Client, reference: &AgentTaskReferenceDto) {
	if client.pending.get().is_some() {
		return;
	}
	let mut items = client.composer.references.get();
	if !items.iter().any(|r| r.work_id == reference.work_id && r.thread_id == reference.thread_id) {
		if items.len() >= LIMIT {
			client.error("Select at most 16 conversations.".into());
			return;
		}
		items.push(reference.clone());
		client.composer.references.set(items);
	}
	client.composer.menu.set(None);
}

#[derive(Clone, PartialEq)]
struct SkillSource {
	target: AgentSkillsTarget,
	thread: Option<String>,
	runtime: Option<EntityId>,
}

fn skill_source(client: Client) -> Option<SkillSource> {
	let snapshot = client.snapshot.get()?;
	let (target, thread) = if let Some(id) = client.selected.get() {
		let work = snapshot.work_items.iter().find(|work| work.id == id)?;
		(
			AgentSkillsTarget::Existing { work_id: EntityId::new(id).ok()? },
			work.codex_thread_id.clone(),
		)
	} else {
		(AgentSkillsTarget::New { request: initial_request(client)? }, None)
	};
	Some(SkillSource { target, thread, runtime: snapshot.runtime_source.clone() })
}

pub(super) fn skills(client: Client) -> impl IntoElement {
	let query = signal(String::new());
	let source = computed(move || skill_source(client));
	let results = resource(
		move || source.get(),
		move |source, _| async move {
			let profile = client.profile.get().ok_or("Skills are unavailable.")?;
			let filter =
				WireText::new(query.get_untracked()).map_err(|_| "Shorten your skill search.")?;
			let response = crate::background(async move {
				AgentClient::new(profile).skills(source.target, filter).await
			})
			.await;
			match response {
				Ok(Ok(AgentSkillsResult::Available { page, .. })) => Ok(page),
				_ => Err("Skills are unavailable. Choose Find skills to retry."),
			}
		},
	);
	view()
		.gap(px(8.))
		.child(
			search("Search skills", query)
				.submit_behavior(SubmitBehavior::Submit)
				.on_submit(move |_: &str| results.refetch()),
		)
		.child(row("Find skills", false, move || results.refetch()))
		.child(dynamic(move || {
			let Some(source) = source.get() else {
				return note("Select a conversation or project to find skills.").into_element();
			};
			if results.loading() {
				return note("Reading available skills…").into_element();
			}
			if let Some(error) = results.error() {
				return note(error).into_element();
			}
			match results.get() {
				Some(page) => skill_options(client, source, page),
				None => note("Skills are unavailable.").into_element(),
			}
		}))
}

fn skill_options(client: Client, source: SkillSource, page: AgentSkillsPage) -> AnyElement {
	let mut list = view().gap(px(2.));
	if page.skills.is_empty() {
		list = list.child(note("No matching enabled skills."));
	}
	for skill in page.skills {
		let source = source.clone();
		let file = AgentAttachmentDto {
			path: skill.path,
			image: false,
			skill_name: Some(skill.name.clone()),
		};
		list = list.child(option(
			skill.name.as_str().into(),
			Some(skill.description.as_str().into()),
			file.path.as_str().into(),
			move || {
				if skill_source(client).as_ref() == Some(&source) && add(client, file.clone()) {
					client.composer.menu.set(None);
				}
			},
		));
	}
	if page.truncated {
		list = list.child(note("More skills match. Refine your search."));
	}
	if page.errors > 0 {
		list = list.child(note(format!("Codex reported skill errors ({}).", page.errors)));
	}
	scroll().max_h(px(280.)).child(list).into_element()
}

#[cfg(test)]
mod tests {
	use std::{
		fs, io,
		os::unix::fs::{PermissionsExt as _, symlink},
		path::Path,
	};

	use nsh_core::element::Runtime;

	use super::{Imports, Source, attachment, paths, prepare, save_copy, save_image};

	#[test]
	fn a_new_draft_rejects_an_earlier_import_without_waiting_for_it() {
		let runtime = Runtime::default();
		let _entered = runtime.enter();
		let imports = Imports::new();
		let original = imports.generation.get();
		imports.active.set(2);
		assert!(imports.busy());
		imports.reset();
		assert!(!imports.busy());
		assert_ne!(imports.generation.get(), original);
	}

	#[test]
	fn dropped_paths_decode_file_urls_and_only_files_become_images() -> io::Result<()> {
		let mut input =
			paths(&["file:///tmp/Annual%20report.JPEG".into(), "https://example.com".into()])
				.collect::<Vec<_>>();
		assert!(
			matches!(input.pop(), Some(Source::Path(path)) if path == Path::new("/tmp/Annual report.JPEG"))
		);
		assert!(input.is_empty());
		let root = tempfile::tempdir()?;
		let folder = root.path().join("Charts.png");
		fs::create_dir(&folder)?;
		assert!(!attachment(&folder)?.image);
		let file = folder.join("Quarterly revenue.JPEG");
		fs::write(&file, b"fixture")?;
		let alias = root.path().join("report");
		symlink(&file, &alias)?;
		let item = prepare(Source::Path(alias))?;
		assert_eq!(item.attachment, attachment(&file)?);
		assert!(item.attachment.image);
		drop(item);
		assert!(file.exists());
		Ok(())
	}

	#[test]
	fn a_cancelled_paste_removes_only_its_private_copy() -> io::Result<()> {
		let root = tempfile::tempdir()?;
		let directory = root.path().join("attachments");
		let copy = save_image(&directory, "image/png", b"fixture")?;
		let path = copy.attachment.path.as_str().to_owned();
		assert_eq!(fs::read(&path)?, b"fixture");
		assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o077, 0);
		assert_eq!(fs::metadata(&directory)?.permissions().mode() & 0o077, 0);
		drop(copy);
		assert!(!Path::new(&path).exists());
		assert!(save_image(&directory, "text/html", b"").is_err());
		assert!(save_copy(&directory, "../report.pdf", b"fixture").is_err());
		let report = save_copy(&directory, "report.pdf", b"fixture")?;
		assert!(!report.attachment.image);
		assert!(report.attachment.path.as_str().ends_with("report.pdf"));
		Ok(())
	}
}
