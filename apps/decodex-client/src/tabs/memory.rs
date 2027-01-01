//! Only the user can request a read of the selected conversation's native memory.
use std::time::Duration;

use nsh_core::prelude::{
	self, ClipboardWrite, Element as _, ParentElement as _, Styled as _, View,
};

use crate::{
	settings,
	tabs::options::{self, Panel, Source},
};
use decodex_protocol::{
	AgentClient, AgentMemoryResult, EntityId, MAX_MEMORY_BYTES, MEMORY_PAGE_BYTES, WireText,
};

#[derive(Default)]
struct Summary {
	text: String,
	digest: Option<WireText>,
	total: Option<usize>,
}
impl Summary {
	// The transport checks the exact work, thread and offset on every reply.
	// A changed source or incomplete page must never appear as a usable summary.
	fn append(&mut self, page: AgentMemoryResult) -> Result<bool, &'static str> {
		let AgentMemoryResult::Page { digest, offset, total_bytes, text, next_offset, .. } = page
		else {
			return Err("Memory is unavailable. Open the conversation and refresh.");
		};
		let end = self.text.len() + text.len();

		if offset != self.text.len()
			|| text.is_empty()
			|| text.len() > MEMORY_PAGE_BYTES
			|| total_bytes > MAX_MEMORY_BYTES
			|| self.total.is_some_and(|n| n != total_bytes)
			|| self.digest.as_ref().is_some_and(|d| d.as_str() != digest)
			|| end > total_bytes
			|| next_offset != (end < total_bytes).then_some(end)
		{
			return Err("Memory changed or the summary is incomplete. Refresh to try again.");
		}

		self.digest = Some(
			WireText::new(digest)
				.map_err(|_| "Could not verify the summary. Refresh to try again.")?,
		);
		self.total = Some(total_bytes);

		self.text.push_str(&text);

		Ok(next_offset.is_none())
	}
}

pub(super) fn panel(
	panel: Panel,
	source: &Source,
	result: &Result<Option<String>, &'static str>,
) -> View {
	let value = match result {
		Err(message) => return options::group().child(options::note(*message).selectable(true)),
		Ok(None) =>
			return options::group()
				.child(options::note("No summary is available for this conversation.")),
		Ok(Some(value)) => value,
	};
	let content = value.clone();
	let source = source.clone();
	let feedback = prelude::signal("");

	options::group()
		.child(
			options::row("Copy summary", move || {
				if panel.source.get().as_ref() != Some(&source) {
					return;
				}

				let content = content.clone();

				prelude::spawn(async move {
					match prelude::set_clipboard_text(content).await {
						ClipboardWrite::Written => {
							feedback.set("Copied");

							prelude::set_timeout(Duration::from_millis(1_200), move || {
								feedback.set("")
							});
						},
						ClipboardWrite::Failed =>
							feedback.set("Copy failed. Select the text to copy it."),
						ClipboardWrite::Requested => {},
					}
				});
			})
			.child(
				prelude::text(move || feedback.get())
					.text_size(prelude::px(11.))
					.text_color(|| prelude::rgb(settings::ink())),
			),
		)
		.child(
			prelude::text(value.clone())
				.text_size(prelude::px(12.))
				.line_height(prelude::px(18.))
				.text_color(|| prelude::rgb(settings::ink()))
				.px(prelude::px(6.))
				.py(prelude::px(3.))
				.selectable(true),
		)
}

pub(super) async fn read(
	client: &AgentClient,
	work: EntityId,
	thread: EntityId,
) -> Result<Option<String>, &'static str> {
	let thread = WireText::new(thread.as_str())
		.map_err(|_| "Reopen this conversation to read its memory.")?;
	let mut summary = Summary::default();

	loop {
		let result = client
			.memory_summary(
				work.clone(),
				thread.clone(),
				summary.digest.clone(),
				summary.text.len(),
			)
			.await
			.map_err(|_| "Could not read memory. Refresh to try again.")?;

		if summary.text.is_empty() && matches!(result, AgentMemoryResult::Empty { .. }) {
			return Ok(None);
		}
		if summary.append(result)? {
			return Ok(Some(summary.text));
		}
	}
}

#[cfg(test)]
mod tests {
	use crate::tabs::options::memory::{
		AgentMemoryResult, EntityId, MAX_MEMORY_BYTES, Summary, WireText,
	};

	fn page(
		digest: &str,
		offset: usize,
		value: &str,
		total: usize,
		next_offset: Option<usize>,
	) -> AgentMemoryResult {
		AgentMemoryResult::Page {
			work_id: EntityId::new("work").unwrap(),
			thread_id: WireText::new("thread").unwrap(),
			digest: digest.into(),
			offset,
			total_bytes: total,
			text: value.into(),
			next_offset,
		}
	}

	#[test]
	fn memory_keeps_whitespace_and_uses_utf8_byte_offsets() {
		let mut summary = Summary::default();

		assert!(!summary.append(page("a", 0, "一\n", 9, Some(4))).unwrap());
		assert!(summary.append(page("a", 4, " 二 ", 9, None)).unwrap());
		assert_eq!(summary.text, "一\n 二 ");
	}

	#[test]
	fn changed_or_incomplete_memory_is_never_combined() {
		for page in [
			page("b", 4, "二", 7, None),
			page("a", 4, "二", 8, Some(7)),
			page("a", 3, "二", 7, Some(6)),
			page("a", 4, " ", 7, None),
			page("a", 4, " ", 7, Some(4)),
			page("a", 4, "二", 7, Some(7)),
			page("a", 4, " ", MAX_MEMORY_BYTES + 1, Some(5)),
			AgentMemoryResult::Unavailable,
		] {
			let mut summary = Summary::default();

			assert!(!summary.append(self::page("a", 0, "一\n", 7, Some(4))).unwrap());
			assert!(summary.append(page).is_err());
			assert_eq!(summary.text, "一\n");
		}
	}
}
