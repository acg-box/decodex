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
	AgentSnapshotDto, AgentTaskReferenceDto, AgentWorkItemDto, ConversationWorkingDirectory,
	EntityId, WireText,
};
use nsh_core::{
	ImageData, ResizeMode,
	access::file_url_path,
	element::{FluentBuilder as _, input},
	prelude::{
		Accessible as _, AnyElement, FileDropEvent, Input, Interactive as _, IntoElement, KeyEvent,
		ParentElement as _, PasteEvent, SharedString, Signal, Styled as _, SubmitBehavior, Text,
		View, blocking, computed, dynamic, each, image, pixel_ratio, px, resource, rgb, rgba,
		run_on_main_thread, scroll, signal, spawn, text, view, when,
	},
};

use super::{CONTROL, GAP, TEXT_INSET, button, hint, initial_request, ink, muted, palette, row};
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
				Ok(paths) => {
					import(client, paths.into_iter().map(Source::Path));
					super::restore_editor_focus(client);
				},
				Err(error) => client.chat_error(format!("Could not open the file picker. {error}")),
			}
		});
	});
}

pub(super) fn paste(client: Client, event: &PasteEvent) {
	// AppKit inserts ordinary text at the selection, including in a mixed paste.
	if !event.too_large.is_empty() {
		client.chat_error("An image was too large to paste. Attach the file instead.".into());
	}
	let images = event.files.iter().map(|f| Source::Image(f.mime.clone(), f.data.clone().into()));
	import(client, paths(&event.uris).chain(images));
}

pub(super) fn drop_files(client: Client, event: &FileDropEvent) {
	if !event.links.is_empty() {
		client.chat_error("Paste web links into your message to include them.".into());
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
					client.chat_error(FULL.into());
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
					Ok(Err(error)) =>
						client.chat_error(format!("Could not attach the file. {error}")),
					Err(_) => client.chat_error("Could not read the file. Try again.".into()),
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
		client.chat_error(FULL.into());
		return false;
	}
	attachments.update(|items| items.push(file));
	true
}

fn tint() -> u32 {
	if crate::dark() { 0xffffff0a } else { 0x2619300d }
}

const PREVIEW: f32 = 20.;
const LABEL_SIZE: f32 = 11.5;
const MAX_WIDTH: f32 = 220.;
const LEADING: f32 = (CONTROL - PREVIEW) / 2.;
const THREE_ROWS: f32 = 3. * CONTROL + 2. * GAP;
const PHOTO_SIZE: f32 = 52.;

fn remove_button(client: Client, label: &str, remove: impl Fn() + Clone + 'static) -> View {
	let remove = move || {
		if client.pending.get().is_none() {
			remove();
			client.composer.focus();
		}
	};
	button(format!("Remove {label}"))
		.flex_none()
		.w(px(20.))
		.h(px(CONTROL))
		.tooltip(hint(format!("Remove {label}")))
		.on_press(remove.clone())
		.on_key_down(move |event: &KeyEvent| {
			if !event.repeat && event.key.as_str() == "Backspace" {
				remove();
			}
		})
		.child(crate::icon("close", 12., muted))
}

fn chip(
	client: Client,
	label: String,
	detail: String,
	preview: Option<AnyElement>,
	remove: impl Fn() + Clone + 'static,
) -> View {
	view()
		.test_id("draft-attachment")
		.flex_row()
		.items_center()
		.h(px(CONTROL))
		.flex_shrink(1.)
		.min_w(px(0.))
		.max_w(px(MAX_WIDTH))
		.pl(px(if preview.is_some() { LEADING } else { 8. }))
		.children(preview.map(|preview| {
			view()
				.size(px(PREVIEW))
				.mr(px(GAP))
				.items_center()
				.justify_center()
				.flex_none()
				.child(preview)
		}))
		.child(
			view().min_w_0().flex_shrink(1.).tooltip(hint(detail)).child(
				text(label.clone())
					.text_color(|| rgb(muted()))
					.text_size(px(LABEL_SIZE))
					.line_height(px(16.))
					.truncate(),
			),
		)
		.child(remove_button(client, &label, remove))
}

