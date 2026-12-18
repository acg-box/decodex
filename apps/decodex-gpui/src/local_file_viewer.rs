//! Hand an explicit Open action to a known macOS viewer. Keep Finder available on failure.

#[cfg(target_os = "macos")]
mod macos {
	use std::{
		os::unix::fs::MetadataExt as _,
		path::{Path, PathBuf},
		process::{Command, Stdio},
	};

	use objc2::AnyThread as _;
	use objc2_app_kit::{NSImage, NSWorkspace};
	use objc2_foundation::{NSArray, NSNumber, NSURL, NSURLIsAliasFileKey, NSURLVolumeIsLocalKey};

	use crate::shell::agent_surface::local_file_viewer::Viewer;

	const MAX_IMAGE_BYTES: u64 = 50 << 20;

	#[derive(Clone, Copy, Debug, Eq, PartialEq)]
	struct File {
		viewer: Viewer,
		identity: (u64, u64, i64, i64),
	}
	impl File {
		fn inspect(path: &Path) -> Option<Self> {
			let viewer = Viewer::for_path(path)?;
			let meta = path.symlink_metadata().ok()?;

			if !meta.is_file()
				|| meta.mode() & 0o111 != 0
				|| (viewer == Viewer::Image && meta.len() > MAX_IMAGE_BYTES)
			{
				return None;
			}

			Some(Self {
				viewer,
				identity: (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec()),
			})
		}

		fn matches(self, path: &Path, reference: &NSURL) -> bool {
			Self::inspect(path) == Some(self)
				&& reference
					.filePathURL()
					.and_then(|url| url.to_file_path())
					.and_then(|resolved| Self::inspect(&resolved))
					== Some(self)
		}
	}

	impl Viewer {
		fn allows_default(self, app: &Path) -> bool {
			let apps: &[&str] = match self {
				Self::Image | Self::Pdf => return false,
				Self::Media => &[
					"/System/Applications/QuickTime Player.app",
					"/System/Applications/Music.app",
					"/Applications/VLC.app",
					"/Applications/IINA.app",
				],
				Self::Office => &[
					"/Applications/Pages.app",
					"/Applications/Numbers.app",
					"/Applications/Keynote.app",
					"/Applications/Microsoft Word.app",
					"/Applications/Microsoft Excel.app",
					"/Applications/Microsoft PowerPoint.app",
				],
			};

			apps.iter().any(|allowed| app == Path::new(allowed))
		}

		fn application(self, reference: &NSURL) -> Option<PathBuf> {
			if self == Self::Image
				&& !NSImage::initWithContentsOfURL(NSImage::alloc(), reference)?.isValid()
			{
				return None;
			}
			if matches!(self, Self::Image | Self::Pdf) {
				return Some("/System/Applications/Preview.app".into());
			}

			let app = NSWorkspace::sharedWorkspace()
				.URLForApplicationToOpenURL(reference)?
				.to_file_path()?;

			(self.allows_default(&app) && app.canonicalize().ok()? == app).then_some(app)
		}
	}

	pub(super) fn command(path: &Path) -> Option<Command> {
		let file = File::inspect(path)?;
		let reference = NSURL::from_file_path(path)?.fileReferenceURL()?;

		if !file.matches(path, &reference) {
			return None;
		}

		// Reject remote volumes and Finder aliases before reading any image data.
		// SAFETY: Foundation exports these immutable keys for the process lifetime.
		let (alias, local) = unsafe { (NSURLIsAliasFileKey, NSURLVolumeIsLocalKey) };
		let values =
			reference.resourceValuesForKeys_error(&NSArray::from_slice(&[alias, local])).ok()?;
		let flag =
			|key| values.objectForKey(key)?.downcast::<NSNumber>().ok().map(|v| v.boolValue());

		if flag(alias)? || !flag(local)? {
			return None;
		}

		let app = file.viewer.application(&reference)?;
		let url = reference.absoluteString()?.to_string();

		if !file.matches(path, &reference) {
			return None;
		}

		// Pin the app and the file reference, even if the original path changes after validation.
		let mut command = Command::new("/usr/bin/open");

		command
			.arg("-a")
			.arg(app)
			.arg("--")
			.arg(url)
			.current_dir("/")
			.stdin(Stdio::null())
			.stdout(Stdio::null())
			.stderr(Stdio::null());

		Some(command)
	}

	#[cfg(test)]
	mod tests {
		use std::{fs, os::unix::fs::PermissionsExt as _, path::Path};

		use objc2_app_kit::NSWorkspace;
		use objc2_foundation::{NSURL, NSURLBookmarkCreationOptions};

		use crate::shell::agent_surface::local_file_viewer::{
			self,
			macos::{self, File, MAX_IMAGE_BYTES, Viewer},
		};

		#[test]
		fn local_viewer_actions_use_the_filename_and_restrict_default_apps() {
			for (path, label) in [
				("/tmp/截图 1.JPEG", "Open"),
				("/tmp/draft.pdf", "Open"),
				("/tmp/demo.MOV", "Play"),
				("/tmp/song.mp3", "Play"),
				("/tmp/budget.xlsx", "Open"),
			] {
				assert_eq!(local_file_viewer::action(Path::new(path)), Some(label));
			}
			for path in [
				"relative.png",
				"/tmp/web.html",
				"/tmp/run.command",
				"/tmp/bad\nname.mp4",
				"/tmp/readme.md",
				"//server/demo.mov",
				"/tmp/../demo.mov",
			] {
				assert_eq!(local_file_viewer::action(Path::new(path)), None);
			}

			assert!(Viewer::Media.allows_default(Path::new("/Applications/IINA.app")));
			assert!(
				Viewer::Media
					.allows_default(Path::new("/System/Applications/QuickTime Player.app"))
			);
			assert!(Viewer::Office.allows_default(Path::new("/Applications/Microsoft Word.app")));
			assert!(!Viewer::Media.allows_default(Path::new("/tmp/IINA.app")));
			assert!(!Viewer::Office.allows_default(Path::new("/Applications/VLC.app")));
		}

