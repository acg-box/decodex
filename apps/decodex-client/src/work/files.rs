//! Resolve a displayed reference only after the user chooses to open that exact path.
use std::{
	fs::File,
	io::Read as _,
	os::unix::fs::OpenOptionsExt as _,
	path::{Component, Path, PathBuf},
};

use nsh_core::prelude::{
	AccessibilityRole, AccessibilityState, Accessible, Element, FluentBuilder, FontWeight,
	Interactive, IntoElement, ParentElement, Signal, Styled, View, blocking, computed, deg,
	dynamic, open_url, provide_context, px, resource, reveal_path, signal, spawn, use_context,
	view, when,
};
use sha2::{Digest as _, Sha256};

use crate::{
	Client,
	work::{action, actions, body, note, viewer},
	workspace::{Dialog, dialog},
};

// A chat can cite several files. Keep the exact path and its actions one
// disclosure away, without reading or resolving anything on expansion.
pub(super) fn citations(client: Client, paths: &[PathBuf]) -> View {
	view().min_w_0().gap(px(1.)).child(super::heading("Cited files").px(px(5.))).children(
		paths.iter().map(|path| {
			let full = path.to_string_lossy().into_owned();
			let title = path
				.file_name()
				.map(|s| s.to_string_lossy())
				.unwrap_or_else(|| path.to_string_lossy());
			let open = signal(false);
			let display = if paths.iter().any(|p| p != path && p.file_name() == path.file_name()) {
				match path.parent().and_then(Path::file_name) {
					Some(parent) => format!("{title} ({})", parent.to_string_lossy()),
					None => title.into_owned(),
				}
			} else {
				title.into_owned()
			};

			view()
				.min_w_0()
				.child(
					view()
						.role(AccessibilityRole::Button)
						.label(format!("{display} ({full})"))
						.tooltip(crate::overlay::hint(full.clone()))
						.accessibility_state(move || AccessibilityState {
							expanded: Some(open.get()),
							..Default::default()
						})
						.focusable(true)
						.cursor_pointer()
						.flex_row()
						.items_center()
						.gap(px(7.))
						.px(px(5.))
						.min_h(px(28.))
						.rounded(px(6.))
						.hover(|v| v.bg(nsh_core::prelude::rgba(crate::settings::tint())))
						.focus_visible(|v| {
							v.bg(nsh_core::prelude::rgba(crate::settings::accent_fill(0x32)))
						})
						.on_press(move || open.update(|v| *v = !*v))
						.child(crate::icon("document", 14., crate::settings::muted))
						.child(body(display).flex_1().min_w_0().truncate())
						.child(
							view()
								.size(px(12.))
								.items_center()
								.justify_center()
								.transition_transform()
								.ease_out()
								.duration(|| {
									if crate::settings::reduced_motion() { 0. } else { 180_f32 }
								})
								.rotate(move || deg(if open.get() { 0. } else { -90. }))
								.child(crate::icon("chevron-down", 11., crate::settings::muted)),
						),
				)
				.child(crate::motion::disclosure(computed(move || open.get()), None, move || {
					view().px(px(5.)).pb(px(6.)).child(reference(client, &full, None))
				}))
		}),
	)
}

pub(super) fn reference(client: Client, reference: &str, digest: Option<&str>) -> View {
	let panel = view()
		.gap(px(5.))
		.child(note(format!("Reference: {reference}")).selectable(true))
		.when_some(digest, |v, hash| v.child(note(format!("SHA-256: {hash}")).selectable(true)));
	if reference.starts_with("https://") || reference.starts_with("http://") {
		let url = reference.to_owned();
		return panel.child(actions().child(action("Open link", move || {
			let url = url.clone();
			spawn(async move {
				if !open_url(url).await {
					client.error("The link could not be opened.".into());
				}
			});
		})));
	}

	let Some(file) = local_path(reference) else { return panel };
	panel.child(file_actions(client, file, digest, None))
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

/// A single click reads the exact delivery. Other file types keep their viewer confirmation.
pub(super) fn delivery(client: Client, path: &str, hash: &str, draft: Option<&str>) -> View {
	document_link(client, path, hash, draft, None)
}

pub(super) fn document_link(
	client: Client,
	path: &str,
	hash: &str,
	draft: Option<&str>,
	label: Option<&str>,
) -> View {
	let Some(file) = local_path(path) else { return reference(client, path, Some(hash)) };
	let name = label.map_or_else(|| document_name(&file, draft, true), str::to_owned);
	let Some(reader) = use_context::<Reader>().filter(|_| document(&file)) else {
		return view().gap(px(5.)).child(body(name).selectable(true)).child(file_actions(
			client,
			file,
			Some(hash),
			draft,
		));
	};
	let hash = hash.to_owned();
	let title = document_name(&file, draft, true);
	let compact = label.is_some();
	super::actions().min_w_0().max_w(nsh_core::prelude::relative(1.)).child(
		super::control(format!("Read {title} in Decodex"), move || {
			reader.show(file.clone(), Some(hash.clone()), title.clone())
		})
		.max_w(nsh_core::prelude::relative(1.))
		.flex_row()
		.items_center()
		.gap(px(if compact { 5. } else { 9. }))
		.when(!compact, |b| b.px(px(12.)).py(px(10.)).rounded(px(10.)))
		.bg(|| nsh_core::prelude::rgba(super::tint()))
		.child(crate::icon("document", if compact { 14. } else { 17. }, super::accent))
		.child(body(name).font_weight(FontWeight::MEDIUM).min_w_0().truncate())
		.when(!compact, |b| b.child(crate::icon("chevron-right", 11., super::muted))),
	)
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
			.child(super::assessment::identities("Source details", ids));
	};
	let title = document_name(&file, draft, true);
	view()
		.gap(px(4.))
		.child(body(title).selectable(true))
		.child(file_actions(client, file, Some(hash), draft))
		.child(super::assessment::identities(
			"Source details",
			format!("{ids}\nFile: {path}\nSHA-256: {hash}"),
		))
}

