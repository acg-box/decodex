//! The native input remains structured. Plain text is changed only between exact marker boundaries.
use std::{ops::Range, rc::Rc};

use decodex_protocol::PromptDraft;
use nsh_base::{ButtonElement, button};
use nsh_core::{
	element::input,
	prelude::{
		Accessible, ComponentBuilder, Composition, Element, FontWeight, IntoElement, ParentElement,
		Signal, Styled, Text, View, computed, dynamic, px, rgb, rgba, signal, text, view,
	},
};

use super::{Boundary, Client, Edit, Message, Task, current, run, selected, update};
use crate::{
	motion::scroll,
	settings::{ink, muted},
};

pub(super) fn action(name: impl Into<String>, f: impl Fn() + 'static) -> ButtonElement {
	let name = name.into();
	button()
		.accessibility_label(name.clone())
		.min_h(px(28.))
		.px(px(10.))
		.py(px(5.))
		.rounded(px(7.))
		.cursor_pointer()
		.bg(rgba(0x8792a21f))
		.hover(|s| s.bg(rgba(0x8792a23d)))
		.focus_visible(|s| s.bg(rgba(0xe49a704d)))
		.on_press(f)
		.child(label(name).text_color(|| rgb(ink())))
}

pub(super) fn label(s: impl Into<String>) -> Text {
	text(s.into()).text_size(px(12.)).line_height(px(18.)).text_color(|| rgb(muted()))
}
pub(super) fn row() -> View {
	view().flex_wrap().flex_row().gap(px(6.)).items_center()
}
fn surface(content: View) -> View {
	view().w_full().max_w(px(880.)).self_center().mb(px(7.)).px(px(8.)).child(
		scroll()
			.max_h(move || px((nsh_core::prelude::window().height.0 * 0.38).clamp(136., 360.)))
			.child(
				view()
					.rounded(px(12.))
					.border_1()
					.border_color(rgba(0x8792a238))
					.p(px(12.))
					.child(content),
			),
	)
}

