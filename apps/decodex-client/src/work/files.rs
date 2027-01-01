//! Resolve a displayed reference only after the user chooses to open that exact path.
use std::{
	fs::File,
	io::Read as _,
	os::unix::fs::OpenOptionsExt as _,
	path::{Component, Path, PathBuf},
};

use libc::{O_NOFOLLOW, O_NONBLOCK};
use nsh_core::{
	element::ComponentBuilder,
	prelude::{
		self, AccessibilityRole, AccessibilityState, Accessible as _, Element as _,
		FluentBuilder as _, FontWeight, Interactive as _, ParentElement as _, Signal, Styled as _,
		View,
	},
};
use sha2::{Digest as _, Sha256};

use crate::{
	Client, motion, overlay, settings, timeline,
	work::{self, assessment, viewer},
	workspace,
};

/// Markdown links share one in-place preview within their own answer.
#[derive(Clone, Copy)]
pub(crate) struct Reader(Signal<Option<PathBuf>>);
impl Reader {
	pub(crate) fn new() -> Self {
		Self(prelude::signal(None))
	}

	pub(crate) fn show(self, path: &Path) -> bool {
		if !document(path) || !path.is_absolute() {
			return false;
		}

		self.0.set(Some(path.to_owned()));

		true
	}

	pub(crate) fn inline(self) -> View {
		prelude::view().min_w_0().child(prelude::dynamic(move || {
			let file = self.0.get()?;

			Some(
				prelude::view()
					.min_w_0()
					.pt(prelude::px(8.))
					.gap(prelude::px(3.))
					.child(
						prelude::view()
							.flex_row()
							.items_center()
							.gap(prelude::px(6.))
							.child(
								super::heading(document_name(&file, None, false))
									.flex_1()
									.min_w_0()
									.truncate(),
							)
							.child(workspace::tile(
								"close",
								"Close document",
								|| false,
								move || self.0.set(None),
							)),
					)
					.child(preview(file, None)),
			)
		}))
	}
}

// A chat can cite several files. Keep the exact path and its actions one
// disclosure away, without reading or resolving anything on expansion.
pub(super) fn citations(client: Client, paths: &[PathBuf]) -> View {
	prelude::view()
		.min_w_0()
		.gap(prelude::px(1.))
		.child(super::heading("Cited files").px(prelude::px(5.)))
		.children(paths.iter().map(|path| {
			let full = path.to_string_lossy().into_owned();
			let title = path
				.file_name()
				.map(|s| s.to_string_lossy())
				.unwrap_or_else(|| path.to_string_lossy());
			let open = prelude::signal(false);
			let display = if paths.iter().any(|p| p != path && p.file_name() == path.file_name()) {
				match path.parent().and_then(Path::file_name) {
					Some(parent) => format!("{title} ({})", parent.to_string_lossy()),
					None => title.into_owned(),
				}
			} else {
				title.into_owned()
			};

			prelude::view()
				.min_w_0()
				.child(
					prelude::view()
						.role(AccessibilityRole::Button)
						.label(format!("{display} ({full})"))
						.tooltip(overlay::hint(full.clone()))
						.accessibility_state(move || AccessibilityState {
							expanded: Some(open.get()),
							..Default::default()
						})
						.focusable(true)
						.cursor_pointer()
						.flex_row()
						.items_center()
						.gap(prelude::px(7.))
						.px(prelude::px(5.))
						.min_h(prelude::px(28.))
						.rounded(prelude::px(6.))
						.hover(|v| v.bg(prelude::rgba(settings::tint())))
						.focus_visible(|v| v.bg(prelude::rgba(settings::accent_fill(0x32))))
						.on_press(move || open.update(|v| *v = !*v))
						.child(crate::icon("document", 14., crate::settings::muted))
						.child(work::body(display).flex_1().min_w_0().truncate())
						.child(
							prelude::view()
								.size(prelude::px(12.))
								.items_center()
								.justify_center()
								.transition_transform()
								.ease_out()
								.duration(|| if settings::reduced_motion() { 0. } else { 180_f32 })
								.rotate(move || prelude::deg(if open.get() { 0. } else { -90. }))
								.child(crate::icon("chevron-down", 11., crate::settings::muted)),
						),
				)
				.child(motion::disclosure(prelude::computed(move || open.get()), None, move || {
					prelude::view()
						.px(prelude::px(5.))
						.pb(prelude::px(6.))
						.child(reference(client, &full, None))
				}))
		}))
}

