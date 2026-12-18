//! Source-bound question actions open the existing native Side chat flow.
use std::rc::Rc;

use gpui::{
	AnyElement, App, Div, InteractiveElement as _, IntoElement as _, KeyDownEvent,
	ParentElement as _, Stateful, StatefulInteractiveElement as _, Window,
};

use crate::{
	composer_input::MAX_COMPOSER_BYTES,
	shell::{
		agent_surface::{AgentSurface, Context, selectable_text::AskSelection},
		workspace_symbols::{self, Symbol},
	},
	ui_feedback::Feedback,
	ui_motion::HoverHint as _,
	ui_theme,
};

impl AgentSurface {
	pub(in crate::shell::agent_surface) fn side_chat_selection_action(
		&self,
		cx: &mut Context<Self>,
	) -> Option<AskSelection> {
		if !self.can_start_side_chat() {
			return None;
		}

		let work = self.selected.clone()?;
		let source = self.snapshot.as_ref()?.runtime_source.clone();
		let thread = self.conversation_record(&work)?.codex_thread_id.clone()?;
		let owner = cx.entity().downgrade();

		Some(Rc::new(move |reference, _, cx| {
			let _ = owner.update(cx, |s, cx| {
				if s.selected.as_ref() != Some(&work)
					|| s.snapshot.as_ref().and_then(|snapshot| snapshot.runtime_source.as_ref())
						!= source.as_ref()
					|| s.conversation_record(&work).and_then(|work| work.codex_thread_id.as_ref())
						!= Some(&thread)
				{
					return;
				}

				s.start_side_chat(Some(reference), cx);
			});
		}))
	}

	pub(in crate::shell::agent_surface) fn side_chat_response_action(
		&self,
		text: &str,
		identity: &str,
		cx: &mut Context<Self>,
	) -> Option<AnyElement> {
		let ask = self.side_chat_selection_action(cx)?;
		let text = text.to_owned();
		let key = format!("ask-response-{identity}");

		Some(
			question_button(&key, move |window, cx| ask(text.clone(), window, cx))
				.into_any_element(),
		)
	}

	pub(in crate::shell::agent_surface) fn stage_side_chat_reference(
		&mut self,
		work: &str,
		reference: &str,
		cx: &mut Context<Self>,
	) {
		if self.selected.as_deref() != Some(work) || self.composer_manager.as_deref() != Some(work)
		{
			return;
		}

		let text = reference_draft(reference);

		if self.composer.update(cx, |input, cx| input.append_recovered_text(&text, cx)) {
			self.save_draft_document(cx);
		} else {
			self.feedback =
				Feedback::error("Could not add the passage. Your current draft is kept.");
		}

		#[cfg(all(target_os = "macos", not(test)))]
		self.focus_native_message(cx);
		cx.notify();
	}
}

fn reference_draft(reference: &str) -> String {
	let mut text = String::new();

	for line in reference.lines() {
		text.push_str("> ");
		text.push_str(line);
		text.push('\n');
	}

	// Keep room for the question within the ordinary composer limit.
	let limit = MAX_COMPOSER_BYTES / 2;

	if text.len() > limit {
		text.truncate(text.floor_char_boundary(limit));
		text.push_str("\n> … (excerpt)\n");
	}

	text.push('\n');

	text
}

fn question_button(key: &str, action: impl Fn(&mut Window, &mut App) + 'static) -> Stateful<Div> {
	let action = Rc::new(action);
	let keyboard = action.clone();

	ui_theme::inline_icon_button(key.to_owned(), "Ask in side chat")
		.hover_hint("Ask in side chat")
		.on_click(move |_, window, cx| {
			action(window, cx);

			cx.stop_propagation();
		})
		.on_key_down(move |event: &KeyDownEvent, window, cx| {
			if ["enter", "space"].contains(&event.keystroke.key.as_str()) {
				keyboard(window, cx);

				cx.stop_propagation();
			}
		})
		.child(workspace_symbols::icon(Symbol::AskSideChat))
}

#[cfg(test)]
#[path = "agent_side_chat_question_tests.rs"]
mod tests;