pub(crate) fn panel(client: Client) -> impl IntoElement {
	let state = client.prompt;
	let active = computed(move || current(client).map(|d| d.review_token.clone()));
	let available = computed(move || {
		client.book.edits.with(|drafts| {
			drafts
				.iter()
				.filter(|(_, d)| selected(client, d.work_id.as_str(), d.thread_id.as_str()))
				.map(|(id, d)| (id.clone(), d.pending_send.is_some() || d.handback_pending))
				.collect::<Vec<_>>()
		})
	});
	dynamic(move || {
		if active.get().is_some() {
			state.revision.get();
			let draft = nsh_core::prelude::untracked(move || current(client))?;
			return Some(surface(editor(client, draft)));
		}
		let mut saved = row();
		let choices = available.get();
		if choices.is_empty() {
			return state
				.pending
				.with(|target| {
					target.as_ref().is_some_and(|message| {
						selected(client, message.work.as_str(), message.thread.as_str())
					})
				})
				.then(|| surface(saved.child(label("Checking history…"))));
		}
		for (i, (id, unresolved)) in choices.iter().enumerate() {
			let mut name = if *unresolved {
				"Review unfinished edit".to_owned()
			} else {
				"Resume edited draft".into()
			};
			if choices.len() > 1 {
				name = format!("{name} ({})", i + 1);
			}
			let id = id.clone();
			saved = saved.child(
				action(name, move || state.show(Some(id.clone()), None)).disabled(state.busy),
			);
		}
		Some(surface(saved))
	})
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice {
	Edit,
	History,
	Cancel,
	Remove(usize),
}

fn editor(client: Client, draft: Rc<Edit>) -> View {
	let state = client.prompt;
	let choice = signal(Choice::Edit);
	let composing = signal(false);
	let locked =
		draft.handback_pending || draft.confirmation_key.is_some() || draft.pending_send.is_some();
	let mut root = view().gap(px(7.)).child(
		row()
			.child(
				label("Edit message")
					.font_weight(FontWeight::SEMIBOLD)
					.text_color(|| rgb(ink()))
					.flex_1(),
			)
			.child(
				action("Close", move || state.dismiss(client)).disabled(move || composing.get()),
			),
	);
	let mut autofocus = true;
	for (index, part) in draft.input.parts().iter().enumerate() {
		if part["type"] == "text" {
			if locked {
				root =
					root.child(label(part["text"].as_str().unwrap_or_default()).selectable(true));
			} else {
				root = root.child(field(client, index, composing, autofocus));
				autofocus = false;
			}
		} else {
			let name = part_name(part);
			let mut line = row().child(label(name.clone()).selectable(true).flex_1());
			if !locked {
				line = line.child(
					action(format!("Remove {name}…"), move || choice.set(Choice::Remove(index)))
						.disabled(state.busy),
				);
			}
			root = root.child(line);
		}
	}
	root.child(dynamic(move || state.status.get().map(|s| label(s).selectable(true)))).child(
		dynamic(move || {
			if state.busy.get() || composing.get() {
				return view();
			}
			match choice.get() {
				Choice::History => options(client, &draft, choice),
				Choice::Cancel => view()
					.gap(px(6.))
					.child(label(
						"Discard only this edited draft? Conversation history will stay as it is.",
					))
					.child(
						row()
							.child(task(client, "Discard draft", || Task::Discard))
							.child(back(choice)),
					),
				Choice::Edit => actions(client, &draft, choice),
				Choice::Remove(i) => remove(client, &draft.input, i, choice),
			}
		}),
	)
}

fn task(client: Client, title: &'static str, task: impl Fn() -> Task + 'static) -> ButtonElement {
	action(title, move || run(client, task(), current(client)))
		.disabled(move || client.busy.get() || client.prompt.busy.get())
}

fn back(choice: Signal<Choice>) -> ButtonElement {
	action("Cancel", move || choice.set(Choice::Edit))
}

fn actions(client: Client, d: &Edit, choice: Signal<Choice>) -> View {
	if d.pending_send.is_some() {
		return row().child(task(client, "Check delivery", || Task::Recover));
	}
	if d.handback_pending || d.confirmation_key.is_some() {
		return row().child(task(
			client,
			if d.fork.is_some() { "Check fork status" } else { "Check edit status" },
			|| Task::Recover,
		));
	}
	let mut panel = view().gap(px(6.));
	let mut controls = row();
	if d.receipt_id.is_some() {
		controls = controls.child(task(client, "Send edited message", || Task::Send));
	} else if let Some(count) = client.prompt.removed.get() {
		panel = panel.child(label(replacement_warning(count)).selectable(true));
		controls = controls.child(task(client, "Replace with draft", || Task::Apply(None)));
	} else {
		let message = Message::from(d);
		controls =
			controls.child(task(client, "Check history", move || Task::Read(message.clone())));
	}
	panel.child(
		controls
			.child(action("More options…", move || choice.set(Choice::History)))
			.child(action("Discard draft…", move || choice.set(Choice::Cancel))),
	)
}

fn replacement_warning(count: u32) -> String {
	let affected = match count {
		0 | 1 => "this message and its reply".into(),
		2 => "this message, its reply and the next turn".into(),
		_ => format!("this message, its reply and all {} later turns", count - 1),
	};
	format!("Replacing removes {affected}. File changes stay. Review the draft before sending.")
}

fn options(client: Client, d: &Edit, choice: Signal<Choice>) -> View {
	let mut panel = view().gap(px(6.));
	let mut controls = row();
	if d.receipt_id.is_none() && client.prompt.removed.get().is_some() {
		panel = panel
			.child(label("Fork before the message to edit a copy, or after the reply to continue. Closing a side chat discards it."))
			.child(row()
				.child(task(client, "Fork before input", || Task::Apply(Some(Boundary::BeforeInput))))
				.child(task(client, "Fork after turn", || Task::Apply(Some(Boundary::AfterTurn))))
				.child(task(client, "Side chat", || Task::Apply(Some(Boundary::TemporarySideChat)))));
		let message = Message::from(d);
		controls =
			controls.child(task(client, "Recheck history", move || Task::Read(message.clone())));
	}
	panel.child(
		controls
			.child(task(client, "Check edited message", || Task::Check))
			.child(action("Back", move || choice.set(Choice::Edit))),
	)
}

fn field(client: Client, index: usize, composing: Signal<bool>, focus: bool) -> impl IntoElement {
	let state = client.prompt;
	let original = move || {
		current(client)
			.and_then(|d| d.input.parts().get(index)?.get("text")?.as_str().map(str::to_owned))
			.unwrap_or_default()
	};
	let value = signal(nsh_core::prelude::untracked(original));
	input()
		.label("Edited message")
		.auto_focus(focus)
		.auto_correct(false)
		.multiline(true)
		.min_h(px(48.))
		.max_h(px(146.))
		.p(px(8.))
		.text_size(px(12.5))
		.font_family(crate::settings::font_family)
		.line_height(px(20.))
		.text_color(|| rgb(ink()))
		.rounded(px(7.))
		.bg(rgba(0x8087971a))
		.value(value)
		.on_composition_change(move |e: &Composition| composing.set(e.composing))
		.on_change(move |new: &str| {
			let Some(draft) = current(client) else { return };
			let before = original();
			if before == new {
				return;
			}
			if state.busy.get_untracked() {
				value.set(before);
				return;
			}
			let mut edit = (*draft).clone();
			let (range, replacement) = change(&before, new);
			if let Err(message) = edit.input.replace_text(index, range, replacement) {
				value.set(before);
				state.error(message);
				state.revision.update(|v| *v += 1);
				return;
			}
			value.set(new.into());
			update(client, edit);
		})
}

fn change<'a>(before: &str, after: &'a str) -> (Range<usize>, &'a str) {
	let start: usize = before
		.chars()
		.zip(after.chars())
		.take_while(|(a, b)| a == b)
		.map(|(c, _)| c.len_utf8())
		.sum();
	let end: usize = before[start..]
		.chars()
		.rev()
		.zip(after[start..].chars().rev())
		.take_while(|(a, b)| a == b)
		.map(|(c, _)| c.len_utf8())
		.sum();
	(start..before.len() - end, &after[start..after.len() - end])
}

