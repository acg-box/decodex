//! Export only immutable text captured from the selected native thread.
use super::{Panel, Source, group, note, row};
use decodex_protocol::{AgentTimelineContent, AgentTimelinePage};
use nsh_core::prelude::{
	ClipboardWrite, ParentElement, View, file_dialog, set_clipboard_text, spawn,
};
use std::rc::Rc;

fn loaded_excerpt(pages: &[AgentTimelinePage], thread: &str) -> String {
	let mut body = String::new();
	for entry in crate::timeline::own_entries(pages, thread) {
		if let AgentTimelineContent::Item { kind, text, truncated, activity, .. } = entry
			&& !text.is_empty()
		{
			let title = match kind.as_str() {
				"userMessage" => "User",
				"agentMessage" => "Assistant",
				"plan" => "Plan",
				"reasoning" => "Reasoning summary",
				_ => activity.as_ref().map_or("Activity", |action| &action.label),
			};
			body.push_str(&format!("## {title}\n\n{text}\n\n"));
			if *truncated {
				body.push_str("[Shortened in the display]\n\n");
			}
		}
	}
	body
}

pub(super) fn excerpt(panel: Panel, source: &Source) -> View {
	let body = panel.client.timeline.with(|pages| loaded_excerpt(pages, source.thread.as_str()));
	if body.is_empty() {
		return group().child(note("Could not load the transcript. Refresh to try again."));
	}
	export(
		panel,
		source,
		&format!(
			"# Loaded conversation excerpt\n\nEarlier or shortened content may be missing.\n\n{body}"
		),
		true,
	)
}

pub(super) fn export(panel: Panel, source: &Source, body: &str, partial: bool) -> View {
	let body = Rc::new(body.to_owned());
	let mut card = group();
	if partial {
		card = card
			.child(note("The full transcript is unavailable. Only loaded messages are included."));
	}
	for save in [false, true] {
		let body = body.clone();
		let source = source.clone();
		let (title, success) = match (save, partial) {
			(true, false) => ("Save Markdown…", "Transcript saved."),
			(false, false) => ("Copy Markdown", "Transcript copied."),
			(true, true) => ("Save loaded excerpt…", "Loaded excerpt saved."),
			(false, true) => ("Copy loaded excerpt", "Loaded excerpt copied."),
		};
		card = card.child(row(title, move || {
			if panel.source.get_untracked().as_ref() != Some(&source) {
				return;
			}
			let content = body.clone();
			let report = panel.client.chat_reporter();
			let confirm = panel.client.chat_confirmation();
			panel.open.set(false);
			panel.owner.run(|| {
				spawn(async move {
					if save {
						let path = file_dialog().file_name("Conversation.md").save_file().await;
						match path {
							Ok(None) => {},
							Ok(Some(path)) => {
								let data = content.as_ref().clone();
								if matches!(
									crate::background(async move { std::fs::write(path, data) })
										.await,
									Ok(Ok(()))
								) {
									confirm(success);
								} else {
									report("Could not save the transcript. Choose a writable folder and try again.".into());
								}
							},
							Err(_) => report("Could not open the save dialog.".into()),
						}
					} else {
						match set_clipboard_text(content.as_ref().clone()).await {
							ClipboardWrite::Written => confirm(success),
							ClipboardWrite::Requested => {},
							ClipboardWrite::Failed =>
								report("Could not copy the transcript. Try again.".into()),
						}
					}
				})
			});
		}));
	}
	card
}

#[cfg(test)]
mod tests {
	use super::*;
	use serde_json::json;

	#[test]
	fn loaded_excerpt_uses_only_the_selected_native_context_on_joined_pages() {
		let entry = |position, text| {
			json!({"position":position,"content":{
			"type":"item","kind":"agentMessage","item_id":text,"turn_id":"same",
			"text":text,"attachments":[],"truncated":false}})
		};
		let mut page: AgentTimelinePage = serde_json::from_value(json!({
			"thread_id":"current","weather":{},"entries":[entry(1,"Older"),entry(2,"Visible")]
		}))
		.unwrap();
		page.source_threads.insert(1, "previous".into());
		let pages = [page];
		assert_eq!(loaded_excerpt(&pages, "current"), "## Assistant\n\nVisible\n\n");
		assert!(loaded_excerpt(&pages, "unrelated").is_empty());
	}
}
