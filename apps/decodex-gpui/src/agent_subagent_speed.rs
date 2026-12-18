//! Draft an explicit native speed request for one subagent.
use crate::{
	session_settings,
	shell::agent_surface::work_board::workbench::collaboration::reader::{
		self, AgentSurface, Context, Div, InteractiveElement, KeyDownEvent, ParentElement,
		ReferencePage, SECONDARY, StatefulInteractiveElement, Styled, ui_theme,
	},
	ui_feedback::Feedback,
};
use decodex_protocol::ServiceTier;

impl AgentSurface {
	pub(in crate::shell::agent_surface) fn subagent_speed_work(&self) -> Option<&str> {
		let work = self.selected.as_deref()?;

		(self.native_agents.selected.is_none()
			&& self.selected_has_conversation_composer()
			&& self.visible_composer_owner().as_deref() == Some(work)
			&& self.composer_unavailable_reason().is_none())
		.then_some(work)
	}

	pub(in crate::shell::agent_surface) fn open_subagent_speed(&mut self, cx: &mut Context<Self>) {
		if let Some(work) = self.subagent_speed_work() {
			self.show_reference(ReferencePage::SubagentSpeed { work: work.to_owned() }, cx);
		}
	}

	pub(super) fn subagent_speed_reader(&self, work: &str, cx: &mut Context<Self>) -> Div {
		if self.subagent_speed_work() != Some(work) {
			return reader::empty_collaboration("This chat’s draft is unavailable.", None);
		}

		let detail = "Choose a speed for one new subagent. We’ll add the instruction to your draft for you to review and send with the subagent’s task.";

		reader::reading_body()
			.gap(gpui::px(8.))
			.child(gpui::div().text_color(ui_theme::rgb(SECONDARY)).child(detail))
			.children(
				[
					ServiceTier::standard(),
					ServiceTier::priority(),
					ServiceTier::new("ultrafast").expect("built-in service tier"),
				]
				.into_iter()
				.filter_map(|tier| {
					if !self.subagent_speed_supported(&tier, cx) {
						return None;
					}

					let work = work.to_owned();
					let button_id = format!("subagent-speed-{}", tier.as_str());
					let label =
						format!("Add {} instruction", session_settings::speed_label(tier.as_str()));
					let click_work = work.clone();
					let click_tier = tier.clone();

					Some(
						ui_theme::settings_button(button_id, label)
							.w_full()
							.justify_start()
							.on_click(cx.listener(move |surface, _, window, cx| {
								if surface.stage_subagent_speed(&click_work, &click_tier, cx) {
									surface.focus_message(window, cx);
								}
							}))
							.on_key_down(cx.listener(
								move |surface, event: &KeyDownEvent, window, cx| {
									if !event.is_held
										&& ["enter", "space"]
											.contains(&event.keystroke.key.as_str())
									{
										if surface.stage_subagent_speed(&work, &tier, cx) {
											surface.focus_message(window, cx);
										}

										cx.stop_propagation();
									}
								},
							)),
					)
				}),
			)
	}

	fn subagent_speed_supported(&self, tier: &ServiceTier, cx: &Context<Self>) -> bool {
		tier == &ServiceTier::standard()
			|| self
				.selected_model(cx)
				.is_some_and(|model| model.service_tiers.iter().any(|speed| &speed.id == tier))
	}

	fn stage_subagent_speed(
		&mut self,
		work: &str,
		tier: &ServiceTier,
		cx: &mut Context<Self>,
	) -> bool {
		if self.subagent_speed_work() != Some(work) || !self.subagent_speed_supported(tier, cx) {
			return false;
		}

		let instruction = subagent_speed_instruction(tier);

		if !self.composer.update(cx, |input, cx| {
			!input.is_composing() && input.append_recovered_text(&instruction, cx)
		}) {
			self.feedback =
				Feedback::error("Could not add the speed instruction. Your draft is still here.");

			cx.notify();

			return false;
		}

		self.save_draft_document(cx);
		self.previous_reference(cx);

		true
	}
}

fn subagent_speed_instruction(tier: &ServiceTier) -> String {
	let id = tier.as_str();
	let speed = session_settings::speed_label(id);

	format!(
		"Use {speed} speed (`service_tier` = `{id}`) for one new subagent working on this task."
	)
}
