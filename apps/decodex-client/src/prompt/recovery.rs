//! Offer a new native branch while the original conversation is read-only.
use decodex_protocol::{AgentModelSettingsResult, EntityId, WireText};
use nsh_core::prelude::{
	Element, ParentElement, Styled, View, computed, dynamic, effect, px, signal,
};

use super::{
	Client, Message, Task, run,
	view::{action, label, row},
};
use crate::timeline;

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ProviderChange {
	pub work_id: EntityId,
	pub thread_id: EntityId,
	pub account_id: EntityId,
	pub model_provider: WireText,
	pub current_model_provider: WireText,
}

impl ProviderChange {
	pub(super) fn matches(&self, current: Option<&AgentModelSettingsResult>) -> bool {
		matches!(current, Some(AgentModelSettingsResult::ProviderMismatch {
            work_id, thread_id, account_id, model_provider, current_model_provider
        }) if work_id == &self.work_id && thread_id == &self.thread_id && account_id == &self.account_id
            && model_provider == &self.model_provider && current_model_provider == &self.current_model_provider)
	}
}

#[derive(Clone, PartialEq, Eq)]
enum Source {
	Ready(Message),
	Older(String),
	Unavailable,
}

fn source(client: Client, provider: Option<&ProviderChange>) -> Option<Source> {
	let snapshot = client.snapshot.get()?;
	let work = client.selected.get()?;
	let thread =
		snapshot.work_items.iter().find(|item| item.id == work)?.codex_thread_id.as_deref()?;
	let mode = client.timeline_mode.get();
	if !matches!(mode, timeline::Mode::Timeline(_) | timeline::Mode::Saved(_))
		|| provider.is_some_and(|change| {
			change.work_id.as_str() != work
				|| change.thread_id.as_str() != thread
				|| mode.account() != Some(&change.account_id)
		}) {
		return None;
	}
	client.timeline.with(|pages| {
		if let Some((turn, item)) = timeline::latest_input(pages, thread) {
			return Some(Source::Ready(Message {
				work: EntityId::new(work).ok()?,
				thread: WireText::new(thread).ok()?,
				turn: WireText::new(turn).ok()?,
				item: WireText::new(item).ok()?,
			}));
		}
		Some(Source::Older(pages.first()?.next_cursor.clone()?))
	})
}

pub(crate) fn fork_notice(client: Client, change: Option<ProviderChange>) -> View {
	let title = if change.is_some() { "Different provider" } else { "In use by another app" };
	let detail = change.as_ref().map_or_else(
		|| "Wait for the other app to finish or continue in a fork.".to_owned(),
		|change| {
			format!(
				"Fork to “{}”. This chat stays on “{}”. Nothing is sent.",
				change.current_model_provider.as_str(),
				change.model_provider.as_str()
			)
		},
	);
	let provider = change.clone();
	let latest = computed(move || source(client, provider.as_ref()).unwrap_or(Source::Unavailable));
	let reviewing = signal(false);
	let blocked = move || client.busy.get() || client.prompt.busy.get() || !client.connected.get();
	effect(move || {
		if reviewing.get()
			&& let Source::Older(cursor) = latest.get()
		{
			client.older(&cursor);
		}
	});
	let description = nsh_core::prelude::view()
		.min_w_0()
		.flex_1()
		.child(dynamic(move || {
			let heading = if reviewing.get() {
				match latest.get() {
					Source::Ready(_) => "Continue after the last completed turn?",
					Source::Older(_) => "Reading earlier messages…",
					Source::Unavailable => "A completed turn with full history is required.",
				}
			} else {
				title
			};
			label(heading)
				.text_color(|| nsh_core::prelude::rgb(crate::settings::ink()))
				.selectable(true)
		}))
		.child(label(detail).selectable(true));
	row().w_full().px(px(8.)).child(description).child(dynamic(move || {
		if !reviewing.get() {
			return row().child(action("Fork", move || reviewing.set(true)).disabled(blocked));
		}
		let cancel = action("Cancel", move || reviewing.set(false)).disabled(client.prompt.busy);
		match latest.get() {
			Source::Ready(message) => {
				let provider = change.clone();
				row().child(cancel).child(
					action("Create fork", move || {
						if latest.get() != Source::Ready(message.clone()) || blocked() {
							return;
						}
						let saved = client.book.edits.with_untracked(|edits| {
							edits
								.values()
								.find(|edit| Message::from(edit.as_ref()) == message)
								.cloned()
						});
						if saved.as_ref().is_some_and(|d| {
							d.pending_send.is_some()
								|| d.handback_pending
								|| d.confirmation_key.is_some()
								|| d.receipt_id.is_some()
						}) {
							return client.chat_error(
								"Check the unfinished edit before creating a fork.".into(),
							);
						}
						run(
							client,
							Task::Continue(message.clone(), provider.clone().map(Box::new)),
							saved,
						);
						reviewing.set(false);
					})
					.disabled(blocked),
				)
			},
			Source::Older(_) => row().child(cancel),
			Source::Unavailable => row()
				.child(cancel)
				.child(action("Refresh", move || client.refresh()).disabled(blocked)),
		}
	}))
}
