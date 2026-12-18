//! Review provider findings before an explicit, source-bound continuation.
use gpui::{AnyElement, KeyDownEvent};

#[cfg(test)]
use crate::shell::agent_surface::{
	AgentDispatchStateDto, AgentSnapshotDto, AgentSnapshotResult, AgentWorkStatusDto,
};
use crate::{
	shell::agent_surface::{
		self, AgentActionDto, AgentHistoryResult, AgentSurface, AgentWorkItemDto, Context,
		EntityId, InteractiveElement, IntoElement, ParentElement, Role, StatefulInteractiveElement,
		Styled,
	},
	ui_theme,
};
use decodex_protocol::WireText;

impl AgentSurface {
	fn acknowledge_misalignment(&mut self, work: &str, digest: &str, cx: &mut Context<Self>) {
		let Some((owner, AgentHistoryResult::Available { misalignment: Some(review), .. })) =
			&self.history
		else {
			return;
		};

		if owner != work
			|| review.review_id != digest
			|| self.misalignment_reviewed.as_ref() != Some(&(work.into(), digest.into()))
			|| review.explanation.is_none()
			|| review.continuation.is_none()
		{
			return;
		}

		let (Ok(work_id), Ok(review_id)) = (EntityId::new(work), WireText::new(digest)) else {
			return;
		};

		self.execute(AgentActionDto::ContinueMisalignment { work_id, review_id }, None, cx);
	}

	pub(super) fn misalignment_panel(
		&self,
		work: &AgentWorkItemDto,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let Some((owner, AgentHistoryResult::Available { misalignment: Some(review), .. })) =
			&self.history
		else {
			return gpui::div().into_any_element();
		};

		if owner != &work.id {
			return gpui::div().into_any_element();
		}

		let identity = (work.id.clone(), review.review_id.clone());
		let mut panel = gpui::div()
			.p_3()
			.rounded(gpui::px(8.0))
			.border_1()
			.border_color(ui_theme::rgba(0xffffff30))
			.flex()
			.flex_col()
			.gap_3()
			.child("Conversation paused")
			.child(agent_surface::muted(
				"Codex could not verify that your instructions were followed. Review before continuing.",
			));

		if self.misalignment_reviewed.as_ref() != Some(&identity) {
			let keyboard_identity = identity.clone();

			return panel
				.child(
					gpui::div()
						.id("misalignment-review")
						.debug_selector(|| "misalignment-review".into())
						.role(Role::Button)
						.tab_index(0)
						.aria_label("Review findings")
						.p_2()
						.cursor_pointer()
						.on_click(cx.listener(move |s, _, _, cx| {
							s.misalignment_reviewed = Some(identity.clone());

							cx.notify();
						}))
						.on_key_down(cx.listener(move |s, event: &KeyDownEvent, _, cx| {
							if matches!(event.keystroke.key.as_str(), "enter" | "space") {
								s.misalignment_reviewed = Some(keyboard_identity.clone());

								cx.stop_propagation();
								cx.notify();
							}
						}))
						.child("Review findings"),
				)
				.into_any_element();
		}

		if let Some(message) = &review.continuation {
			panel = panel.child("Continuation request (quoted)").child(format!("{message:?}"));
		}

		panel = panel.child(
			review
				.explanation
				.clone()
				.unwrap_or_else(|| "Findings unavailable. Open another conversation.".into()),
		);

		if review.explanation.is_some() && review.continuation.is_some() {
			let owner = work.id.clone();
			let digest = review.review_id.clone();
			let keyboard_owner = owner.clone();
			let keyboard_digest = digest.clone();

			panel = panel.child(
				gpui::div()
					.id("misalignment-continue")
					.debug_selector(|| "misalignment-continue".into())
					.role(Role::Button)
					.tab_index(0)
					.aria_label("Acknowledge findings and continue")
					.p_2()
					.cursor_pointer()
					.on_click(cx.listener(move |s, _, _, cx| {
						s.acknowledge_misalignment(&owner, &digest, cx)
					}))
					.on_key_down(cx.listener(move |s, event: &KeyDownEvent, _, cx| {
						if matches!(event.keystroke.key.as_str(), "enter" | "space") {
							s.acknowledge_misalignment(&keyboard_owner, &keyboard_digest, cx);
							cx.stop_propagation();
						}
					}))
					.child("Acknowledge findings and continue"),
			);
		}

		panel.into_any_element()
	}
}