pub(super) fn reference(client: Client, reference: &str, digest: Option<&str>) -> View {
	let panel = prelude::view()
		.gap(prelude::px(5.))
		.child(work::note(format!("Reference: {reference}")).selectable(true))
		.when_some(digest, |v, hash| {
			v.child(work::note(format!("SHA-256: {hash}")).selectable(true))
		});

	if reference.starts_with("https://") || reference.starts_with("http://") {
		let url = reference.to_owned();

		return panel.child(work::actions().child(work::action("Open link", move || {
			let url = url.clone();

			prelude::spawn(async move {
				if !prelude::open_url(url).await {
					client.error("The link could not be opened.".into());
				}
			});
		})));
	}

	let Some(file) = local_path(reference) else { return panel };

	panel.child(file_actions(client, file, digest))
}

/// All report previews stay at the link that opened them.
pub(super) fn delivery(client: Client, path: &str, hash: &str, draft: Option<&str>) -> View {
	let Some(file) = local_path(path) else { return reference(client, path, Some(hash)) };
	let name = document_name(&file, draft, true);

	if !document(&file) {
		return prelude::view()
			.gap(prelude::px(5.))
			.child(work::body(name).selectable(true))
			.child(file_actions(client, file, Some(hash)));
	}

	let hash = hash.to_owned();
	let expanded = prelude::signal(false);
	let open = prelude::computed(move || expanded.get());

	prelude::view()
		.min_w_0()
		.child(
			work::actions().child(
				super::control(format!("Read {name} in Decodex"), move || {
					expanded.update(|x| *x = !*x)
				})
				.expanded(move || Some(open.get()))
				.min_w_0()
				.max_w(prelude::relative(1.))
				.flex_row()
				.items_center()
				.gap(prelude::px(6.))
				.child(timeline::arrow(open))
				.child(work::body(name).font_weight(FontWeight::MEDIUM).min_w_0().truncate()),
			),
		)
		.child(motion::disclosure(open, None, move || preview(file.clone(), Some(hash.clone()))))
}

pub(super) fn attachment(
	client: Client,
	path: &str,
	hash: &str,
	name: &str,
	author: Option<&str>,
) -> View {
	let Some(file) = local_path(path) else { return reference(client, path, Some(hash)) };
	let header = prelude::view()
		.min_w_0()
		.flex_row()
		.items_center()
		.gap(prelude::px(8.))
		.child(super::heading(name).min_w_0().truncate().tooltip(overlay::hint(name.to_owned())))
		.when_some(author, |v, author| {
			v.child(
				work::note(author)
					.min_w_0()
					.truncate()
					.tooltip(overlay::hint(format!("Matches the original from {author}"))),
			)
		});
	let content = if document(&file) {
		preview(file, Some(hash.to_owned()))
	} else {
		file_actions(client, file, Some(hash))
	};

	prelude::view().min_w_0().gap(prelude::px(3.)).child(header).child(content)
}

pub(super) fn artifact(
	client: Client,
	path: &str,
	hash: &str,
	ids: String,
	draft: Option<&str>,
) -> View {
	let Some(file) = local_path(path) else {
		return reference(client, path, Some(hash))
			.child(assessment::identities("Source details", ids));
	};
	let title = document_name(&file, draft, true);

	prelude::view()
		.gap(prelude::px(4.))
		.child(work::body(title).selectable(true))
		.child(file_actions(client, file, Some(hash)))
		.child(assessment::identities(
			"Source details",
			format!("{ids}\nFile: {path}\nSHA-256: {hash}"),
		))
}

/// Markdown links and Work use the same viewer allowlist. Opening a link is an explicit action.
pub(crate) async fn open_file(path: PathBuf) -> bool {
	if !path.is_absolute() {
		return false;
	}
	if viewer::action(&path).is_some() {
		let target = path.clone();

		if prelude::blocking(move || viewer::open(&target)).await.unwrap_or(false) {
			return true;
		}
	}

	prelude::reveal_path(path).await.is_ok()
}

fn local_path(reference: &str) -> Option<PathBuf> {
	// Work artifact paths are stored as filesystem paths, not URL-encoded links.
	let file = PathBuf::from(reference);

	(file.is_absolute()
		&& !reference.starts_with("//")
		&& !reference.chars().any(char::is_control)
		&& !file.components().any(|part| part == Component::ParentDir))
	.then_some(file)
}