fn photo(client: Client, file: AgentAttachmentDto) -> View {
	let open = signal(None);
	let failed = signal(false);
	let image_path = file.path.as_str().to_owned();
	let local = image_path.clone();
	let label = file.display_name();
	let name = label.clone();
	let generation = client.composer.imports.generation;
	view()
		.test_id("draft-photo")
		.relative()
		.flex_none()
		.w(px(PHOTO_SIZE + 10.))
		.h(px(PHOTO_SIZE + 4.))
		.pl(px(super::TEXT_INSET))
		.pt(px(3.))
		.child(
			button(format!("Preview {label}"))
				.size(px(PHOTO_SIZE))
				.rounded(px(8.))
				.border(px(1.))
				.border_color(|| rgb(muted()).alpha(0.32))
				.focus_visible(|style| style.border_color(rgb(super::accent())))
				.bg(|| rgba(tint()))
				.tooltip(hint(label.clone()))
				.on_press(move || {
					open.set(Some(generation.get()));
				})
				.child(dynamic(move || {
					if failed.get() {
						crate::icon("document", 18., muted)
					} else {
						image(local.clone())
							.size_full()
							.object_fit(ResizeMode::Cover)
							.rounded(px(7.))
							.on_error(move |_: &str| failed.set(true))
							.into_element()
					}
				})),
		)
		.child(
			remove_button(client, &label, move || {
				client.composer.attachments.update(|files| files.retain(|f| f != &file));
			})
			.absolute()
			.top(px(0.))
			.right(px(0.))
			.size(px(20.))
			.rounded_full()
			.bg(|| rgb(palette().canvas)),
		)
		.child(when(
			move || open.get() == Some(generation.get()),
			move || {
				crate::timeline::image_preview(image_path.clone().into(), name.clone(), move || {
					open.set(None);
					client.composer.owner.run(|| super::restore_editor_focus(client));
				})
			},
		))
}

fn file_chip(client: Client, file: AgentAttachmentDto) -> View {
	if file.image {
		return photo(client, file);
	}
	let path = file.path.as_str();
	let preview = if file.skill_name.is_none() {
		// Keep the label width stable while a restored path resolves off the UI thread.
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
	let label = file.display_name();
	let detail = if file.skill_name.is_none()
		&& Path::new(path).file_name().is_some_and(|name| name != label.as_str())
	{
		label.clone()
	} else {
		path.into()
	};
	chip(client, label, detail, preview, move || {
		client.composer.attachments.update(|files| files.retain(|f| f != &file));
	})
}

fn reference_title(reference: &AgentTaskReferenceDto, slot: Option<u32>) -> String {
	crate::sidebar::distinguish(&reference.title.as_str().replace(char::is_control, " "), slot)
}

fn reference_chips(client: Client) -> Vec<(AgentTaskReferenceDto, String)> {
	let references = client.composer.references.get();
	if references.is_empty() {
		return Vec::new();
	}
	let snapshot = client.snapshot.get();
	let slots = snapshot.as_deref().map(crate::sidebar::duplicate_slots).unwrap_or_default();
	references
		.into_iter()
		.map(|reference| {
			let title =
				reference_title(&reference, slots.get(reference.thread_id.as_str()).copied());
			(reference, title)
		})
		.collect()
}

pub(super) fn chips(client: Client) -> impl IntoElement {
	let state = client.composer;
	when(
		move || state.has_attachments_or_references(),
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
					move |file, _| file_chip(client, file.get_untracked()),
				))
				.child(each(
					move || reference_chips(client),
					|(r, title)| {
						(r.work_id.clone(), r.thread_id.clone(), r.title.clone(), title.clone())
					},
					move |item, _| {
						let (reference, title) = item.get_untracked();
						chip(
							client,
							format!("@{title}"),
							format!("Reference to {title}"),
							None,
							move || {
								state.references.update(|refs| refs.retain(|r| r != &reference));
							},
						)
					},
				));
			view()
				.child(
					crate::motion::scroll()
						.w_full()
						.max_h(move || {
							px(if state.attachments.with(|items| items.iter().any(|f| f.image)) {
								2. * (PHOTO_SIZE + GAP) + GAP
							} else {
								THREE_ROWS
							})
						})
						.child(items),
				)
				.child(
					view()
						.test_id("composer-attachment-divider")
						.h(|| px(1. / pixel_ratio().max(1.)))
						.mx(px(TEXT_INSET))
						.my(px(GAP / 2.))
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

fn eligible<'a>(
	snapshot: &'a AgentSnapshotDto,
	selected: Option<&'a str>,
	chosen: &'a [AgentTaskReferenceDto],
) -> impl Iterator<Item = &'a AgentWorkItemDto> {
	// A worker cannot read another chat. A new chat gets its own manager on first send.
	let receiver = selected.is_none_or(|id| snapshot.agents.iter().any(|a| a.id == id));
	snapshot.work_items.iter().filter(move |work| {
		receiver
			&& Some(work.id.as_str()) != selected
			&& !snapshot.archived_work_ids.contains(&work.id)
			&& !snapshot.assistant.temporary_side_chat_ids.contains(&work.id)
			&& work.codex_thread_id.as_deref().is_some_and(|thread| {
				!thread.is_empty()
					&& !chosen.iter().any(|item| {
						item.work_id.as_str() == work.id && item.thread_id.as_str() == thread
					})
			})
	})
}