		#[test]
		fn video_request_uses_only_an_approved_default_player() {
			let dir = tempfile::tempdir().unwrap();
			let path = dir.path().join("demo.mp4");

			fs::File::create(&path).unwrap().set_len(MAX_IMAGE_BYTES + 1).unwrap();

			assert_eq!(File::inspect(&path).unwrap().viewer, Viewer::Media);

			let url = NSURL::from_file_path(&path).unwrap();
			let expected = NSWorkspace::sharedWorkspace()
				.URLForApplicationToOpenURL(&url)
				.and_then(|url| url.to_file_path())
				.filter(|app| {
					Viewer::Media.allows_default(app)
						&& app.canonicalize().as_ref().ok() == Some(app)
				});
			let player = macos::command(&path).map(|c| c.get_args().nth(1).unwrap().to_owned());

			assert_eq!(player, expected.map(|app| app.into_os_string()));
		}

		#[test]
		fn preview_uses_a_file_reference_and_requires_a_valid_bounded_image() {
			let dir = tempfile::tempdir().unwrap();
			let path = dir.path().join("photo #1.png");

			fs::write(&path, include_bytes!("../../../assets/workspace-symbols/plus.png")).unwrap();

			let reference = NSURL::from_file_path(&path).unwrap().fileReferenceURL().unwrap();
			let request = macos::command(&path).unwrap();

			assert_eq!(request.get_program(), "/usr/bin/open");

			let url = reference.absoluteString().unwrap().to_string();

			assert!(request.get_args().eq(["-a", "/System/Applications/Preview.app", "--", &url]));

			fs::write(&path, "invalid image").unwrap();

			assert!(macos::command(&path).is_none());

			fs::File::create(&path).unwrap().set_len(MAX_IMAGE_BYTES + 1).unwrap();

			assert!(File::inspect(&path).is_none());
		}

		#[test]
		fn reject_replaced_executable_and_linked_files() {
			let dir = tempfile::tempdir().unwrap();
			let path = dir.path().join("demo.mkv");

			fs::write(&path, b"original").unwrap();

			let original = File::inspect(&path).unwrap();
			let reference = NSURL::from_file_path(&path).unwrap().fileReferenceURL().unwrap();

			assert!(original.matches(&path, &reference));

			let moved = dir.path().join("moved.mkv");

			fs::rename(&path, &moved).unwrap();
			fs::write(&path, b"new").unwrap();

			assert!(!original.matches(&path, &reference));

			fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();

			assert!(File::inspect(&path).is_none());

			fs::remove_file(&path).unwrap();
			std::os::unix::fs::symlink(&moved, &path).unwrap();

			assert!(File::inspect(&path).is_none());
			assert!(!original.matches(&path, &reference));
		}

		#[test]
		fn reject_finder_alias_even_when_it_is_a_regular_file() {
			let dir = tempfile::tempdir().unwrap();
			let path = dir.path().join("report.pdf");
			let alias = dir.path().join("alias.pdf");

			fs::write(&path, b"%PDF-").unwrap();

			let target = NSURL::from_file_path(&path).unwrap();
			let bookmark = target
				.bookmarkDataWithOptions_includingResourceValuesForKeys_relativeToURL_error(
					NSURLBookmarkCreationOptions::SuitableForBookmarkFile,
					None,
					None,
				)
				.unwrap();

			NSURL::writeBookmarkData_toURL_options_error(
				&bookmark,
				&NSURL::from_file_path(&alias).unwrap(),
				0,
			)
			.unwrap();

			assert!(macos::command(&path).is_some());
			assert!(File::inspect(&alias).is_some());
			assert!(macos::command(&alias).is_none());
		}
	}
}

use std::path::{Component, Path};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Viewer {
	Image,
	Pdf,
	Media,
	Office,
}
impl Viewer {
	fn for_path(path: &Path) -> Option<Self> {
		let text = path.to_str()?;

		if !path.is_absolute()
			|| text.starts_with("//")
			|| text.chars().any(char::is_control)
			|| path.components().any(|part| part == Component::ParentDir)
		{
			return None;
		}

		match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
			"png" | "jpg" | "jpeg" | "gif" | "webp" | "heic" | "heif" | "tif" | "tiff" | "bmp" =>
				Some(Self::Image),
			"pdf" => Some(Self::Pdf),
			"mp4" | "mov" | "m4v" | "mkv" | "webm" | "avi" | "mp3" | "m4a" | "wav" | "aac"
			| "flac" | "aiff" | "ogg" | "opus" => Some(Self::Media),
			"docx" | "xlsx" | "pptx" | "csv" => Some(Self::Office),
			_ => None,
		}
	}
}

/// Decide which actions to offer without touching the file during rendering.
pub(crate) fn action(path: &Path) -> Option<&'static str> {
	let viewer = Viewer::for_path(path)?;

	cfg!(target_os = "macos").then_some(if viewer == Viewer::Media { "Play" } else { "Open" })
}

/// Run on the background executor. Success means Launch Services accepted the request.
pub(crate) fn open(path: &Path) -> bool {
	#[cfg(target_os = "macos")]
	{
		objc2::rc::autoreleasepool(|_| macos::command(path))
			.is_some_and(|mut command| command.status().is_ok_and(|status| status.success()))
	}

	#[cfg(not(target_os = "macos"))]
	{
		let _ = path;

		false
	}
}