#[cfg(test)]
mod tests {

	#[cfg(test)]
	use crate::shell::agent_surface::misalignment::{
		AgentDispatchStateDto, AgentSnapshotDto, AgentSnapshotResult, AgentWorkStatusDto,
	};
	use crate::{
		shell::agent_surface::misalignment::{AgentHistoryResult, AgentSurface, AgentWorkItemDto},
		ui_frame,
	};

	#[gpui::test]
	fn review_requires_second_click_and_stale_findings_cannot_continue(
		cx: &mut gpui::TestAppContext,
	) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |s, _| {
			s.apply_result(Ok(AgentSnapshotResult::Available(misalignment_snapshot())));

			s.history = Some((
				"root".into(),
				AgentHistoryResult::Available {
					questions: vec![],
					expired_question_ids: Vec::new(),
					missing_folder: None,
					questions_truncated: false,
					questions_recovering: false,
					misalignment: Some(Box::new(decodex_protocol::AgentMisalignmentDto {
						review_id: "review-one".into(),
						explanation: Some("Please review the scope.".into()),
						continuation: Some("Continue with clarified scope.".into()),
					})),
					usage: None,
					entries: vec![],
					has_more: false,
					next_before: None,
					live: vec![],
				},
			));

			s.feedback.clear();
		});

		visual.update(|window, cx| {
			window.resize(gpui::size(gpui::px(1_180.0), gpui::px(1_200.0)));

			ui_frame::draw_frame(window, cx);
		});

		assert!(visual.debug_bounds("misalignment-continue").is_none());

		let bounds = visual.debug_bounds("misalignment-review").expect("review entry");

		visual.simulate_click(bounds.center(), gpui::Modifiers::default());
		surface.update(visual, |s, _| {
			assert!(s.feedback.is_empty());
			assert!(s.submission.command.is_none());
		});
		visual.update(|window, cx| {
			ui_frame::draw_frame(window, cx);
		});

		let bounds = visual.debug_bounds("misalignment-continue").expect("explicit continuation");

		visual.simulate_click(bounds.center(), gpui::Modifiers::default());

		surface.update(visual, |s, cx| {
			assert_eq!(s.feedback.message, "No service profile is configured.");

			s.feedback.clear();

			if let Some((_, AgentHistoryResult::Available { misalignment: Some(review), .. })) =
				&mut s.history
			{
				review.continuation = None;
			}

			s.acknowledge_misalignment("root", "review-one", cx);

			assert!(s.feedback.is_empty());

			cx.notify();
		});

		visual.update(|window, cx| {
			ui_frame::draw_frame(window, cx);
		});

		assert!(visual.debug_bounds("misalignment-continue").is_none());

		surface.update(visual, |s, cx| {
			if let Some((_, AgentHistoryResult::Available { misalignment: Some(review), .. })) =
				&mut s.history
			{
				review.review_id = "review-two".into();
			}

			s.acknowledge_misalignment("root", "review-one", cx);

			assert!(s.feedback.is_empty());

			cx.notify();
		});

		visual.update(|window, cx| {
			ui_frame::draw_frame(window, cx);
		});

		assert!(visual.debug_bounds("misalignment-continue").is_none());
		assert!(visual.debug_bounds("misalignment-review").is_some());
	}

	fn misalignment_snapshot() -> AgentSnapshotDto {
		AgentSnapshotDto {
			agents: Default::default(),
			assistant: Default::default(),
			guardian: Default::default(),
			portfolio: Default::default(),
			archived_work_ids: Default::default(),
			side_chat_sources: Default::default(),
			agent_slots: Default::default(),
			conversation_titles: Default::default(),
			assignment_previews: Default::default(),
			context_references: vec![],
			connection_initializing: false,
			runtime_source: None,
			projects: vec![],
			dependencies: vec![],
			pending_events: vec![],
			work_items: vec![AgentWorkItemDto {
				id: "root".into(),
				parent_goal_id: None,
				kind: decodex_protocol::AgentWorkKindDto::Goal,
				title: "Agent".into(),
				codex_thread_id: Some("thread".into()),
				active_turn_id: None,
				dispatch_state: AgentDispatchStateDto::Idle,
				status: AgentWorkStatusDto::Open,
				next_check_at_micros: None,
				created_at_micros: 1,
				updated_at_micros: 1,
			}],
		}
	}
}