fn document_name(file: &Path, draft: Option<&str>, versioned: bool) -> String {
	let relative = (versioned && draft.is_some())
		.then(|| {
			file.ancestors()
				.skip(1)
				.find(|p| {
					p.file_name()
						.and_then(|s| s.to_str())
						.is_some_and(|s| s.len() == 66 && s.bytes().all(|b| b.is_ascii_hexdigit()))
				})
				.and_then(|revision| file.strip_prefix(revision).ok())
		})
		.flatten();
	let name = relative.map_or_else(
		|| file.file_name().unwrap_or_default().to_string_lossy(),
		Path::to_string_lossy,
	);
	// A recorded file lives under a commit ID. Use its assigned title instead.
	let folder = file.parent().and_then(Path::file_name).and_then(|p| p.to_str());
	let scope = draft.or_else(|| {
		folder.filter(|s| {
			let id = s.strip_prefix("chat-").unwrap_or(s);
			let generated = id.len() >= 24 && id.bytes().all(|b| b.is_ascii_hexdigit());

			!versioned && !generated
		})
	});

	match scope.filter(|s| !s.is_empty() && *s != name) {
		Some(scope) => format!("{name} ({scope})"),
		None => name.into_owned(),
	}
}

fn file_actions(client: Client, file: PathBuf, digest: Option<&str>) -> View {
	if document(&file) {
		let digest = digest.map(str::to_owned);

		return super::disclosure("Read in Decodex", false, move || {
			preview(file.clone(), digest.clone())
		});
	}

	let reveal = file.clone();
	let finder = work::action("Show in Finder", move || {
		let path = reveal.clone();

		prelude::spawn(async move {
			if prelude::reveal_path(path).await.is_err() {
				client.error("Finder could not locate this file. Check its path.".into());
			}
		});
	});
	let panel = prelude::view().gap(prelude::px(4.));
	let mut buttons = work::actions().child(finder);
	let Some(verb) = viewer::action(&file) else { return panel.child(buttons) };
	let confirm = prelude::signal(false);
	let versioned = digest.is_some();

	buttons = buttons.child(work::action(verb, move || confirm.set(true)));

	panel.child(buttons).child(prelude::when(confirm, move || {
		let file = file.clone();

		prelude::view()
			.gap(prelude::px(4.))
			.child(
				work::note(format!("Open this file on your Mac?\n{}", file.display()))
					.selectable(true),
			)
			.when(versioned, |v| {
				v.child(work::note(
					"The viewer opens the current file. Its content may have changed.",
				))
			})
			.child(work::actions().child(work::action("Cancel", move || confirm.set(false))).child(
				work::action("Open in viewer", move || {
					confirm.set(false);

					let path = file.clone();

					prelude::spawn(async move {
						if !open_file(path).await {
							client.error(
								"Cannot open this file. Check its path and permissions.".into(),
							);
						}
					});
				}),
			))
	}))
}

fn document(path: &Path) -> bool {
	path.is_absolute()
		&& path.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| {
			["txt", "md", "markdown"].iter().any(|allowed| ext.eq_ignore_ascii_case(allowed))
		})
}

fn preview(file: PathBuf, digest: Option<String>) -> View {
	let plain = file.extension().is_some_and(|s| s.eq_ignore_ascii_case("txt"));
	let path = file.clone();
	let preview = prelude::resource(
		|| Some(()),
		move |(), _| {
			let file = path.clone();
			let digest = digest.clone();

			async move {
				prelude::blocking(move || read_document(&file, digest.as_deref()))
					.await
					.map_err(|_| "The reader was interrupted. Try again.")?
			}
		},
	);
	let failed = prelude::signal(false);

	prelude::view()
		.min_w_0()
		.group_named("document")
		.child(prelude::dynamic(move || {
			if let Some(error) = preview.error() {
				return prelude::view()
					.min_w_0()
					.child(work::note(error).role(AccessibilityRole::Alert).selectable(true))
					.child(
						work::actions().child(work::action("Try again", move || preview.refetch())),
					);
			}

			preview.with(|value| {
				let mut article =
					prelude::view().test_id("document-content").min_w_0().pr(prelude::px(28.));
				let Some(text) = value else {
					return article.child(work::note("Opening document…"));
				};
				let content = if text.trim().is_empty() {
					prelude::view().child(work::note("This document is empty."))
				} else if plain {
					prelude::view().min_w_0().child(work::body(text).selectable(true))
				} else {
					prelude::view().min_w_0().child(timeline::response(text))
				};

				if text.len() > 2_400 || text.lines().take(17).count() > 16 {
					article =
						article.child(motion::scroll().max_h(prelude::px(360.)).child(content));
				} else {
					article = article.child(content);
				}

				article
			})
		}))
		.child(prelude::when(
			move || failed.get(),
			|| work::note("Finder could not locate this file."),
		))
		.child(
			super::control("Show in Finder", move || {
				let file = file.clone();

				prelude::spawn(async move {
					failed.set(prelude::reveal_path(file).await.is_err());
				});
			})
			.absolute()
			.right(prelude::px(0.))
			.top(prelude::px(0.))
			.min_h(prelude::px(24.))
			.size(prelude::px(24.))
			.p(prelude::px(0.))
			.items_center()
			.tooltip(overlay::hint("Show in Finder"))
			.opacity(0.)
			.group_hover_named("document", |s| s.opacity(1.))
			.focus_visible(|s| s.opacity(1.))
			.child(crate::icon("navigation-folder", 14., super::muted)),
		)
}

