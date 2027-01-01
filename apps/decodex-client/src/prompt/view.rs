//! The native input remains structured. Plain text is changed only between exact marker boundaries.
use std::{ops::Range, path::Path, rc::Rc};

use nsh_base::ButtonElement;
use nsh_core::{
	element,
	prelude::{
		self, Accessible as _, ComponentBuilder as _, Composition, Element as _, FontWeight,
		IntoElement, ParentElement as _, Signal, Styled as _, Text, View,
	},
};
use serde_json::Value;

use crate::{
	motion,
	prompt::{self, Client, DesktopPromptEditDraft, Message, PromptForkBoundary, Task},
	settings::{self},
};
use decodex_protocol::PromptDraft;

#[derive(Clone, Copy, Eq, PartialEq)]
enum Choice {
	Edit,
	History,
	Cancel,
	Remove(usize),
}

pub(super) fn action(name: impl Into<String>, f: impl Fn() + 'static) -> ButtonElement {
	let name = name.into();

	nsh_base::button()
		.accessibility_label(name.clone())
		.min_h(prelude::px(28.))
		.px(prelude::px(10.))
		.py(prelude::px(5.))
		.rounded(prelude::px(7.))
		.cursor_pointer()
		.bg(prelude::rgba(0x8792a21f))
		.hover(|s| s.bg(prelude::rgba(0x8792a23d)))
		.focus_visible(|s| s.bg(prelude::rgba(0xe49a704d)))
		.on_press(f)
		.child(label(name).text_color(|| prelude::rgb(settings::ink())))
}

pub(super) fn label(s: impl Into<String>) -> Text {
	prelude::text(s.into())
		.text_size(prelude::px(12.))
		.line_height(prelude::px(18.))
		.text_color(|| prelude::rgb(settings::muted()))
}

pub(super) fn row() -> View {
	prelude::view().flex_wrap().flex_row().gap(prelude::px(6.)).items_center()
}

