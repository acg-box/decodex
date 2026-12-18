//! Find retained attached conversations through the existing branch and navigation owners.
#[path = "agent_side_chat_question.rs"] mod questions;
#[path = "agent_conversation_tabs.rs"] mod tabs;
use std::cell::RefCell;

use gpui::{AnyElement, ScrollHandle};
use tokio::runtime::Builder;

use crate::{
	shell::agent_surface::{
		AgentClient, AgentSnapshotDto, AgentSurface, Context, EntityId, IntoElement, ParentElement,
		Styled, Task,
	},
	ui_theme,
};
use decodex_protocol::{
	AgentActionDto, AgentDispatchStateDto, AgentWorkItemDto, AttachedBranchesResult,
	PromptForkBoundary, PromptForkPhase, PromptForkStatus,
};

#[derive(Default)]
pub(super) struct Panel {
	expanded: bool,
	scroll: ScrollHandle,
	visible_tab: RefCell<Option<String>>,
	lookup_for: Option<(String, Option<String>)>,
	owner: Option<(String, EntityId)>,
	result: Option<AttachedBranchesResult>,
	task: Option<Task<()>>,
	epoch: u64,
}

impl AgentSurface {
	pub(super) fn invalidate_attached_branches(&mut self, next: &AgentSnapshotDto) {
		if self.workspace.attached.owner.as_ref().is_some_and(|(work, source)| {
			next.runtime_source.as_ref() != Some(source)
				|| self
					.snapshot
					.as_ref()
					.is_some_and(|s| s.side_chat_sources != next.side_chat_sources)
				|| !next.work_items.iter().any(|w| {
					&w.id == work
						&& self
							.snapshot
							.as_ref()
							.and_then(|s| s.work_items.iter().find(|old| &old.id == work))
							.is_some_and(|old| old.codex_thread_id == w.codex_thread_id)
				})
		}) {
			self.reset_attached_branches();
		}
	}

	pub(super) fn reset_attached_branches(&mut self) {
		self.workspace.attached =
			Panel { epoch: self.workspace.attached.epoch.wrapping_add(1), ..Default::default() };
	}

	pub(super) fn load_attached_branches(&mut self, work: &str, cx: &mut Context<Self>) {
		let (Some(profile), Some(source)) =
			(self.profile.clone(), self.snapshot.as_ref().and_then(|s| s.runtime_source.clone()))
		else {
			return;
		};

		if self.native_agents.selected.is_some()
			|| (self.workspace.attached.task.is_some()
				&& self.workspace.attached.owner.as_ref().is_some_and(|(owner, _)| owner == work))
		{
			return;
		}

		let Ok(owner) = EntityId::new(work) else {
			return;
		};
		let expanded = self.workspace.attached.expanded
			&& self.workspace.attached.owner.as_ref().is_some_and(|(owner, _)| owner == work);

		self.reset_attached_branches();

		self.workspace.attached.expanded = expanded;

		let key = (work.to_owned(), source);

		self.workspace.attached.owner = Some(key.clone());
		self.workspace.attached.lookup_for = self
			.selected
			.as_ref()
			.and_then(|id| self.conversation_record(id))
			.map(|work| (work.id.clone(), work.codex_thread_id.clone()));

		let epoch = self.workspace.attached.epoch;
		let read = cx.background_executor().spawn(async move {
			let Ok(runtime) = Builder::new_current_thread().enable_all().build() else {
				return AttachedBranchesResult::Unavailable;
			};

			runtime
				.block_on(AgentClient::new(profile).attached_branches(owner))
				.unwrap_or(AttachedBranchesResult::Unavailable)
		});

		self.workspace.attached.task = Some(cx.spawn(async move |surface, cx| {
			let result = read.await;
			let _ = surface.update(cx, |s, cx| {
				if s.workspace.attached.epoch == epoch
					&& s.workspace.attached.owner.as_ref() == Some(&key)
					&& s.snapshot.as_ref().and_then(|v| v.runtime_source.as_ref()) == Some(&key.1)
				{
					s.workspace.attached.task = None;
					s.workspace.attached.result = Some(result);

					cx.notify();
				}
			});
		}));

		cx.notify();
	}