fn read_document(path: &Path, digest: Option<&str>) -> Result<String, &'static str> {
	const LIMIT: u64 = 2 << 20;

	let unavailable = "Cannot read this document. Check its location and permissions.";
	let file = File::options()
		.read(true)
		.custom_flags(O_NOFOLLOW | O_NONBLOCK)
		.open(path)
		.map_err(|_| unavailable)?;
	let metadata = file.metadata().map_err(|_| unavailable)?;

	if !metadata.is_file() {
		return Err(unavailable);
	}
	if metadata.len() > LIMIT {
		return Err("This document exceeds 2 MB. Use Show in Finder.");
	}

	let mut bytes = Vec::with_capacity(metadata.len() as usize);

	file.take(LIMIT + 1).read_to_end(&mut bytes).map_err(|_| unavailable)?;

	if bytes.len() as u64 > LIMIT {
		return Err("This document exceeds 2 MB. Use Show in Finder.");
	}

	if let Some(expected) = digest {
		let actual: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();

		if !expected.eq_ignore_ascii_case(&actual) {
			return Err("The file has changed. Ask the owner for the recorded version.");
		}
	}

	String::from_utf8(bytes).map_err(|_| "This document is not UTF-8 text. Use Show in Finder.")
}

#[cfg(test)]
mod tests {
	use std::{fs, path::Path};

	use crate::work::files::{self};

	#[test]
	fn same_name_documents_identify_the_folder_or_reviewed_draft() {
		let name = |p: &str| files::document_name(Path::new(p), None, false);

		assert_eq!(name("/trip/east/route.md"), "route.md (east)");
		assert_eq!(name("/trip/west/route.md"), "route.md (west)");
		assert_eq!(name("/trip/chat-1234567890abcdef12345678/route.md"), "route.md");

		let export = Path::new("/exports/revision/route.md");

		assert_eq!(files::document_name(export, Some("Garden"), true), "route.md (Garden)");
		assert_eq!(files::document_name(export, None, true), "route.md");

		let nested = Path::new("/exports").join("a".repeat(66)).join("east/route.md");

		assert_eq!(files::document_name(&nested, Some("Guide"), true), "east/route.md (Guide)");
	}

	#[test]
	fn the_reader_preserves_text_and_checks_the_size_before_rendering() -> std::io::Result<()> {
		let folder = tempfile::tempdir()?;
		let file = folder.path().join("Field notes.TXT");

		assert!(files::document(&file));
		assert!(files::document(&file.with_extension("Markdown")));
		assert!(!files::document(&file.with_extension("html")));
		assert!(!files::document(std::path::Path::new("draft.md")));

		let text = "# Details\nCafé 地图";
		let digest = "3B549A7AF94FBBDB065906574F9CB15F10B7099302653FFD46C211C877E69627";

		assert!(files::read_document(&file, None).is_err());

		fs::write(&file, text)?;

		assert_eq!(files::read_document(&file, Some(digest)).as_deref(), Ok(text));

		fs::write(&file, [0xff])?;

		assert!(files::read_document(&file, None).unwrap_err().contains("UTF-8"));

		std::fs::File::create(&file)?.set_len((2 << 20) + 1)?;

		assert!(files::read_document(&file, None).unwrap_err().contains("2 MB"));

		Ok(())
	}

	#[test]
	fn stale_and_linked_reports_cannot_replace_recorded_evidence() -> std::io::Result<()> {
		let directory = tempfile::tempdir()?;
		let path = directory.path().join("budget.md");

		fs::write(&path, "Attendance: 60")?;

		assert_eq!(files::read_document(&path, None).as_deref(), Ok("Attendance: 60"));
		assert!(files::read_document(&path, Some("not-the-recorded-version")).is_err());

		let link = directory.path().join("other.md");

		std::os::unix::fs::symlink(path, &link)?;

		assert!(files::read_document(&link, None).is_err());

		Ok(())
	}
}