fn file_actions(client: Client, file: PathBuf, digest: Option<&str>, draft: Option<&str>) -> View {
	let readable = document(&file);
	let reader = use_context::<Reader>();
	let reveal = file.clone();
	let finder = action("Show in Finder", move || {
		let path = reveal.clone();
		spawn(async move {
			if reveal_path(path).await.is_err() {
				client.error("Finder could not locate this file. Check its path.".into());
			}
		});
	});
	// Only an external launch needs confirmation. The reader checks any supplied digest.
	if readable && let Some(reader) = reader {
		let hash = digest.map(str::to_owned);
		let title = document_name(&file, draft, hash.is_some());
		return actions()
			.child(action("Read in Decodex", move || {
				reader.show(file.clone(), hash.clone(), title.clone())
			}))
			.child(finder);
	}
	let panel = view().gap(px(4.));
	let mut buttons = actions().child(finder);
	let Some(verb) = viewer::action(&file) else { return panel.child(buttons) };
	let confirm = signal(false);
	let versioned = digest.is_some();
	buttons = buttons.child(action(verb, move || confirm.set(true)));
	panel.child(buttons).child(when(confirm, move || {
		let file = file.clone();
		view()
			.gap(px(4.))
			.child(
				note(format!("Open this file on your Mac?\n{}", file.display())).selectable(true),
			)
			.when(versioned, |v| {
				v.child(note("The viewer opens the current file. Its content may have changed."))
			})
			.child(actions().child(action("Cancel", move || confirm.set(false))).child(action(
				"Open in viewer",
				move || {
					confirm.set(false);
					let path = file.clone();
					spawn(async move {
						if !open_file(None, path).await {
							client.error(
								"Cannot open this file. Check its path and permissions.".into(),
							);
						}
					});
				},
			)))
	}))
}

fn document(path: &Path) -> bool {
	path.is_absolute()
		&& path.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| {
			["txt", "md", "markdown"].iter().any(|allowed| ext.eq_ignore_ascii_case(allowed))
		})
}

/// Markdown links and Work use the same viewer allowlist. Opening a link is an explicit action.
pub(crate) async fn open_file(reader: Option<Reader>, path: PathBuf) -> bool {
	if !path.is_absolute() {
		return false;
	}
	if document(&path)
		&& let Some(reader) = reader
	{
		let title = document_name(&path, None, false);
		reader.show(path, None, title);
		return true;
	}
	if viewer::action(&path).is_some() {
		let target = path.clone();
		if blocking(move || viewer::open(&target)).await.unwrap_or(false) {
			return true;
		}
	}
	reveal_path(path).await.is_ok()
}

#[derive(Clone, PartialEq)]
struct Report {
	title: String,
	path: PathBuf,
	digest: Option<String>,
}

#[derive(Clone, Copy)]
pub(crate) struct Reader(Signal<Option<Report>>);

impl Reader {
	pub(crate) fn install() -> Self {
		let reader = Self(signal(None));
		provide_context(reader);
		reader
	}

	fn show(self, path: PathBuf, digest: Option<String>, title: String) {
		self.0.set(Some(Report { path, digest, title }));
	}

	pub(crate) fn dialog(self, client: Client) -> impl IntoElement {
		dynamic(move || {
			let report = self.0.get()?;
			let close = move || self.0.set(None);
			Some(dialog("Document", Dialog::Report, close, self.page(client, report)))
		})
	}