pub(crate) fn can_reference(client: Client) -> bool {
	if !super::can_add_context(client) {
		return false;
	}
	let Some(snapshot) = client.snapshot.get() else { return false };
	let selected = client.selected.get();
	client.composer.references.with(|chosen| {
		chosen.len() < LIMIT && eligible(&snapshot, selected.as_deref(), chosen).next().is_some()
	})
}

fn candidates(client: Client) -> Vec<(AgentTaskReferenceDto, String)> {
	let Some(snapshot) = client.snapshot.get() else { return Vec::new() };
	let selected = client.selected.get();
	let chosen = client.composer.references.get();
	let mut rows: Vec<_> = eligible(&snapshot, selected.as_deref(), &chosen).collect();
	rows.sort_by_key(|work| std::cmp::Reverse(work.updated_at_micros));
	rows.into_iter()
		.filter_map(|work| {
			let thread = work.codex_thread_id.as_ref()?;
			let title = crate::sidebar::chat_title(&snapshot, work);
			let scope = if snapshot.assistant.agent_id.as_ref() == Some(&work.id) {
				"Assistant"
			} else if snapshot.side_chat_sources.contains_key(&work.id) {
				"Side chat"
			} else {
				let owner = work.parent_goal_id.as_ref().unwrap_or(&work.id);
				snapshot
					.projects
					.iter()
					.find(|p| p.agent_ids.contains(owner))
					.map_or(if work.parent_goal_id.is_some() { "Task" } else { "Chats" }, |p| {
						p.name.as_str()
					})
			};
			let detail = if work.updated_at_micros > 0 {
				format!("{scope} ({})", crate::sidebar::age(work.updated_at_micros))
			} else {
				scope.to_owned()
			};
			Some((
				AgentTaskReferenceDto {
					work_id: EntityId::new(work.id.clone()).ok()?,
					thread_id: WireText::new(thread.clone()).ok()?,
					title: WireText::new(title.chars().take(160).collect::<String>()).ok()?,
				},
				detail,
			))
		})
		.collect()
}