	pub(super) fn attached_branches_panel(&self, work: &str, cx: &mut Context<Self>) -> AnyElement {
		if self.native_agents.selected.is_some() {
			return gpui::div().into_any_element();
		}

		let opened = self.workspace.attached.expanded
			&& self.workspace.attached.owner.as_ref().is_some_and(|(owner, source)| {
				owner == work
					&& self.snapshot.as_ref().and_then(|s| s.runtime_source.as_ref())
						== Some(source)
			});
		let owner = work.to_owned();
		let mut panel = gpui::div().flex().flex_col().gap_2().child(self.workspace_action(
			"attached-branches-toggle".into(),
			"Side chats".into(),
			move |s, cx| {
				if opened {
					s.workspace.attached.expanded = false;

					cx.notify();
				} else {
					s.load_attached_branches(&owner, cx);

					s.workspace.attached.expanded = true;
				}
			},
			cx,
		));

		if !opened {
			return panel.into_any_element();
		}

		panel = panel.child(ui_theme::settings_description(
			"Reopen hidden tabs from Side chats. Restore archived Side chats from Archived.",
		));

		match &self.workspace.attached.result {
			Some(AttachedBranchesResult::Available { branches, truncated }) => {
				if branches.is_empty() {
					panel = panel.child("No recorded side chats.");
				}

				for branch in branches {
					panel = panel.child(self.attached_branch_row(branch, cx));
				}

				if *truncated {
					panel = panel.child("Showing the newest 100 side chats.");
				}
			},
			Some(AttachedBranchesResult::Unavailable) =>
				panel = panel.child("Could not load side chats. Refresh the list."),
			None => panel = panel.child("Reading side chats…"),
		}

		if self.workspace.attached.task.is_none() {
			let owner = work.to_owned();

			panel = panel.child(self.workspace_action(
				"attached-branches-refresh".into(),
				"Refresh".into(),
				move |s, cx| {
					s.refresh(cx);
					s.load_attached_branches(&owner, cx);
				},
				cx,
			));
		}

		panel.into_any_element()
	}

	fn attached_branch_target(&self, branch: &PromptForkStatus) -> Option<&AgentWorkItemDto> {
		let snapshot = self.snapshot.as_ref()?;
		let (owner, runtime) = self.workspace.attached.owner.as_ref()?;
		let source = snapshot.work_items.iter().find(|work| &work.id == owner)?;

		if self
			.selected
			.as_deref()
			.and_then(|selected| self.workspace.attached.family_root(selected, snapshot))
			!= Some(owner.as_str())
			|| snapshot.runtime_source.as_ref() != Some(runtime)
			|| branch.work_id.as_str() != owner
			|| source.codex_thread_id.as_deref() != Some(branch.thread_id.as_str())
			|| branch.phase != PromptForkPhase::Forked
		{
			return None;
		}

		let thread = branch.target_thread_id.as_ref()?;

		snapshot.work_items.iter().find(|work| {
			work.id == branch.target_work_id.as_str()
				&& work.codex_thread_id.as_deref() == Some(thread.as_str())
				&& !snapshot.archived_work_ids.contains(&work.id)
		})
	}

	fn attached_branch_archive_action(&self, branch: &PromptForkStatus) -> Option<AgentActionDto> {
		let target = self.attached_branch_target(branch)?;

		if branch.boundary != PromptForkBoundary::AttachedAfterTurn
			|| target.active_turn_id.is_some()
			|| target.dispatch_state != AgentDispatchStateDto::Idle
		{
			return None;
		}

		Some(AgentActionDto::ArchiveConversation {
			work_id: branch.target_work_id.clone(),
			thread_id: branch.target_thread_id.clone()?,
		})
	}

	fn archive_attached_branch(&mut self, branch: &PromptForkStatus, cx: &mut Context<Self>) {
		if let Some(action) = self.attached_branch_archive_action(branch) {
			let id = branch.target_work_id.as_str();

			self.submit_conversation_mutation(id, &format!("attached-branch-{id}"), action, cx);
		}
	}

	fn attached_branch_row(&self, branch: &PromptForkStatus, cx: &mut Context<Self>) -> AnyElement {
		let target = self.attached_branch_target(branch);
		let id = branch.target_work_id.as_str();
		let feedback = self.navigation_feedback(&format!("attached-branch-{id}"), target.is_none());
		let mut row = gpui::div().flex().flex_col().gap_1().child(
			target.map_or_else(|| "Side chat".to_owned(), |work| self.conversation_label(work)),
		);

		if branch.boundary == PromptForkBoundary::TemporarySideChat {
			row = row
				.child(ui_theme::settings_description("Temporary. Closing its tab discards it."));
		}
		if target.is_some() {
			let expected = branch.clone();
			let mut actions = ui_theme::spaced_actions().child(self.workspace_action(
				format!("attached-branch-open-{id}"),
				"Open".into(),
				move |s, cx| {
					if s.attached_branch_target(&expected).is_some() {
						s.open_page(expected.target_work_id.as_str(), cx);
					}
				},
				cx,
			));

			if branch.boundary == PromptForkBoundary::AttachedAfterTurn {
				let idle = self.attached_branch_archive_action(branch).is_some();
				let pending = self.conversation_mutation_pending();
				let enabled = idle && !pending;
				let saved = branch.clone();

				actions = actions.child(self.workspace_action_with_availability(
					format!("attached-branch-archive-{id}"),
					"Archive".into(),
					enabled,
					move |s, cx| s.archive_attached_branch(&saved, cx),
					cx,
				));

				if !idle {
					row = row.child(ui_theme::settings_description(
						"Archive is available when this Side chat is idle.",
					));
				}
			}

			row = row.child(actions);
		} else if feedback.is_none() {
			row = row.child(match branch.phase {
				PromptForkPhase::Uncertain =>
					"This side chat may already exist. Keep this entry to avoid a duplicate.",
				PromptForkPhase::Acknowledged =>
					"Use the saved side chat entry to recover its history.",
				PromptForkPhase::Rejected =>
					"Could not create the side chat. Your original conversation is unchanged.",
				PromptForkPhase::Forked =>
					"Side chat unavailable. If it was archived, restore it from Archived.",
			});
		}

		row.children(feedback).into_any_element()
	}
}