	fn page(self, client: Client, report: Report) -> View {
		let path = report.path.clone();
		let plain = path.extension().is_some_and(|s| s.eq_ignore_ascii_case("txt"));
		let title = report.title.clone();
		let report_path = path.to_string_lossy().into_owned();
		let preview = resource(
			|| Some(()),
			move |(), _| {
				let report = report.clone();
				async move {
					blocking(move || read_document(&report.path, report.digest.as_deref()))
						.await
						.map_err(|_| "The reader was interrupted. Try again.")?
				}
			},
		);
		let reading = dynamic(move || {
			let mut article = view()
				.test_id("document-content")
				.w_full()
				.min_w_0()
				.max_w(px(780.))
				.self_center()
				.gap(px(4.))
				.pb(px(28.));
			if preview.loading() {
				article = article.child(note("Opening document…"));
			} else if let Some(error) = preview.error() {
				article = article
					.child(note(error).role(AccessibilityRole::Alert).selectable(true))
					.child(actions().child(action("Try again", move || preview.refetch())));
			} else {
				article = preview.with(|value| match value {
					Some(text) if text.trim().is_empty() =>
						article.child(note("This document is empty.")),
					Some(text) if plain => article.child(body(text).selectable(true)),
					Some(text) => article.child(crate::timeline::response(text)),
					None => article,
				});
			}
			let file = path.clone();
			article.child(actions().child(action("Show in Finder", move || {
				let file = file.clone();
				spawn(async move {
					if reveal_path(file).await.is_err() {
						client.error("Finder could not locate this file. Check its path.".into());
					}
				});
			})))
		});
		view()
			.size_full()
			.min_h_0()
			.min_w_0()
			.child(
				view()
					.h(px(36.))
					.pl(px(24.))
					.pr(px(10.))
					.flex_row()
					.items_center()
					.gap(px(8.))
					.child(
						body(title)
							.role(AccessibilityRole::Header)
							.font_weight(FontWeight::MEDIUM)
							.selectable(true)
							.min_w_0()
							.flex_1()
							.truncate()
							.tooltip(crate::overlay::hint(report_path)),
					)
					.child(crate::workspace::tile(
						"close",
						"Close document",
						|| false,
						move || self.0.set(None),
					)),
			)
			.child(
				crate::motion::scroll()
					.test_id("document-viewport")
					.flex_1()
					.min_h_0()
					.px(px(24.))
					.child(reading),
			)
	}
}

fn read_document(path: &Path, digest: Option<&str>) -> Result<String, &'static str> {
	const LIMIT: u64 = 2 << 20;
	let unavailable = "Cannot read this document. Check its location and permissions.";
	let file = File::options()
		.read(true)
		.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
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
	use super::{document, document_name, read_document};

	#[test]
	fn same_name_documents_identify_the_folder_or_reviewed_draft() {
		use std::path::Path;
		let name = |p: &str| document_name(Path::new(p), None, false);
		assert_eq!(name("/trip/east/route.md"), "route.md (east)");
		assert_eq!(name("/trip/west/route.md"), "route.md (west)");
		assert_eq!(name("/trip/chat-1234567890abcdef12345678/route.md"), "route.md");
		let export = Path::new("/exports/revision/route.md");
		assert_eq!(document_name(export, Some("Garden"), true), "route.md (Garden)");
		assert_eq!(document_name(export, None, true), "route.md");
		let nested = Path::new("/exports").join("a".repeat(66)).join("east/route.md");
		assert_eq!(document_name(&nested, Some("Guide"), true), "east/route.md (Guide)");
	}

	#[test]
	fn the_reader_preserves_text_and_checks_the_size_before_rendering() -> std::io::Result<()> {
		let folder = tempfile::tempdir()?;
		let file = folder.path().join("Field notes.TXT");
		assert!(document(&file));
		assert!(document(&file.with_extension("Markdown")));
		assert!(!document(&file.with_extension("html")));
		assert!(!document(std::path::Path::new("draft.md")));
		let text = "# Details\nCafé 地图";
		let digest = "3B549A7AF94FBBDB065906574F9CB15F10B7099302653FFD46C211C877E69627";
		assert!(read_document(&file, None).is_err());
		std::fs::write(&file, text)?;
		assert_eq!(read_document(&file, Some(digest)).as_deref(), Ok(text));
		std::fs::write(&file, [0xff])?;
		assert!(read_document(&file, None).unwrap_err().contains("UTF-8"));
		std::fs::File::create(&file)?.set_len((2 << 20) + 1)?;
		assert!(read_document(&file, None).unwrap_err().contains("2 MB"));
		Ok(())
	}

	#[test]
	fn stale_and_linked_reports_cannot_replace_recorded_evidence() -> std::io::Result<()> {
		let directory = tempfile::tempdir()?;
		let path = directory.path().join("budget.md");
		std::fs::write(&path, "Attendance: 60")?;
		assert_eq!(read_document(&path, None).as_deref(), Ok("Attendance: 60"));
		assert!(read_document(&path, Some("not-the-recorded-version")).is_err());
		let link = directory.path().join("other.md");
		std::os::unix::fs::symlink(path, &link)?;
		assert!(read_document(&link, None).is_err());
		Ok(())
	}
}
