//! Export only immutable text captured from the selected native thread.
use super::{Panel, group, note, row};
use decodex_protocol::AgentTimelineContent;
use nsh_core::prelude::{
	ClipboardWrite, ParentElement, View, file_dialog, set_clipboard_text, spawn,
};
use std::rc::Rc;

pub(super) fn excerpt(panel: Panel) -> View {
	let mut body = String::new();
	panel.client.timeline.with(|pages| {
		for entry in pages.iter().flat_map(|page| &page.entries) {
			if let AgentTimelineContent::Item { kind, text, truncated, .. } = &entry.content
				&& !text.is_empty()
			{
				body.push_str(&format!("## {kind}\n\n{text}\n\n"));
				if *truncated {
					body.push_str("[Shortened in the display]\n\n");
				}
			}
		}
	});
	if body.is_empty() {
		return group().child(note("Could not load the transcript. Refresh to try again."));
	}
	export(
		panel,
		&format!(
			"# Loaded conversation excerpt\n\nEarlier or shortened content may be missing.\n\n{body}"
		),
		true,
	)
}

pub(super) fn export(panel: Panel, body: &str, partial: bool) -> View {
	let body = Rc::new(body.to_owned());
	let mut card = group();
	if partial {
		card = card
			.child(note("The full transcript is unavailable. Only loaded messages are included."));
	}
	for save in [false, true] {
		let body = body.clone();
		let title = match (save, partial) {
			(true, false) => "Save Markdown…",
			(false, false) => "Copy Markdown",
			(true, true) => "Save loaded excerpt…",
			(false, true) => "Copy loaded excerpt",
		};
		card = card.child(row(title, move || {
			let content = body.clone();
			let report = panel.client.chat_reporter();
			panel.open.set(false);
			panel.owner.run(|| {
				spawn(async move {
					if save {
						let path = file_dialog().file_name("Conversation.md").save_file().await;
						match path {
							Ok(None) => {},
							Ok(Some(path)) => {
								let data = content.as_ref().clone();
								if !matches!(
									crate::background(async move { std::fs::write(path, data) })
										.await,
									Ok(Ok(()))
								) {
									report("Could not save the transcript. Choose a writable folder and try again.".into());
								}
							},
							Err(_) => report("Could not open the save dialog.".into()),
						}
					} else if matches!(
						set_clipboard_text(content.as_ref().clone()).await,
						ClipboardWrite::Failed
					) {
						report("Could not copy the transcript. Try again.".into());
					}
				})
			});
		}));
	}
	card
}
