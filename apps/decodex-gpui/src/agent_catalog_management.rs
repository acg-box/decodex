//! Selection and explicit management of conversations still owned by Codex.
use std::collections::BTreeSet;

use gpui::{
	AnyElement,
	prelude::{FluentBuilder as _, IntoElement as _, ParentElement as _, Styled as _},
};
use tokio::runtime::Builder;

use crate::{
	shell::agent_surface::thread_registration::{
		self, AgentClient, AgentCommandResponse, AgentSurface, Context, EntityId, IdempotencyKey,
		Mutation, NativeThreadCandidate, Panel, Source, Symbol,
		catalog_browser::{self, selection, selection::Selection},
	},
	ui_theme::{self, CONTROL_GROUP_HEIGHT},
};
use decodex_protocol::AgentActionDto;

#[derive(Default)]
pub(super) struct Batch {
	pub(super) selection: Selection,
	loading_all: bool,
	pub(super) confirm_delete: bool,
	running: bool,
	pub(super) feedback: Option<String>,
}
impl Batch {
	pub(super) fn heading_state(&self) -> &'static str {
		if self.confirm_delete {
			"confirm"
		} else if self.loading_all || self.running {
			"busy"
		} else if self.active() {
			"selection"
		} else {
			"browse"
		}
	}

	pub(super) fn active(&self) -> bool {
		self.selection.editing || self.running || self.loading_all
	}

	pub(super) fn reset_selection(&mut self) {
		self.selection = Default::default();
		self.loading_all = false;
		self.confirm_delete = false;
		self.feedback = None;
	}
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Operation {
	Archive,
	Delete,
}

impl AgentSurface {
	pub(super) fn activate_catalog_row(
		&mut self,
		row: &NativeThreadCandidate,
		manage: bool,
		wide: bool,
		extend: bool,
		cx: &mut Context<Self>,
	) {
		if manage
			&& (wide || self.workspace.registration.as_ref().is_some_and(|p| p.batch.active()))
		{
			self.toggle_catalog_row(&row.thread_id, extend, cx);
		} else {
			self.select_registration(Some(row.clone()), cx);
		}
	}

	pub(super) fn toggle_catalog_row(&mut self, id: &str, extend: bool, cx: &mut Context<Self>) {
		let Some(panel) = self.workspace.registration.as_mut() else { return };

		if !matches!(panel.source, Source::Codex) || panel.batch.running {
			return;
		}

		let rows = panel.candidates(self.snapshot.as_ref(), self.workspace.catalog_grouping);

		panel.batch.loading_all = false;
		panel.batch.confirm_delete = false;
		panel.batch.feedback = None;

		let Some(row) = rows.iter().find(|r| r.thread_id == id) else { return };

		panel.batch.selection.toggle(rows.iter().map(|r| r.thread_id.as_str()), id, extend);

		if !panel.batch.selection.ids.is_empty() {
			panel.selected = Some(row.clone());
		} else {
			panel.selected = None;
		}

		cx.notify();
	}

	pub(crate) fn dismiss_catalog_batch(&mut self, cx: &mut Context<Self>) -> bool {
		let Some(panel) = self.workspace.registration.as_mut() else { return false };

		if !panel.batch.active() {
			return false;
		}
		if !panel.batch.running {
			if panel.batch.confirm_delete {
				panel.batch.confirm_delete = false;
			} else {
				panel.batch.reset_selection();

				panel.selected = None;
			}

			cx.notify();
		}

		true
	}

	fn select_all_catalog_rows(&mut self, cx: &mut Context<Self>) {
		let Some(panel) = self.workspace.registration.as_mut() else { return };

		if panel.batch.running || !matches!(panel.source, Source::Codex) {
			return;
		}

		let rows = panel.candidates(self.snapshot.as_ref(), self.workspace.catalog_grouping);
		let all = panel.read.is_none()
			&& panel.cursor.is_none()
			&& panel.read_error.is_none()
			&& rows.iter().all(|r| panel.batch.selection.ids.contains(&r.thread_id));

		panel.batch.reset_selection();
		panel.batch.selection.set(Default::default());

		if !all {
			panel.batch.loading_all = true;

			if panel.read_error.is_some() {
				self.read_registration_page(cx);
			} else {
				self.finish_select_all_pages(cx);
			}
		}

		cx.notify();
	}