pub(crate) fn references(client: Client, dismiss: impl Fn() + Copy + 'static) -> impl IntoElement {
	// Freeze the choices while the user searches. An incoming reply must not
	// move the target under the pointer or silently change the thread it cites.
	let rows = nsh_core::prelude::untracked(move || candidates(client));
	let generation = client.composer.imports.generation;
	let draft = generation.get_untracked();
	let multiple = rows.len() > 1 && client.composer.references.get_untracked().len() + 1 < LIMIT;
	let height = 98. + rows.len().clamp(1, 7) as f32 * 44.;
	let snapshot = client.snapshot.get_untracked();
	let slots = snapshot.as_deref().map(crate::sidebar::duplicate_slots).unwrap_or_default();
	let choices: Vec<_> = rows
		.iter()
		.map(|(r, detail)| {
			let title = reference_title(r, slots.get(r.thread_id.as_str()).copied());
			nsh_base::CommandItem::new(r.work_id.as_str().to_owned(), title)
				.keywords([detail.clone()])
		})
		.collect();
	let close = move || {
		dismiss();
		client.composer.owner.run(|| super::restore_editor_focus(client));
	};
	let items = move || {
		client.composer.references.with(|chosen| {
			choices
				.iter()
				.map(|item| {
					let checked = chosen.iter().any(|r| r.work_id.as_str() == item.id.as_str());
					item.clone().checked(checked).disabled(!checked && chosen.len() >= LIMIT)
				})
				.collect::<Vec<_>>()
		})
	};
	let list = crate::sidebar::chooser("Search chats to reference", close).items(items).on_select(
		move |id: &SharedString| {
			if generation.get_untracked() == draft
				&& super::can_add_context(client)
				&& let Some((reference, _)) =
					rows.iter().find(|(r, _)| r.work_id.as_str() == id.as_str())
				&& select_reference(client, reference, multiple)
				&& multiple
			{
				return;
			}
			close();
		},
	);
	crate::workspace::dialog(
		"Reference chat",
		crate::workspace::Dialog::Search(computed(move || height)),
		close,
		view().test_id("reference-picker").size_full().p(px(8.)).child(list).child(
			view()
				.flex_row()
				.items_center()
				.gap(px(8.))
				.px(px(10.))
				.pt(px(6.))
				.pb(px(4.))
				.child(
					note("This chat keeps read access to selected chats after you send.")
						.flex_1()
						.min_w_0(),
				)
				.when(multiple, |v| {
					v.child(dynamic(move || {
						let count = client.composer.references.with(Vec::len);
						let title =
							if count == 0 { "Done".to_owned() } else { format!("Done ({count})") };
						crate::settings::primary_action(title.clone(), title, close)
					}))
				}),
		),
	)
}

