//! One explicit file action for conversation links, cited files and Work artifacts.
use std::path::{Path, PathBuf};

use gpui::{App, Context, Window};

use crate::shell::{
	Shell,
	agent_surface::{AgentSurface, local_file_viewer},
};

impl AgentSurface {
	pub(super) fn open_local_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
		if Self::is_readable_report(&path) {
			self.open_reference_report(path, cx);
		} else if local_file_viewer::action(&path).is_some() {
			// File inspection, image decoding and Launch Services can block.
			let handoff = cx
				.background_executor()
				.spawn(async move { (!local_file_viewer::open(&path)).then_some(path) });

			cx.spawn(async move |_, cx| {
				if let Some(path) = handoff.await {
					cx.update(|cx| cx.reveal_path(&path));
				}
			})
			.detach();
		} else if path.is_absolute() {
			cx.reveal_path(&path);
		}
	}
}

pub(super) fn action(path: &Path) -> Option<&'static str> {
	if AgentSurface::is_readable_report(path) {
		Some("Open")
	} else {
		local_file_viewer::action(path)
	}
}

pub(super) fn open_link(target: &str, window: &mut Window, cx: &mut App) {
	if is_url(target) {
		cx.open_url(target);
	} else if let Some(path) = decodex_protocol::local_markdown_path(target) {
		if let Some(shell) = window.root::<Shell>().flatten() {
			let agent = shell.read(cx).agent.clone();

			agent.update(cx, |s, cx| s.open_local_file(path, cx));
		} else {
			cx.reveal_path(&path);
		}
	}
}

pub(super) fn is_url(target: &str) -> bool {
	target.starts_with("https://")
		|| target.starts_with("http://")
		|| target.starts_with("codex://threads/")
}

#[cfg(test)]
mod tests {
	use std::path::Path;

	#[test]
	fn link_targets_preserve_local_names_without_remote_or_control_paths() {
		for (target, expected) in [
			("/tmp/演示%20A.mp4", "/tmp/演示 A.mp4"),
			("/tmp/100%25.png:8:1", "/tmp/100%.png"),
			("file:///tmp/notes%2520A.md", "/tmp/notes%20A.md"),
			("file:///tmp/a:42", "/tmp/a:42"),
		] {
			assert_eq!(
				decodex_protocol::local_markdown_path(target).as_deref(),
				Some(Path::new(expected))
			);
		}
		for target in [
			"movie.mov",
			"//server/file.pdf",
			"file://server/clip.mov",
			"/%2Fhost/a.png",
			"/tmp/%00.jpg",
			"/tmp/line%0Abreak.wav",
			"/tmp/%2e%2e/dir/x.png",
			"file:///tmp/a.pdf?url=remote",
			"data:image/png;base64,AA==",
		] {
			assert!(decodex_protocol::local_markdown_path(target).is_none(), "{target}");
		}
	}

	#[test]
	fn file_actions_distinguish_reading_playback_and_finder() {
		assert_eq!(super::action(Path::new("/tmp/report.MD")), Some("Open"));
		assert_eq!(super::action(Path::new("/tmp/run.command")), None);
		assert_eq!(super::action(Path::new("/tmp/folder")), None);

		#[cfg(target_os = "macos")]
		{
			assert_eq!(super::action(Path::new("/tmp/photo.PNG")), Some("Open"));
			assert_eq!(super::action(Path::new("/tmp/demo.mp4")), Some("Play"));
			assert_eq!(super::action(Path::new("/tmp/voice.m4a")), Some("Play"));
		}
	}
}