	pub(super) fn finish_select_all_pages(&mut self, cx: &mut Context<Self>) {
		let Some(panel) = self.workspace.registration.as_mut() else { return };

		if !panel.batch.loading_all || panel.read.is_some() {
			return;
		}
		if panel.read_error.is_some() {
			panel.batch.reset_selection();

			panel.batch.feedback =
				Some("Could not load all matches. Retry loading the list, then select all.".into());
		} else if panel.cursor.is_some() {
			self.read_registration_page(cx);
		} else {
			let rows = panel.candidates(self.snapshot.as_ref(), self.workspace.catalog_grouping);

			panel.batch.selection.set(rows.into_iter().map(|r| r.thread_id).collect());

			panel.batch.loading_all = false;
		}
	}

	pub(super) fn catalog_batch_heading(
		p: &Panel,
		rows: &[NativeThreadCandidate],
		cx: &Context<Self>,
	) -> AnyElement {
		let batch = &p.batch;
		let n = batch.selection.ids.len();
		let all = !rows.is_empty()
			&& p.cursor.is_none()
			&& p.read.is_none()
			&& p.read_error.is_none()
			&& rows.iter().all(|r| batch.selection.ids.contains(&r.thread_id));
		let label = if batch.running {
			"Updating conversations".into()
		} else if batch.loading_all {
			"Selecting all…".into()
		} else {
			format!("{n} selected")
		};
		let bar = gpui::div()
			.w_full()
			.min_w_0()
			.min_h(gpui::px(CONTROL_GROUP_HEIGHT))
			.flex()
			.flex_wrap()
			.items_center()
			.justify_between()
			.gap_1()
			.child(selection::heading("codex-exit-selection", label, cx, |s, _, cx| {
				s.dismiss_catalog_batch(cx);
			}));
		let controls = ui_theme::spaced_actions();
		let controls = if batch.loading_all || batch.confirm_delete {
			let c = controls.child(thread_registration::registration_button(
				"catalog-batch-cancel".into(),
				"Cancel".into(),
				false,
				cx,
				|s, cx| {
					s.dismiss_catalog_batch(cx);
				},
			));

			if batch.confirm_delete {
				c.child(super::super::catalog_action(
					ui_theme::settings_destructive_button("catalog-confirm-delete", "Delete"),
					cx,
					|s, _, cx| s.apply_catalog_selection(Operation::Delete, cx),
				))
			} else {
				c
			}
		} else if batch.running {
			controls
		} else {
			let select = selection::select_all_button("select-all-codex", all, !all && n > 0);

			controls
				.child(super::super::catalog_action(select, cx, |s, _, cx| {
					s.select_all_catalog_rows(cx)
				}))
				.child(
					ui_theme::inline_action_group()
						.when(n == 0, |r| r.opacity(0.4))
						.child(catalog_browser::quick_action(
							"archive-selected-codex".into(),
							Symbol::Archive,
							"Archive selected conversations in Codex".into(),
							cx,
							|s, _, cx| s.apply_catalog_selection(Operation::Archive, cx),
						))
						.child(catalog_browser::quick_action(
							"delete-selected-codex".into(),
							Symbol::Trash,
							"Delete selected conversations and their subagents".into(),
							cx,
							|s, _, cx| s.apply_catalog_selection(Operation::Delete, cx),
						)),
				)
		};

		bar.child(controls).into_any_element()
	}

	fn apply_catalog_selection(&mut self, operation: Operation, cx: &mut Context<Self>) {
		let Some(panel) = self.workspace.registration.as_mut() else { return };

		if !matches!(panel.source, Source::Codex)
			|| !matches!(panel.mutation, Mutation::Idle | Mutation::Failed(_))
			|| panel.batch.running
			|| panel.batch.loading_all
			|| panel.batch.selection.ids.is_empty()
		{
			return;
		}
		if operation == Operation::Delete && !panel.batch.confirm_delete {
			panel.batch.confirm_delete = true;

			cx.notify();

			return;
		}

		let Some(profile) = self.profile.clone() else {
			panel.batch.feedback = Some("Connect to the service to manage conversations.".into());

			cx.notify();

			return;
		};
		let ids = panel.batch.selection.ids.clone();
		let input = panel.search.clone();
		let term = panel.term.clone();

		panel.batch.running = true;
		panel.batch.confirm_delete = false;
		panel.batch.feedback = None;
		panel.read = None;

		let request = cx.background_executor().spawn(async move {
			let mut completed = BTreeSet::new();
			let mut error = None;
			let runtime = Builder::new_current_thread().enable_all().build();

			if let Ok(runtime) = runtime {
				let client = AgentClient::new(profile);

				for id in &ids {
					let Ok(thread_id) = EntityId::new(id.clone()) else { continue };
					let action = match operation {
						Operation::Archive => AgentActionDto::ArchiveNativeThread { thread_id },
						Operation::Delete => AgentActionDto::DeleteNativeThread { thread_id },
					};
					let key = IdempotencyKey::new(super::super::unique_command())
						.expect("bounded command identity");

					match runtime.block_on(client.execute(action, key)) {
						Ok(AgentCommandResponse::Accepted { .. }) => {
							completed.insert(id.clone());
						},
						Ok(AgentCommandResponse::Rejected { error: reason }) => {
							error.get_or_insert_with(|| {
								super::super::command_rejection_message(&reason)
							});
						},
						_ => {
							break;
						},
					}
				}
			}

			(ids, completed, error)
		});

		cx.spawn(async move |surface, cx| {
			let (ids, completed, error) = request.await;
			let _ = surface.update(cx, |s, cx| {
				let Some(panel) = s.workspace.registration.as_mut() else { return };

				panel.threads.retain(|r| !completed.contains(&r.thread_id));
				panel.search_hits.retain(|r| !completed.contains(&r.thread_id));

				if panel.selected.as_ref().is_some_and(|r| completed.contains(&r.thread_id)) {
					panel.selected = None;
				}
				if panel.search == input {
					panel.batch.running = false;

					panel.batch.selection.ids.retain(|id| !completed.contains(id));

					if panel.batch.selection.ids.is_empty() {
						panel.batch.reset_selection();
					}
					if ids.len() > completed.len() && panel.term == term {
						let verb =
							if operation == Operation::Archive { "archived" } else { "deleted" };

						panel.batch.feedback = Some(format!(
							"{} of {} {verb}. {}",
							completed.len(),
							ids.len(),
							error.as_deref().unwrap_or("Refresh the list before retrying.")
						));
					}
				}

				cx.notify();
			});
		})
		.detach();

		cx.notify();
	}
}