fn select_reference(client: Client, reference: &AgentTaskReferenceDto, toggle: bool) -> bool {
	if client.pending.get().is_some() {
		return false;
	}
	let Some(snapshot) = client.snapshot.get() else { return false };
	let selected = client.selected.get();
	let items = client.composer.references.get();
	if let Some(index) = items.iter().position(|item| item == reference) {
		if toggle {
			client.composer.references.update(|items| {
				items.remove(index);
			});
		}
		return true;
	}
	if items.len() < LIMIT
		&& eligible(&snapshot, selected.as_deref(), &items).any(|work| {
			work.id == reference.work_id.as_str()
				&& work.codex_thread_id.as_deref() == Some(reference.thread_id.as_str())
		}) {
		client.composer.references.update(|items| items.push(reference.clone()));
		true
	} else {
		client.chat_error("That chat is no longer available. Choose a chat again.".into());
		false
	}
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
	#[test]
	fn adding_multiple_references_never_sends_input_or_duplicates_a_selection() {
		use crate::client::tests::{run, snapshot};
		run(|client| {
			client.snapshot.set(Some(snapshot(&["pier", "bay"]).into()));
			client.draft.set("Compare the two labels.".into());
			let rows = super::candidates(client);
			let (a, b) = (&rows[0].0, &rows[1].0);
			assert!(super::select_reference(client, a, true));
			assert!(super::select_reference(client, b, true));
			assert!(super::select_reference(client, b, false));
			assert_eq!(client.composer.references.get(), [a.clone(), b.clone()]);
			assert!(super::select_reference(client, a, true));
			assert_eq!(client.composer.references.get(), std::slice::from_ref(b));
			assert!(client.pending.get().is_none() && client.chat_alert.get().is_none());
			assert_eq!(client.draft.get(), "Compare the two labels.");
		});
	}

	#[test]
	fn matching_chat_numbers_only_decorate_references_to_their_original_threads() {
		use crate::client::tests::{run, snapshot};
		run(|client| {
			let mut s = snapshot(&["old", "new"]);
			for (id, n) in [("old", 4), ("new", 9)] {
				s.agent_slots.insert(id.into(), n);
				s.conversation_titles.insert(format!("thread-{id}"), "两日游".into());
			}
			client.snapshot.set(Some(s.clone().into()));
			let rows = super::candidates(client);
			let (source, _) =
				rows.iter().find(|(r, _)| r.work_id.as_str() == "old").expect("old chat");
			super::select_reference(client, source, false);
			let (saved, label) = super::reference_chips(client).pop().expect("one chip");
			assert_eq!(label, "A4 两日游");
			assert_eq!(saved.title.as_str(), "两日游");
			assert_eq!(saved.thread_id.as_str(), "thread-old");
			s.work_items[0].codex_thread_id = Some("replacement".into());
			s.conversation_titles.insert("replacement".into(), "两日游".into());
			client.snapshot.set(Some(s.into()));
			assert_eq!(super::reference_chips(client), [(saved, "两日游".into())]);
		});
	}

	#[test]
	fn selecting_an_earlier_chat_keeps_the_draft_and_excludes_invalid_targets() {
		use crate::client::tests::{run, snapshot};
		run(|client| {
			let mut s = snapshot(&["old", "trip", "archived", "unbound", "temporary"]);
			s.archived_work_ids.insert("archived".into());
			s.work_items[1].updated_at_micros = 20;
			s.work_items[3].codex_thread_id = None;
			s.assistant.temporary_side_chat_ids.push("temporary".into());
			s.conversation_titles.insert("thread-trip".into(), "山间路线".into());
			s.projects.push(decodex_protocol::ProjectDto {
				id: "p".into(),
				name: "Travel".into(),
				directory: "/example".into(),
				agent_ids: vec!["trip".into()],
				native_project_id: None,
				lead_agent_id: None,
			});
			client.snapshot.set(Some(s.clone().into()));
			client.draft.set("如果下雨呢？".into());
			let rows = super::candidates(client);
			assert_eq!(rows.len(), 2);
			assert_eq!(rows[0].0.title.as_str(), "山间路线");
			assert!(rows[0].1.starts_with("Travel ("));
			assert_eq!(rows[1].0.title.as_str(), "Untitled chat");
			super::select_reference(client, &rows[0].0, false);
			assert_eq!(client.draft.get(), "如果下雨呢？");
			assert!(client.pending.get().is_none());
			assert_eq!(client.composer.references.get(), [rows[0].0.clone()]);
			assert_eq!(super::candidates(client), rows[1..]);
			s.work_items[0].codex_thread_id = Some("replacement".into());
			client.snapshot.set(Some(s.into()));
			super::select_reference(client, &rows[1].0, false);
			assert_eq!(client.composer.references.get(), [rows[0].0.clone()]);
			assert!(client.chat_alert.get().is_some());
		});
	}

	#[test]
	fn a_return_during_input_method_composition_does_not_send_the_draft() {
		crate::client::tests::run(|client| {
			client.composer.composing.set(true);
			client.draft.set("再看一下".into());
			super::super::submit(client, "再看一下");
			assert!(client.pending.get().is_none());
			assert!(client.chat_alert.get().is_none());
			assert_eq!(client.draft.get(), "再看一下");
		});
	}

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