fn part_name(part: &serde_json::Value) -> String {
	let kind = match part["type"].as_str() {
		Some("localImage" | "image") => "Image",
		Some("localAudio" | "audio") => "Audio",
		Some("mention") => "Reference",
		Some("skill") => "Skill",
		_ => "Attachment",
	};
	let title = part["name"]
		.as_str()
		.or_else(|| std::path::Path::new(part["path"].as_str()?).file_name()?.to_str());
	title.map_or_else(
		|| kind.to_owned(),
		|s| format!("{kind}: {}", s.chars().take(64).collect::<String>()),
	)
}

fn remove(client: Client, input: &PromptDraft, index: usize, choice: Signal<Choice>) -> View {
	let selected = signal(Vec::<(usize, usize)>::new());
	let mut root =
		view().gap(px(6.)).child(label("Select related references to remove. Other text stays."));
	for (i, part) in input.parts().iter().enumerate() {
		let (Some(text), Some(markers)) = (part["text"].as_str(), part["text_elements"].as_array())
		else {
			continue;
		};
		for (j, marker) in markers.iter().enumerate() {
			let range = &marker["byteRange"];
			let (Some(start), Some(end)) = (range["start"].as_u64(), range["end"].as_u64()) else {
				continue;
			};
			let Some(s) = text.get(start as usize..end as usize) else { continue };
			let title = format!("Reference {}: {}", j + 1, s.chars().take(72).collect::<String>());
			root = root.child(dynamic(move || {
				let checked = selected.with(|v| v.contains(&(i, j)));
				let title = if checked { format!("✓ {title}") } else { title.clone() };
				action(title, move || {
					selected.update(|v| {
						if checked {
							v.retain(|pair| *pair != (i, j));
						} else {
							v.push((i, j));
						}
					})
				})
			}));
		}
	}
	root.child(
		row()
			.child(action("Remove selected input and references", move || {
				let Some(draft) = current(client) else { return };
				let mut edit = (*draft).clone();
				match edit.input.remove_bound_part(index, &selected.get_untracked()) {
					Err(message) => client.prompt.error(message),
					Ok(()) => {
						client.prompt.revision.update(|v| *v += 1);
						update(client, edit);
					},
				}
			}))
			.child(back(choice)),
	)
}

#[cfg(test)]
mod tests {
	use super::*;
	use serde_json::json;
	#[test]
	fn an_edit_preserves_bound_unicode_text_and_other_parts() {
		let original = "看 📎\n#sea 海潮";
		let start = original.find('#').unwrap();
		let extra = json!({"type":"mention","name":"Sea","path":"app://sea"});
		let mut draft=PromptDraft::new(vec![json!({"type":"text","text":original,"text_elements":[{"byteRange":{"start":start,"end":start+4},"placeholder":"#sea"}]}),extra.clone()]).unwrap();
		let modified = "再看 🧭\n#sea 海潮";
		let (range, replacement) = change(original, modified);
		draft.replace_text(0, range, replacement).unwrap();
		assert_eq!(draft.parts()[0]["text"], modified);
		assert_eq!(
			draft.parts()[0]["text_elements"][0]["byteRange"]["start"],
			modified.find('#').unwrap()
		);
		assert_eq!(draft.parts()[1], extra);
		let (range, replacement) = change(modified, "再看 🧭\n#saa 海潮");
		assert!(draft.replace_text(0, range, replacement).is_err());
		assert_eq!(draft.parts()[0]["text"], modified);
	}
	#[test]
	fn replacement_warns_about_the_exact_history_loss_before_sending() {
		for (count, loss) in [(1, "its reply."), (2, "the next turn."), (5, "all 4 later turns.")] {
			let warning = super::replacement_warning(count);
			assert!(warning.contains(loss));
			assert!(warning.contains("File changes stay."));
			assert!(warning.contains("before sending."));
		}
	}
}