#[cfg(test)]
mod tests {
	use futures_util::StreamExt as _;
	use gpui::AppContext as _;

	use crate::shell::agent_surface::{
		thread_registration::management::{AgentSurface, NativeThreadCandidate, Operation, Source},
		wire_test_support,
	};
	use decodex_protocol::{ClientMessage, NativeThreadPage, QueryPayload, QueryResultPayload};

	fn candidate(id: &str) -> NativeThreadCandidate {
		NativeThreadCandidate {
			thread_id: id.into(),
			title: id.into(),
			updated_at_micros: 0,
			preview: None,
			project: None,
		}
	}

	#[gpui::test]
	fn catalog_select_all_spans_pages_and_selection_changes_cancel_deletion(
		cx: &mut gpui::TestAppContext,
	) {
		let (_home, profile, server) = wire_test_support::fixture(|listener| async move {
			let mut socket = wire_test_support::accept(&listener).await;
			let message = socket.next().await.unwrap().unwrap().into_text().unwrap();
			let ClientMessage::Query(q) = serde_json::from_str(&message).unwrap() else {
				panic!("expected list query")
			};

			assert!(
				matches!(q.payload, QueryPayload::ListNativeThreads{cursor:Some(c), search:Some(s)} if c.as_str()=="next" && s.as_str()=="match")
			);

			wire_test_support::answer_query(
				&mut socket,
				q.query_id,
				QueryResultPayload::NativeThreads(Some(NativeThreadPage {
					threads: vec![candidate("match-c")],
					next_cursor: None,
				})),
			)
			.await;
		});
		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, cx| {
			s.start_registration(Source::Codex, None, cx);

			s.profile = Some(profile);

			let p = s.workspace.registration.as_mut().unwrap();

			p.term = "match".into();
			p.threads = ["other", "match-a", "match-b"].map(candidate).into();
			p.cursor = Some("next".into());
			p.read_error = None;

			s.toggle_catalog_row("match-a", false, cx);
			s.toggle_catalog_row("match-b", true, cx);

			assert_eq!(s.workspace.registration.as_ref().unwrap().batch.selection.ids.len(), 2);

			s.select_all_catalog_rows(cx);

			assert!(s.workspace.registration.as_ref().unwrap().batch.loading_all);

			s.apply_catalog_selection(Operation::Delete, cx);

			assert!(!s.workspace.registration.as_ref().unwrap().batch.confirm_delete);
		});

		cx.run_until_parked();
		server.join().unwrap();

		surface.update(cx, |s, cx| {
			assert_eq!(
				s.workspace.registration.as_ref().unwrap().batch.selection.ids,
				["match-a", "match-b", "match-c"].map(String::from).into()
			);

			s.apply_catalog_selection(Operation::Delete, cx);

			assert!(s.workspace.registration.as_ref().unwrap().batch.confirm_delete);

			s.toggle_catalog_row("match-b", false, cx);

			let b = &s.workspace.registration.as_ref().unwrap().batch;

			assert!(!b.confirm_delete && !b.running && !b.selection.ids.contains("match-b"));
		});
	}
}