#[cfg(test)]
mod tests {
	use std::{
		thread,
		time::{Duration, Instant},
	};

	use futures_util::StreamExt as _;
	use gpui::{AppContext as _, Context, Entity, IntoElement, Render, TestAppContext, Window};
	use tokio_tungstenite::tungstenite::Message;

	use crate::shell::agent_surface::{AgentSurface, attached_branches::Panel, wire_test_support};
	use decodex_protocol::{
		AgentActionDto, AgentDispatchStateDto, AttachedBranchesResult, ClientMessage,
		CommandPayload, EntityId, PromptForkBoundary, PromptForkPhase, PromptForkStatus, WireText,
	};

	struct View {
		surface: Entity<AgentSurface>,
	}
	impl Render for View {
		fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
			self.surface.update(cx, |s, cx| s.attached_branches_panel("agent", cx))
		}
	}

	fn attached_view(cx: &mut Context<View>) -> View {
		let surface = cx.new(AgentSurface::new);

		cx.observe(&surface, |_, _, cx| cx.notify()).detach();

		surface.update(cx, |s, cx| {
			s.visual_workspace_fixture(cx);
			s.visual_workbench_page("workbench", cx);

			s.selected = Some("agent".into());

			let snapshot = s.snapshot.as_mut().unwrap();
			let source = snapshot.work_items.iter().find(|w| w.id == "agent").unwrap().clone();
			let mut target = source.clone();

			target.id = "branch".into();
			target.parent_goal_id = Some(source.id.clone());
			target.codex_thread_id = Some("branch-native".into());
			target.dispatch_state = AgentDispatchStateDto::Idle;
			target.active_turn_id = None;

			snapshot.work_items.push(target);
			snapshot.side_chat_sources.insert("branch".into(), source.id.clone());

			let runtime = EntityId::new("runtime-source").unwrap();

			snapshot.runtime_source = Some(runtime.clone());
			s.workspace.attached = Panel {
				expanded: true,
				owner: Some((source.id.clone(), runtime)),
				result: Some(AttachedBranchesResult::Available {
					branches: vec![PromptForkStatus {
						model_provider: None,
						work_id: EntityId::new(source.id).unwrap(),
						thread_id: WireText::new(source.codex_thread_id.unwrap()).unwrap(),
						review_token: WireText::new("a".repeat(64)).unwrap(),
						target_work_id: EntityId::new("branch").unwrap(),
						target_thread_id: Some(WireText::new("branch-native").unwrap()),
						boundary: PromptForkBoundary::AttachedAfterTurn,
						phase: PromptForkPhase::Forked,
						edit_receipt_id: None,
					}],
					truncated: false,
				}),
				..Default::default()
			};

			s.composer.update(cx, |input, cx| input.set_content("Keep the source draft", cx));
		});

		View { surface }
	}

	#[gpui::test]
	fn attached_branch_navigation_keeps_the_source_draft_and_requires_current_identity(
		cx: &mut TestAppContext,
	) {
		let (view, visual) = cx.add_window_view(|_, cx| attached_view(cx));

		visual.simulate_resize(gpui::size(gpui::px(700.), gpui::px(500.)));
		visual.update(crate::ui_frame::draw_frame);

		let open =
			visual.debug_bounds("attached-branch-open-branch").expect("open retained branch");
		let surface = view.read_with(visual, |v, _| v.surface.clone());
		let (owner, result) = surface.read_with(visual, |s, _| {
			(s.workspace.attached.owner.clone(), s.workspace.attached.result.clone())
		});

		visual.simulate_click(open.center(), Default::default());

		surface.update(visual, |s, cx| {
			assert_eq!(s.selected.as_deref(), Some("branch"));
			assert!(s.submission.waiting.is_none());

			let Some(AttachedBranchesResult::Available { branches, .. }) =
				&s.workspace.attached.result
			else {
				panic!("verified side chat family");
			};

			assert!(s.attached_branch_archive_action(&branches[0]).is_some());

			s.open_page("agent", cx);

			assert_eq!(s.composer.read(cx).content(), "Keep the source draft");

			s.workspace.attached = Panel { owner, result, expanded: true, ..Default::default() };

			set_phase(&mut s.workspace.attached, PromptForkPhase::Uncertain);

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_frame);

		assert!(visual.debug_bounds("attached-branch-open-branch").is_none());

		surface.update(visual, |s, cx| {
			set_phase(&mut s.workspace.attached, PromptForkPhase::Forked);

			s.snapshot
				.as_mut()
				.unwrap()
				.work_items
				.iter_mut()
				.find(|w| w.id == "branch")
				.unwrap()
				.codex_thread_id = Some("replacement-native".into());

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_frame);

		assert!(visual.debug_bounds("attached-branch-open-branch").is_none());

		surface.update(visual, |s, cx| {
			let mut next = s.snapshot.clone().unwrap();

			next.runtime_source = Some(EntityId::new("replacement-runtime").unwrap());

			s.invalidate_attached_branches(&next);

			assert!(s.workspace.attached.result.is_none());
			assert_eq!(s.composer.read(cx).content(), "Keep the source draft");

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_frame);

		assert!(visual.debug_bounds("attached-branch-open-branch").is_none());
	}

	#[gpui::test]
	fn saved_side_chat_archive_sends_exact_idle_branch_and_keeps_source_draft(
		cx: &mut TestAppContext,
	) {
		cx.background_executor.allow_parking();

		let (view, visual) = cx.add_window_view(|_, cx| attached_view(cx));
		let surface = view.read_with(visual, |v, _| v.surface.clone());
		let (_root, profile, server) = wire_test_support::fixture(|listener| async move {
			let mut socket = wire_test_support::accept(&listener).await;
			let Message::Text(text) = socket.next().await.unwrap().unwrap() else {
				panic!("archive request")
			};
			let ClientMessage::Command(command) = serde_json::from_str(&text).unwrap() else {
				panic!("archive command")
			};
			let CommandPayload::Agent { action } = command.payload else { panic!("Agent action") };

			assert!(matches!(*action, AgentActionDto::ArchiveConversation { work_id, thread_id }
				if work_id.as_str() == "branch" && thread_id.as_str() == "branch-native"));

			// Losing the response leaves a row-local notice and does not repeat the request.
			socket.close(None).await.unwrap();
		});

		surface.update(visual, |s, cx| {
			s.profile = Some(profile);
			s.snapshot
				.as_mut()
				.unwrap()
				.work_items
				.iter_mut()
				.find(|work| work.id == "branch")
				.unwrap()
				.active_turn_id = Some("running".into());

			cx.notify();
		});

		visual.simulate_resize(gpui::size(gpui::px(700.), gpui::px(500.)));
		visual.update(crate::ui_frame::draw_frame);

		let button =
			visual.debug_bounds("attached-branch-archive-branch").expect("Archive Side chat");

		visual.simulate_click(button.center(), Default::default());

		surface.update(visual, |s, cx| {
			assert!(!s.conversation_mutation_pending(), "a running Side chat cannot be archived");

			s.snapshot
				.as_mut()
				.unwrap()
				.work_items
				.iter_mut()
				.find(|work| work.id == "branch")
				.unwrap()
				.active_turn_id = None;

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_frame);

		let button =
			visual.debug_bounds("attached-branch-archive-branch").expect("Archive idle Side chat");

		surface.read_with(visual, |s, _| {
			let Some(AttachedBranchesResult::Available { branches, .. }) =
				&s.workspace.attached.result
			else {
				panic!("saved Side chat")
			};

			assert!(s.attached_branch_archive_action(&branches[0]).is_some());
		});

		visual.simulate_click(button.center(), Default::default());

		let deadline = Instant::now() + Duration::from_secs(5);

		loop {
			visual.run_until_parked();

			if surface.read_with(visual, |s, _| {
				s.navigation_feedback("attached-branch-branch", true).is_some()
			}) {
				break;
			}

			assert!(Instant::now() < deadline, "archive did not report an unconfirmed response");

			thread::sleep(Duration::from_millis(5));
		}

		server.join().unwrap();
		visual.update(crate::ui_frame::draw_frame);

		assert!(visual.debug_bounds("navigation-feedback-attached-branch-branch").is_some());

		surface.read_with(visual, |s, cx| {
			assert_eq!(s.selected.as_deref(), Some("agent"));
			assert_eq!(s.composer.read(cx).content(), "Keep the source draft");
		});
	}

	fn set_phase(panel: &mut Panel, phase: PromptForkPhase) {
		let Some(AttachedBranchesResult::Available { branches, .. }) = &mut panel.result else {
			panic!("retained branches");
		};

		branches[0].phase = phase;
	}
}