pub(crate) fn panel(client: Client) -> impl IntoElement {
	let state = client.prompt;
	let active = prelude::computed(move || prompt::current(client).map(|d| d.review_token.clone()));
	let available = prelude::computed(move || {
		client.book.edits.with(|drafts| {
			drafts
				.iter()
				.filter(|(_, d)| prompt::selected(client, d.work_id.as_str(), d.thread_id.as_str()))
				.map(|(id, d)| (id.clone(), d.pending_send.is_some() || d.handback_pending))
				.collect::<Vec<_>>()
		})
	});

	prelude::dynamic(move || {
		if active.get().is_some() {
			state.revision.get();

			let draft = prelude::untracked(move || prompt::current(client))?;

			return Some(surface(editor(client, draft)));
		}

		let mut saved = row();
		let choices = available.get();

		if choices.is_empty() {
			return state
				.pending
				.with(|target| {
					target.as_ref().is_some_and(|message| {
						prompt::selected(client, message.work.as_str(), message.thread.as_str())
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

fn surface(content: View) -> View {
	prelude::view()
		.w_full()
		.max_w(prelude::px(880.))
		.self_center()
		.mb(prelude::px(7.))
		.px(prelude::px(8.))
		.child(
			motion::scroll()
				.max_h(move || prelude::px((prelude::window().height.0 * 0.38).clamp(136., 360.)))
				.child(
					prelude::view()
						.rounded(prelude::px(12.))
						.border_1()
						.border_color(prelude::rgba(0x8792a238))
						.p(prelude::px(12.))
						.child(content),
				),
		)
}

fn editor(client: Client, draft: Rc<DesktopPromptEditDraft>) -> View {
	let state = client.prompt;
	let choice = prelude::signal(Choice::Edit);
	let composing = prelude::signal(false);
	let locked =
		draft.handback_pending || draft.confirmation_key.is_some() || draft.pending_send.is_some();
	let mut root = prelude::view().gap(prelude::px(7.)).child(
		row()
			.child(
				label("Edit message")
					.font_weight(FontWeight::SEMIBOLD)
					.text_color(|| prelude::rgb(settings::ink()))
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

	root.child(prelude::dynamic(move || state.status.get().map(|s| label(s).selectable(true))))
		.child(prelude::dynamic(move || {
			if state.busy.get() || composing.get() {
				return prelude::view();
			}

			match choice.get() {
				Choice::History => options(client, &draft, choice),
				Choice::Cancel => prelude::view()
					.gap(prelude::px(6.))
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
		}))
}

fn task(client: Client, title: &'static str, task: impl Fn() -> Task + 'static) -> ButtonElement {
	action(title, move || prompt::run(client, task(), prompt::current(client)))
		.disabled(move || client.busy.get() || client.prompt.busy.get())
}

fn back(choice: Signal<Choice>) -> ButtonElement {
	action("Cancel", move || choice.set(Choice::Edit))
}

fn actions(client: Client, d: &DesktopPromptEditDraft, choice: Signal<Choice>) -> View {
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

	let mut panel = prelude::view().gap(prelude::px(6.));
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

fn options(client: Client, d: &DesktopPromptEditDraft, choice: Signal<Choice>) -> View {
	let mut panel = prelude::view().gap(prelude::px(6.));
	let mut controls = row();

	if d.receipt_id.is_none() && client.prompt.removed.get().is_some() {
		panel = panel
			.child(label("Fork before the message to edit a copy, or after the reply to continue. Closing a side chat discards it."))
			.child(row()
				.child(task(client, "Fork before input", || Task::Apply(Some(PromptForkBoundary::BeforeInput))))
				.child(task(client, "Fork after turn", || Task::Apply(Some(PromptForkBoundary::AfterTurn))))
				.child(task(client, "Side chat", || Task::Apply(Some(PromptForkBoundary::TemporarySideChat)))));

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
		prompt::current(client)
			.and_then(|d| d.input.parts().get(index)?.get("text")?.as_str().map(str::to_owned))
			.unwrap_or_default()
	};
	let value = prelude::signal(prelude::untracked(original));

	element::input()
		.label("Edited message")
		.auto_focus(focus)
		.auto_correct(false)
		.multiline(true)
		.min_h(prelude::px(48.))
		.max_h(prelude::px(146.))
		.p(prelude::px(8.))
		.text_size(prelude::px(12.5))
		.font_family(crate::settings::font_family)
		.line_height(prelude::px(20.))
		.text_color(|| prelude::rgb(settings::ink()))
		.rounded(prelude::px(7.))
		.bg(prelude::rgba(0x8087971a))
		.value(value)
		.on_composition_change(move |e: &Composition| composing.set(e.composing))
		.on_change(move |new: &str| {
			let Some(draft) = prompt::current(client) else { return };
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

			prompt::update(client, edit);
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

fn part_name(part: &Value) -> String {
	let kind = match part["type"].as_str() {
		Some("localImage" | "image") => "Image",
		Some("localAudio" | "audio") => "Audio",
		Some("mention") => "Reference",
		Some("skill") => "Skill",
		_ => "Attachment",
	};
	let title =
		part["name"].as_str().or_else(|| Path::new(part["path"].as_str()?).file_name()?.to_str());

	title.map_or_else(
		|| kind.to_owned(),
		|s| format!("{kind}: {}", s.chars().take(64).collect::<String>()),
	)
}

fn remove(client: Client, input: &PromptDraft, index: usize, choice: Signal<Choice>) -> View {
	let selected = prelude::signal(Vec::<(usize, usize)>::new());
	let mut root = prelude::view()
		.gap(prelude::px(6.))
		.child(label("Select related references to remove. Other text stays."));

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

			root = root.child(prelude::dynamic(move || {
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
				let Some(draft) = prompt::current(client) else { return };
				let mut edit = (*draft).clone();

				match edit.input.remove_bound_part(index, &selected.get_untracked()) {
					Err(message) => client.prompt.error(message),
					Ok(()) => {
						client.prompt.revision.update(|v| *v += 1);

						prompt::update(client, edit);
					},
				}
			}))
			.child(back(choice)),
	)
}

#[cfg(test)]
mod tests {
	use crate::prompt::view::{self, PromptDraft};
	#[test]
	fn an_edit_preserves_bound_unicode_text_and_other_parts() {
		let original = "看 📎\n#sea 海潮";
		let start = original.find('#').unwrap();
		let extra = serde_json::json!({"type":"mention","name":"Sea","path":"app://sea"});
		let mut draft=PromptDraft::new(vec![serde_json::json!({"type":"text","text":original,"text_elements":[{"byteRange":{"start":start,"end":start+4},"placeholder":"#sea"}]}),extra.clone()]).unwrap();
		let modified = "再看 🧭\n#sea 海潮";
		let (range, replacement) = view::change(original, modified);

		draft.replace_text(0, range, replacement).unwrap();

		assert_eq!(draft.parts()[0]["text"], modified);
		assert_eq!(
			draft.parts()[0]["text_elements"][0]["byteRange"]["start"],
			modified.find('#').unwrap()
		);
		assert_eq!(draft.parts()[1], extra);

		let (range, replacement) = view::change(modified, "再看 🧭\n#saa 海潮");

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
