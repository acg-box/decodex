//! Resolve a displayed reference only after the user chooses to open that exact path.
use std::{
	fs::File,
	io::Read as _,
	os::unix::fs::OpenOptionsExt as _,
	path::{Component, Path, PathBuf},
};

use nsh_core::prelude::{
	Element, FluentBuilder, ParentElement, Styled, View, batch, blocking, dynamic, open_url, px,
	resource, reveal_path, signal, spawn, view, when,
};
use sha2::{Digest as _, Sha256};

use crate::{
	Client,
	work::{action, actions, body, note, viewer},
};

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

	// Work artifact paths are stored as filesystem paths, not URL-encoded links.
	let file = PathBuf::from(reference);
	if !file.is_absolute()
		|| reference.starts_with("//")
		|| reference.chars().any(char::is_control)
		|| file.components().any(|part| part == Component::ParentDir)
	{
		return panel;
	}
	let plain = file.extension().is_some_and(|s| s.eq_ignore_ascii_case("txt"));
	let readable = plain
		|| file
			.extension()
			.is_some_and(|s| s.eq_ignore_ascii_case("md") || s.eq_ignore_ascii_case("markdown"));
	let reveal = file.clone();
	let mut buttons = actions().child(action("Show in Finder", move || {
		let path = reveal.clone();
		spawn(async move {
			if reveal_path(path).await.is_err() {
				client.error("Finder could not locate this file. Check its path.".into());
			}
		});
	}));
	let Some(verb) = readable.then_some("Read file").or_else(|| viewer::action(&file)) else {
		return panel.child(buttons);
	};
	let confirm = signal(false);
	let open = signal(false);
	let digest = digest.map(str::to_owned);
	buttons = buttons.child(action(verb, move || confirm.set(true)));
	let path = file.clone();
	let versioned = digest.is_some();
	panel
		.child(buttons)
		.child(when(
			move || confirm.get(),
			move || {
				view()
					.gap(px(4.))
					.child(note(format!("Open this file on your Mac?\n{}", path.display())))
					.when(!readable && versioned, |v| {
						v.child(note(
							"The viewer opens the current file. Its content may have changed.",
						))
					})
					.child(actions().child(action("Cancel", move || confirm.set(false))).child(
						action(
							if readable { "Read in Decodex" } else { "Open in viewer" },
							move || {
								batch(|| {
									confirm.set(false);
									open.set(true);
								});
							},
						),
					))
			},
		))
		.child(when(
			move || open.get(),
			move || {
				let file = file.clone();
				let digest = digest.clone();
				let preview = resource(
					|| Some(()),
					move |(), _| {
						let path = file.clone();
						let hash = digest.clone();
						async move {
							blocking(move || {
								if readable {
									read_document(&path, hash.as_deref()).map(Some)
								} else if viewer::open(&path) {
									Ok(None)
								} else {
									Err(
										"This file could not open in an approved viewer. Use Show in Finder.",
									)
								}
							})
							.await
							.map_err(|_| "The reader was interrupted. Try again.")?
						}
					},
				);
				dynamic(move || {
					if preview.loading() {
						return view().child(note("Opening file…"));
					}
					let mut result = view().gap(px(6.));
					if let Some(error) = preview.error() {
						result = result.child(note(error));
					} else {
						result = preview.with(|value| match value {
							Some(Some(text)) if text.trim().is_empty() =>
								result.child(note("This document is empty.")),
							Some(Some(text)) if plain => result.child(body(text).selectable(true)),
							Some(Some(text)) => result.child(crate::timeline::response(text)),
							_ => result.child(note("The viewer accepted this file.")),
						});
					}
					result.child(actions().child(action("Close", move || open.set(false))))
				})
			},
		))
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
	use super::read_document;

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
