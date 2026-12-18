//! On-demand archive browser. Native identities and retained relations stay authoritative.
use std::{
	cmp::Reverse,
	collections::{BTreeSet, HashMap},
	rc::Rc,
	slice,
	time::{Duration, Instant},
};

use catalog_browser::{LIST_FRACTION, Section, Sections};
use gpui::{
	AnyElement, AppContext as _, ClickEvent, Div, Entity, FocusHandle, Focusable as _, IntoElement,
	KeyDownEvent, Pixels, Role, ScrollHandle, Stateful, Task, Toggled,
	prelude::{
		FluentBuilder as _, InteractiveElement as _, ParentElement,
		StatefulInteractiveElement as _, Styled as _,
	},
};
use tokio::runtime::Builder;

use crate::{
	composer_input::ComposerInput,
	shell::{
		agent_surface::{
			AgentSurface, CatalogEvent, Context, catalog_browser,
			catalog_browser::selection::{self, LeadingCheck, Selection},
			markdown,
			navigation_sidebar::model::Item,
		},
		workspace_symbols::{self, Symbol},
	},
	ui_empty,
	ui_feedback::{self, Feedback},
	ui_loading,
	ui_motion::{self, Choice, ConfirmationNudge, HoverHint as _, Segmented, SmoothControl as _},
	ui_theme::{
		self, CAPTION_LINE_HEIGHT, CAPTION_SIZE, CHROME_CONTROL_SIZE, CONTROL_LABEL_SIZE,
		NAVIGATION_ACTION_SIZE, TEXT_MUTED, typography,
	},
	ui_time,
};
use decodex_protocol::{
	AgentActionDto, AgentArchiveResult, AgentClient, AgentCommandResponse, AgentSnapshotDto,
	AgentSnapshotResult, AgentTimelineContent, AgentTimelineResult, AgentWorkItemDto, EntityId,
	IdempotencyKey, WireText,
};

#[derive(Default)]
pub(in crate::shell::agent_surface) struct Catalog {
	pub viewed: Option<String>,
	open_after_read: Option<String>,
	preview: Option<String>,
	compact_reader: bool,
	preview_read: Option<Task<()>>,
	excerpts: HashMap<String, Result<Option<String>, ()>>,
	list_scroll: ScrollHandle,
	data: Option<AgentSnapshotDto>,
	search: Option<Entity<ComposerInput>>,
	read: Option<Task<()>>,
	mutation: Option<Task<()>>,
	pub(super) busy: Option<String>,
	feedback: Option<String>,
	sort: Sort,
	rows: Rc<[Row]>,
	prepared: Option<(String, Sort, u64)>,
	revision: u64,
	confirmation: Option<(Vec<(EntityId, WireText)>, Instant)>,
	confirmation_task: Option<Task<()>>,
	pub(super) deleting: bool,
	selection: Selection,
}
impl Catalog {
	pub(in crate::shell::agent_surface) fn count(&self) -> Option<usize> {
		self.data.as_ref().map(|data| data.archived_work_ids.len())
	}

	fn prepare_rows(&mut self, query: &str) {
		let key = (query.to_owned(), self.sort, self.revision);

		if self.prepared.as_ref() == Some(&key) {
			return;
		}

		let mut rows: Vec<_> = self
			.data
			.iter()
			.flat_map(|data| {
				data.work_items
					.iter()
					.filter(|item| data.archived_work_ids.contains(&item.id))
					.map(move |item| (data, item))
			})
			.filter_map(|(data, item)| {
				let title = AgentSurface::conversation_label_in(Some(data), item);
				let project = self.project_name(&item.id).map(str::to_owned);
				let source = data.side_chat_sources.get(&item.id).map(|source_id| {
					data.work_items.iter().find(|work| &work.id == source_id).map_or_else(
						|| "Source conversation unavailable".to_owned(),
						|work| {
							format!(
								"From {}",
								AgentSurface::conversation_label_in(Some(data), work)
							)
						},
					)
				});
				let text = format!(
					"{title} {} {}",
					project.as_deref().unwrap_or_default(),
					source.as_deref().unwrap_or_default(),
				)
				.to_lowercase();

				query.split_whitespace().all(|word| text.contains(word)).then(|| {
					let (day, clock) = ui_time::local_parts(item.updated_at_micros);
					let updated = if item.updated_at_micros > 0 {
						format!("Updated {day} {clock}")
					} else {
						"Update time unavailable".to_owned()
					};
					let metadata = source
						.iter()
						.cloned()
						.chain(project.iter().map(|name| format!("Project: {name}")))
						.chain([updated])
						.collect::<Vec<_>>()
						.join("\n");

					Row {
						id: item.id.clone(),
						title,
						source,
						metadata,
						project,
						day,
						clock,
						updated: item.updated_at_micros,
					}
				})
			})
			.collect();

		rows.sort_by(|a, b| match self.sort {
			Sort::Recent => b.updated.cmp(&a.updated).then(a.title.cmp(&b.title)),
			Sort::Oldest => a.updated.cmp(&b.updated).then(a.title.cmp(&b.title)),
			Sort::Name => a.title.to_lowercase().cmp(&b.title.to_lowercase()).then(a.id.cmp(&b.id)),
		});

		self.rows = rows.into();

		if !self.rows.iter().any(|row| Some(&row.id) == self.preview.as_ref()) {
			self.preview = self.rows.first().map(|row| row.id.clone());
			self.compact_reader = false;
		}

		self.selection.ids.retain(|id| self.rows.iter().any(|row| &row.id == id));

		self.prepared = Some(key);
	}

	pub(super) fn confirming(&self, id: &str) -> bool {
		self.confirmation.as_ref().is_some_and(|(owners, at)| {
			owners.len() == 1 && owners[0].0.as_str() == id && at.elapsed() < Duration::from_secs(5)
		})
	}

	fn groups_by_date(&self) -> bool {
		self.sort != Sort::Name
	}

	fn confirming_selection(&self) -> bool {
		self.confirmation.as_ref().is_some_and(|(owners, at)| {
			!owners.is_empty()
				&& owners.len() == self.selection.ids.len()
				&& owners.iter().all(|(id, _)| self.selection.ids.contains(id.as_str()))
				&& at.elapsed() < Duration::from_secs(5)
		})
	}

	fn cancel_confirmation(&mut self) {
		self.confirmation = None;
		self.confirmation_task = None;
	}

	fn clear_selection(&mut self) {
		self.selection = Selection::default();
	}

	fn toggle_selected(&mut self, id: &str, extend: bool) {
		self.cancel_confirmation();
		self.selection.toggle(self.rows.iter().map(|r| r.id.as_str()), id, extend);
	}

	fn parent_depth(&self, id: &str) -> usize {
		let mut seen = BTreeSet::new();
		let mut parent = Some(id);

		while let Some(id) = parent {
			if !seen.insert(id) {
				break;
			}

			parent = self.data.as_ref().and_then(|data| {
				data.work_items.iter().find(|work| work.id == id)?.parent_goal_id.as_deref()
			});
		}

		seen.len()
	}

	pub(in crate::shell::agent_surface) fn snapshot_for(
		&self,
		id: &str,
	) -> Option<&AgentSnapshotDto> {
		self.data.as_ref().filter(|data| data.archived_work_ids.contains(id))
	}

	pub(in crate::shell::agent_surface) fn archived_work(
		&self,
		id: &str,
	) -> Option<&AgentWorkItemDto> {
		self.snapshot_for(id)?.work_items.iter().find(|work| work.id == id)
	}

	pub(in crate::shell::agent_surface) fn viewed_work(&self) -> Option<&AgentWorkItemDto> {
		self.archived_work(self.viewed.as_deref()?)
	}

	fn project_name(&self, id: &str) -> Option<&str> {
		self.data
			.as_ref()?
			.projects
			.iter()
			.find(|project| project.agent_ids.iter().any(|agent| agent == id))
			.map(|project| project.name.as_str())
	}
}

#[derive(Clone)]
struct Row {
	id: String,
	title: String,
	source: Option<String>,
	metadata: String,
	project: Option<String>,
	day: String,
	clock: String,
	updated: i64,
}
impl Row {
	fn action_title(&self) -> String {
		self.source
			.as_ref()
			.map_or_else(|| self.title.clone(), |source| format!("{}, {source}", self.title))
	}
}

impl AgentSurface {
	pub(crate) fn dismiss_catalog_selection(&mut self, cx: &mut Context<Self>) -> bool {
		if self.workspace.archives.mutation.is_some()
			|| (self.workspace.archives.confirmation.is_none()
				&& !self.workspace.archives.selection.editing)
		{
			return false;
		}

		self.workspace.archives.cancel_confirmation();
		self.workspace.archives.clear_selection();
		cx.notify();

		true
	}

	pub(in crate::shell::agent_surface) fn clear_archive_selection(&mut self) {
		self.workspace.archives.preview_read = None;

		self.workspace.archives.excerpts.clear();

		self.workspace.archives.compact_reader = false;
		self.workspace.archives.open_after_read = None;

		self.workspace.archives.cancel_confirmation();
		self.workspace.archives.clear_selection();
	}

	pub(in crate::shell::agent_surface) fn open_archived_conversation(
		&mut self,
		id: &str,
		cx: &mut Context<Self>,
	) {
		if self.workspace.archives.archived_work(id).is_none() {
			self.workspace.archives.open_after_read = Some(id.into());

			self.open_archive_catalog(cx);

			return;
		}

		self.workspace.work_detail = None;
		self.workspace.archives.viewed = Some(id.into());
		self.workspace.archives.confirmation = None;
		self.workspace.archives.confirmation_task = None;

		self.open_work_conversation(id, None, cx);
		cx.emit(CatalogEvent::Close);
	}

	pub(in crate::shell::agent_surface) fn open_archive_catalog(&mut self, cx: &mut Context<Self>) {
		self.cancel_dictation(cx);
		cx.emit(CatalogEvent::Open(crate::shell::agent_surface::Catalog::Archived));
		self.workspace.archives.cancel_confirmation();

		if self.workspace.archives.search.is_none() {
			let search = cx.new(|cx| {
				ComposerInput::with_placeholder(
					48,
					"Search by title, source or project",
					"Search archived conversations by title, source or project",
					cx,
				)
			});

			cx.subscribe(&search, |s, _, event, cx| {
				if !matches!(event, crate::composer_input::ComposerEvent::Changed) {
					return;
				}

				s.workspace.archives.list_scroll.set_offset(Default::default());
				s.workspace.archives.cancel_confirmation();
				s.workspace.archives.clear_selection();
				cx.notify();
			})
			.detach();

			self.workspace.archives.search = Some(search);
		}

		self.load_archive_catalog(cx);
		cx.notify();
	}

	fn load_archive_catalog(&mut self, cx: &mut Context<Self>) {
		if self.workspace.archives.read.is_some() || self.workspace.archives.mutation.is_some() {
			return;
		}

		let Some(profile) = self.profile.clone() else {
			self.workspace.archives.open_after_read = None;
			self.workspace.archives.feedback = Some("Connect to Codex to read the archive.".into());

			return;
		};

		self.workspace.archives.feedback = None;

		let request = cx.background_executor().spawn(async move {
			let runtime = Builder::new_current_thread().enable_all().build().ok()?;

			runtime.block_on(AgentClient::new(profile).archive_catalog()).ok()
		});

		self.workspace.archives.read = Some(cx.spawn(async move |surface, cx| {
			let result = request.await;
			let _ = surface.update(cx, |s, cx| {
				s.workspace.archives.read = None;

				match result {
					Some(AgentSnapshotResult::Available(data)) if !data.connection_initializing => {
						s.retire_archived_messages(&data, cx);

						s.workspace.archives.data = Some(data);
						s.workspace.archives.revision += 1;

						if let Some(id) = s.workspace.archives.open_after_read.take() {
							if s.workspace.archives.archived_work(&id).is_some() {
								s.open_archived_conversation(&id, cx);
							} else {
								s.workspace.archives.feedback =
									Some("Could not find this conversation in the archive.".into());
							}
						}
					},
					_ => {
						s.workspace.archives.open_after_read = None;
						s.workspace.archives.feedback =
							Some("Could not load archived conversations.".into());
					},
				}

				cx.notify();
			});
		}));
	}

	fn read_archive_excerpt(&mut self, cx: &mut Context<Self>) {
		let catalog = &self.workspace.archives;
		let Some(work) = catalog.preview.as_deref().and_then(|id| catalog.archived_work(id)) else {
			return;
		};
		let Some(thread) = work.codex_thread_id.as_deref() else { return };

		if catalog.preview_read.is_some() || catalog.excerpts.contains_key(thread) {
			return;
		}

		let (Some(profile), Ok(work_id), Ok(thread_id)) = (
			self.profile.clone(),
			EntityId::new(work.id.clone()),
			EntityId::new(thread.to_owned()),
		) else {
			return;
		};
		let thread = thread.to_owned();
		let read = cx.background_executor().spawn(async move {
			let runtime = Builder::new_current_thread().enable_all().build().map_err(|_| ())?;
			let result = runtime
				.block_on(AgentClient::new(profile).timeline(work_id, thread_id, None))
				.map_err(|_| ())?;

			match result {
				AgentTimelineResult::Available { page, .. } =>
					Ok(message_excerpt(page.entries.into_iter().map(|entry| entry.content))),
				AgentTimelineResult::Saved { items, .. }
				| AgentTimelineResult::Summary { items, .. } => Ok(message_excerpt(items.into_iter())),
				_ => Err(()),
			}
		});

		self.workspace.archives.preview_read = Some(cx.spawn(async move |surface, cx| {
			let excerpt = read.await;
			let _ = surface.update(cx, |s, cx| {
				s.workspace.archives.excerpts.insert(thread, excerpt);

				s.workspace.archives.preview_read = None;

				cx.notify();
			});
		}));
	}

	fn preview_archive_row(&mut self, id: &str, compact: bool, cx: &mut Context<Self>) {
		let catalog = &mut self.workspace.archives;

		if catalog.confirmation.is_some() || catalog.mutation.is_some() {
			return;
		}
		if catalog.preview.as_deref() != Some(id) || compact != catalog.compact_reader {
			catalog.preview = Some(id.into());
			catalog.compact_reader = compact;

			cx.notify();
		}
	}

	pub(in crate::shell::agent_surface) fn archived_thread(&self, id: &str) -> Option<&str> {
		if self.selected.as_deref() == Some(id)
			&& self.archive.owner.as_deref() == Some(id)
			&& let Some(AgentArchiveResult::Archived { thread_id }) = &self.archive.result
		{
			return Some(thread_id);
		}

		self.workspace
			.archives
			.archived_work(id)
			.or_else(|| {
				self.snapshot
					.as_ref()
					.filter(|s| s.archived_work_ids.contains(id))?
					.work_items
					.iter()
					.find(|w| w.id == id)
			})
			.and_then(|w| w.codex_thread_id.as_deref())
	}

	fn archive_action_error(&mut self, ids: &[String], message: String) {
		if let Some(id) = self.selected.as_ref().filter(|id| ids.contains(id)) {
			self.archive.select(id);

			self.archive.feedback = message.clone();
		}

		self.workspace.archives.feedback = Some(message);
	}

	pub(super) fn restore_archive(&mut self, id: &str, thread: &str, cx: &mut Context<Self>) {
		if self.workspace.archives.mutation.is_some() || self.archived_thread(id) != Some(thread) {
			return;
		}

		let id = id.to_owned();
		let Some(profile) = self.profile.clone() else {
			self.archive_action_error(slice::from_ref(&id), "Service not configured.".into());
			cx.notify();

			return;
		};
		let (Ok(work_id), Ok(thread_id)) =
			(EntityId::new(id.clone()), WireText::new(thread.to_owned()))
		else {
			return;
		};
		let thread = thread.to_owned();
		let catalog = &mut self.workspace.archives;

		catalog.busy = Some(id.clone());
		catalog.deleting = false;

		catalog.cancel_confirmation();

		catalog.feedback = None;
		catalog.read = None;

		// A read started before the user's action must not restore the old state.
		if self.selected.as_ref() == Some(&id) {
			self.archive.owner = Some(id.clone());
			self.archive.epoch = self.archive.epoch.wrapping_add(1);
			self.archive.request = None;
			self.archive.result = None;

			self.archive.feedback.clear();
		}

		let epoch = self.archive.epoch;
		let request = cx.background_executor().spawn(async move {
			let runtime = Builder::new_current_thread().enable_all().build().ok()?;
			let client = AgentClient::new(profile);
			let key =
				IdempotencyKey::new(super::super::unique_command()).expect("bounded identity");
			let response = runtime.block_on(client.execute(
				AgentActionDto::RestoreArchivedThread { work_id: work_id.clone(), thread_id },
				key,
			));
			let state = super::bind_readback(
				runtime
					.block_on(client.archive_state(work_id))
					.unwrap_or(AgentArchiveResult::Unavailable),
				&thread,
			);
			let active = if matches!(state, AgentArchiveResult::Active { .. }) {
				runtime.block_on(client.query()).ok()
			} else {
				None
			};
			let error = match response {
				Ok(AgentCommandResponse::Rejected { error }) =>
					Some(super::super::command_rejection_message(&error)),
				_ => None,
			};

			Some((state, active, error))
		});

		self.workspace.archives.mutation = Some(cx.spawn(async move |surface, cx| {
			let (state, active, error) =
				request.await.unwrap_or((AgentArchiveResult::Unavailable, None, None));
			let _ = surface.update(cx, |s, cx| {
				let restored = matches!(state, AgentArchiveResult::Active { .. });

				s.workspace.archives.mutation = None;
				s.workspace.archives.busy = None;

				if s.selected.as_ref() == Some(&id)
					&& s.archive.owner.as_ref() == Some(&id)
					&& s.archive.epoch == epoch
				{
					s.archive.result = Some(state);
					s.archive.last_read = Some(Instant::now());
				}
				if restored {
					if let Some(data) = &mut s.workspace.archives.data {
						data.archived_work_ids.remove(&id);
					}

					s.workspace.archives.revision += 1;

					if let Some(AgentSnapshotResult::Available(snapshot)) = active {
						s.apply_refreshed_snapshot(
							Ok(AgentSnapshotResult::Available(snapshot)),
							cx,
						);
					} else {
						s.refresh(cx);
					}
				} else {
					s.archive_action_error(
						slice::from_ref(&id),
						error.unwrap_or_else(|| {
							"Could not confirm that the conversation was restored.".into()
						}),
					);
				}

				cx.notify();
			});
		}));

		cx.notify();
	}

	fn delete_archive_item(&mut self, id: &str, cx: &mut Context<Self>) {
		self.delete_archive_items(vec![id.into()], cx);
	}

	fn confirmed_archive_targets(
		&mut self,
		ids: &mut [String],
		cx: &mut Context<Self>,
	) -> Option<Vec<(EntityId, WireText)>> {
		// Native deletion includes descendants. Delete selected children first so
		// their individual receipts do not race an earlier parent deletion.
		ids.sort_by_cached_key(|id| Reverse(self.workspace.archives.parent_depth(id)));

		let targets = ids
			.iter()
			.map(|id| {
				Some((
					EntityId::new(id.clone()).ok()?,
					WireText::new(self.archived_thread(id)?).ok()?,
				))
			})
			.collect::<Option<Vec<_>>>()?;

		if !self
			.workspace
			.archives
			.confirmation
			.as_ref()
			.is_some_and(|(owners, at)| owners == &targets && at.elapsed() < Duration::from_secs(5))
		{
			let now = Instant::now();

			self.workspace.archives.confirmation = Some((targets.clone(), now));
			self.workspace.archives.confirmation_task = Some(cx.spawn(async move |surface, cx| {
				cx.background_executor().timer(Duration::from_secs(5)).await;

				let _ = surface.update(cx, |s, cx| {
					if s.workspace.archives.confirmation.as_ref() == Some(&(targets, now)) {
						s.workspace.archives.confirmation = None;

						cx.notify();
					}
				});
			}));

			cx.notify();

			return None;
		}

		Some(targets)
	}

	fn delete_archive_items(&mut self, mut ids: Vec<String>, cx: &mut Context<Self>) {
		if self.workspace.archives.mutation.is_some() || ids.is_empty() {
			return;
		}

		let Some(targets) = self.confirmed_archive_targets(&mut ids, cx) else {
			return;
		};
		let Some(profile) = self.profile.clone() else {
			self.workspace.archives.cancel_confirmation();
			self.archive_action_error(&ids, "Service not configured.".into());
			cx.notify();

			return;
		};

		self.workspace.archives.cancel_confirmation();

		self.workspace.archives.busy = ids.first().cloned();
		self.workspace.archives.deleting = true;
		self.workspace.archives.read = None;
		self.workspace.archives.feedback = None;

		let request = cx.background_executor().spawn(async move {
			let runtime = Builder::new_current_thread().enable_all().build().ok()?;
			let client = AgentClient::new(profile);
			let mut deleted = Vec::new();
			let mut refusal = None;

			for (work_id, thread_id) in targets {
				let id = work_id.as_str().to_owned();
				let key = IdempotencyKey::new(super::super::unique_command()).ok()?;
				let response = runtime.block_on(
					client
						.execute(AgentActionDto::DeleteArchivedThread { work_id, thread_id }, key),
				);

				match response {
					Ok(AgentCommandResponse::Accepted { .. }) => deleted.push(id),
					Ok(AgentCommandResponse::Rejected { error }) => {
						refusal
							.get_or_insert_with(|| super::super::command_rejection_message(&error));
					},
					Ok(_) => {},
					Err(_) => break,
				}
			}

			Some((
				deleted,
				refusal,
				runtime.block_on(client.archive_catalog()).ok(),
				runtime.block_on(client.query()).ok(),
			))
		});

		self.workspace.archives.mutation = Some(cx.spawn(async move |surface, cx| {
			let result = request.await;
			let _ = surface.update(cx, |s, cx| {
				s.workspace.archives.mutation = None;
				s.workspace.archives.busy = None;

				if let Some((deleted, refusal, catalog, active)) = result {
					for work in &deleted {
						s.forget_deleted_conversation(work, cx);
					}

					if let Some(AgentSnapshotResult::Available(data)) = catalog {
						s.workspace.archives.data = Some(data);
					} else if let Some(data) = &mut s.workspace.archives.data {
						data.work_items.retain(|w| !deleted.contains(&w.id));
						data.archived_work_ids.retain(|id| !deleted.contains(id));
					}

					s.workspace.archives.revision += 1;

					s.workspace.archives.selection.ids.retain(|id| !deleted.contains(id));

					finish_archive_selection(&ids, s, &deleted, refusal);

					if let Some(AgentSnapshotResult::Available(active)) = active {
						s.apply_refreshed_snapshot(Ok(AgentSnapshotResult::Available(active)), cx);
					} else if !deleted.is_empty() {
						if let Some(mut known) = s.snapshot.clone() {
							known.work_items.retain(|w| !deleted.contains(&w.id));
							known.archived_work_ids.retain(|id| !deleted.contains(id));
							s.apply_refreshed_snapshot(
								Ok(AgentSnapshotResult::Available(known)),
								cx,
							);
						}

						s.refresh(cx);
					}
				} else {
					s.archive_action_error(
						&ids,
						"Check the archive before retrying. Deletion is unconfirmed.".into(),
					);
				}

				cx.notify();
			});
		}));

		cx.notify();
	}

	pub(super) fn archive_maintenance_actions(
		&self,
		id: &str,
		title: &str,
		focus: Option<&FocusHandle>,
		cx: &Context<Self>,
	) -> [AnyElement; 2] {
		let catalog = &self.workspace.archives;
		let busy = catalog.busy.as_deref() == Some(id);
		let thread = self.archived_thread(id).map(str::to_owned);
		let enabled = thread.is_some() && catalog.mutation.is_none();
		let confirming = catalog.confirming(id);
		let restore_id = id.to_owned();
		let side_chat =
			catalog.snapshot_for(id).is_some_and(|data| data.side_chat_sources.contains_key(id));
		let restoring = busy && !catalog.deleting;
		let restore_label = match (side_chat, restoring) {
			(true, true) => "Restoring…",
			(true, false) => "Restore",
			(false, true) => "Unarchiving…",
			(false, false) => "Unarchive",
		};
		let restore =
			archive_action(format!("unarchive-{id}"), Symbol::Unarchive, restore_label, None)
				.aria_label(format!("{} {title}", if side_chat { "Restore" } else { "Unarchive" }))
				.when(side_chat, |button| {
					button
						.w_auto()
						.px(gpui::px(6.))
						.gap(gpui::px(3.))
						.text_size(typography::text_size(CONTROL_LABEL_SIZE))
						.child(restore_label)
				})
				.when_some(focus, |button, focus| button.track_focus(focus));
		let delete_id = id.to_owned();
		let delete = archive_action(
			format!("delete-archive-{id}"),
			Symbol::Trash,
			if busy && catalog.deleting {
				"Deleting…"
			} else {
				"Delete (click twice to confirm)"
			},
			catalog.confirmation.as_ref().filter(|_| confirming).map(|(_, at)| *at),
		)
		.aria_label(format!(
			"{} {title} and any subagents",
			if confirming { "Permanently delete" } else { "Delete" }
		));

		[
			super::super::catalog_action(
				restore.when(!enabled, |b| b.opacity(0.45)),
				cx,
				move |s, _, cx| {
					if let Some(thread) = &thread {
						s.restore_archive(&restore_id, thread, cx);
					}
				},
			),
			super::super::catalog_action(
				delete.when(!enabled, |b| b.opacity(0.45)),
				cx,
				move |s, _, cx| s.delete_archive_item(&delete_id, cx),
			),
		]
	}

	fn archive_row_metadata(&self, item: &Row) -> Div {
		let project_id = item.id.clone();
		let time_id = item.id.clone();

		gpui::div()
			.min_w_0()
			.flex()
			.items_center()
			.gap_2()
			.text_size(typography::text_size(CAPTION_SIZE))
			.line_height(typography::text_size(CAPTION_LINE_HEIGHT))
			.text_color(ui_theme::rgb(TEXT_MUTED))
			.children(item.project.as_ref().map(|project| {
				gpui::div()
					.debug_selector(move || format!("archive-project-{project_id}"))
					.min_w_0()
					.truncate()
					.child(project.clone())
			}))
			.child(
				gpui::div()
					.id(gpui::SharedString::from(format!("archive-time-{time_id}")))
					.hover_hint(item.metadata.clone())
					.debug_selector(move || format!("archive-time-{time_id}"))
					.flex_none()
					.font_features(ui_theme::tabular_figures())
					.child(if !self.workspace.archives.groups_by_date() {
						item.day.clone()
					} else {
						item.clock.clone()
					}),
			)
	}

	fn archive_row(&self, item: &Row, wide: bool, cx: &mut Context<Self>) -> Stateful<Div> {
		let catalog = &self.workspace.archives;
		let id = item.id.clone();
		let check_id = format!("archive-check-{id}");
		let row_id = id.clone();
		let row_key = id.clone();
		let selected = catalog.selection.ids.contains(&id);
		let selecting = catalog.selection.editing;
		let actions = format!("archive-actions-{id}");
		let focus = wide && catalog.preview.as_deref() == Some(&item.id);
		let action_title = item.action_title();

		catalog_browser::conversation_row(format!("archived-{id}"), focus)
			.role(Role::CheckBox)
			.aria_label(format!("Select {}", item.title))
			.aria_toggled(if selected { Toggled::True } else { Toggled::False })
			.aria_description(item.metadata.clone())
			.when(!wide || item.source.is_some(), |row| {
				row.h_auto().min_h(gpui::px(40.)).py(gpui::px(4.))
			})
			.when(wide, |row| {
				let id = item.id.clone();

				row.on_hover(cx.listener(move |s, over: &bool, _, cx| {
					if *over {
						s.preview_archive_row(&id, false, cx);
					}
				}))
			})
			.on_click(cx.listener(move |s, event: &ClickEvent, _, cx| {
				s.toggle_archived_conversation(&row_id, event.modifiers().shift, cx);
			}))
			.on_key_down(cx.listener(move |s, e: &KeyDownEvent, _, cx| {
				if !e.is_held && ["enter", "space"].contains(&e.keystroke.key.as_str()) {
					cx.stop_propagation();
					s.toggle_archived_conversation(&row_key, e.keystroke.modifiers.shift, cx);
				}
			}))
			.child(
				gpui::div()
					.min_w_0()
					.flex_1()
					.flex()
					.items_center()
					.child(LeadingCheck { id: check_id, selecting, checked: selected })
					.child(
						gpui::div()
							.flex_1()
							.min_w_0()
							.flex()
							.flex_col()
							.child(
								catalog_browser::row_title()
									.flex_none()
									.debug_selector({
										let id = item.id.clone();

										move || format!("archive-title-{id}")
									})
									.when(wide, |title| title.truncate())
									.when(!wide, |title| title.line_clamp(2).text_ellipsis())
									.child(item.title.clone()),
							)
							.children(item.source.as_ref().map(|source| {
								let id = item.id.clone();

								gpui::div()
									.id(gpui::SharedString::from(format!("archive-source-{id}")))
									.debug_selector(move || format!("archive-source-{id}"))
									.min_w_0()
									.line_clamp(2)
									.text_ellipsis()
									.text_size(typography::text_size(CAPTION_SIZE))
									.line_height(typography::text_size(CAPTION_LINE_HEIGHT))
									.text_color(ui_theme::rgb(TEXT_MUTED))
									.hover_hint(source.clone())
									.child(source.clone())
							}))
							.when(!wide, |column| column.child(self.archive_row_metadata(item))),
					),
			)
			.child(
				ui_theme::inline_action_group()
					.debug_selector(move || actions.clone())
					.when(!wide, |actions| {
						let id = item.id.clone();

						actions.child(catalog_browser::quick_action(
							format!("preview-archive-{id}"),
							Symbol::Eye,
							format!("Preview {action_title}"),
							cx,
							move |s, _, cx| s.preview_archive_row(&id, true, cx),
						))
					})
					.child(self.archive_open_action(item, cx))
					.children(self.archive_maintenance_actions(&item.id, &action_title, None, cx)),
			)
	}

	fn archive_open_action(&self, item: &Row, cx: &Context<Self>) -> AnyElement {
		let id = item.id.clone();

		catalog_browser::quick_action(
			format!("open-archive-{id}"),
			Symbol::NavigationChats,
			format!("Open {}", item.action_title()),
			cx,
			move |s, _, cx| s.open_archived_conversation(&id, cx),
		)
	}

	fn archive_list(&self, query: &str, wide: bool, cx: &mut Context<Self>) -> Stateful<Div> {
		let catalog = &self.workspace.archives;
		let rows = &catalog.rows;
		let mut list = gpui::div()
			.id("archive-list")
			.debug_selector(|| "archive-list".into())
			.size_full()
			.min_h_0()
			.overflow_y_scroll()
			.flex()
			.flex_col();
		let mut sections = Sections::default();

		for item in rows.iter() {
			let day = catalog.groups_by_date().then_some(Section::Date(&item.day));

			list = list.child(sections.row(&item.id, day, self.archive_row(item, wide, cx)));
		}

		if rows.is_empty() && catalog.read.is_none() && catalog.feedback.is_none() {
			list = list.child(if query.is_empty() {
				ui_empty::list_state(
					Symbol::Archive,
					"No archived conversations yet",
					"Restore archived conversations here.",
				)
			} else {
				ui_empty::list_state(
					Symbol::ActivitySearch,
					"No matching conversations",
					"Try another title, source conversation or project name.",
				)
				.children(
					catalog.search.as_ref().map(|search| self.clear_catalog_search(search, cx)),
				)
			});
		}

		list
	}

	pub(in crate::shell::agent_surface) fn render_archive_catalog(
		&mut self,
		width: Pixels,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let query = self
			.workspace
			.archives
			.search
			.as_ref()
			.map(|s| s.read(cx).content().trim().to_lowercase())
			.unwrap_or_default();

		self.workspace.archives.prepare_rows(&query);

		let wide = catalog_browser::wide(width);
		let catalog = &self.workspace.archives;
		let detail = (wide || catalog.compact_reader) && catalog.preview.is_some();
		let listing = wide || !detail;

		if detail {
			self.read_archive_excerpt(cx)
		}

		let catalog = &self.workspace.archives;
		let feedback = catalog.feedback.clone();
		let initial_read = catalog.read.is_some() && catalog.data.is_none();
		let viewport = catalog_browser::Viewport::default();
		let body = catalog_browser::frame("archive-browser-content", &viewport)
			.on_key_down(cx.listener(|s, e: &KeyDownEvent, _, cx| {
				if !e.is_held && e.keystroke.key == "escape" && s.dismiss_catalog_selection(cx) {
					cx.stop_propagation();
				}
			}))
			.when(listing, |body| body.child(self.archive_heading(wide, cx)))
			.when(!listing, |body| {
				body.child(catalog_browser::back(
					"archive-preview-back",
					"Back to conversations",
					cx,
					|s, window, cx| {
						s.workspace.archives.compact_reader = false;

						if let Some(search) = &s.workspace.archives.search {
							let focus = search.read(cx).focus_handle(cx);

							window.on_next_frame(move |window, cx| window.focus(&focus, cx));
						}

						cx.notify();
					},
				))
			})
			.when(listing && (catalog.count() != Some(0) || !query.is_empty()), |body| {
				body.child(self.archive_catalog_toolbar(wide, cx))
			})
			.when(listing && catalog.selection.editing && catalog.confirming_selection(), |body| {
				body.child(catalog_browser::selection_deletion_notice(catalog.selection.ids.len()))
			})
			.when_some(feedback, |body, message| body.child(self.archive_feedback(&message, cx)))
			.children(initial_read.then(|| ui_loading::loading("Reading archive…")));
		let list = listing.then(|| {
			catalog_browser::scrollable_list(
				"archive-viewport",
				"archive-scrollbar",
				"Scroll archive",
				self.archive_list(&query, wide, cx),
				&catalog.list_scroll,
			)
		});
		let row = catalog
			.preview
			.as_deref()
			.and_then(|id| catalog.rows.iter().find(|r| r.id == id))
			.filter(|_| detail);
		let mut body = body.child(catalog_browser::panes(
			list,
			row.map(|row| self.archive_preview(row, wide, &viewport)),
		));

		if let Some(row) = row {
			let thread = catalog.archived_work(&row.id).and_then(|w| w.codex_thread_id.as_deref());

			if thread.is_some() || !listing {
				body = body.child(
					catalog_browser::footer(width)
						.children(thread.map(catalog_browser::thread_identifier))
						.when(!listing, |bar| bar.child(self.archive_open_action(row, cx))),
				);
			}
		}

		if wide && catalog.confirmation.is_none() {
			body = catalog_browser::navigation(body, cx, |s, forward, window, cx| {
				let c = &s.workspace.archives;

				if let Some(input) = c.search.as_ref() {
					if input.read(cx).is_composing() {
						return;
					}

					window.focus(&input.focus_handle(cx), cx);
				}

				let index = c.rows.iter().position(|r| Some(&r.id) == c.preview.as_ref());

				if let Some(i) = catalog_browser::adjacent(forward, index, c.rows.len()) {
					c.list_scroll.scroll_to_item(i);

					let id = c.rows[i].id.clone();

					s.preview_archive_row(&id, false, cx);
				}
			});
		}

		ui_motion::arrival(if listing { "archive-list" } else { "archive-detail" }, body)
			.starting_opacity(0.55)
			.into_any_element()
	}

	fn archive_feedback(&self, message: &str, cx: &mut Context<Self>) -> Div {
		let status =
			ui_feedback::inline_feedback("archive-feedback", "", &Feedback::error(message));

		gpui::div()
			.flex()
			.items_center()
			.gap_1()
			.child(gpui::div().flex_1().min_w_0().children(status))
			.when(self.profile.is_some(), |row| {
				row.child(self.conversation_action_button(
					"archive-reload".into(),
					"Reload",
					"Reload archive",
					cx,
					|s, _, cx| {
						s.load_archive_catalog(cx);
						cx.notify();
					},
				))
			})
	}

	fn archive_preview(
		&self,
		row: &Row,
		wide: bool,
		viewport: &catalog_browser::Viewport,
	) -> AnyElement {
		let catalog = &self.workspace.archives;
		let mut article = catalog_browser::article(wide, &row.title, Some(row.metadata.clone()));
		let thread = catalog.archived_work(&row.id).and_then(|w| w.codex_thread_id.as_deref());

		article = match thread.and_then(|id| catalog.excerpts.get(id)) {
			Some(Ok(Some(text))) =>
				article.child(markdown::render(text, &format!("archive-preview-{}", row.id))),
			Some(Ok(None)) => article.child(super::super::muted("No recent message to preview.")),
			None if thread.is_some() && self.profile.is_some() =>
				article.child(ui_loading::loading("Loading preview")),
			_ => article.child(super::super::muted("Preview unavailable.")),
		};

		catalog_browser::reader(
			"archive-preview",
			"Scroll conversation details",
			format!("archive-{}", row.id),
			article,
			viewport,
		)
	}

	fn select_all_archived(&mut self, cx: &mut Context<Self>) {
		let catalog = &mut self.workspace.archives;

		if catalog.mutation.is_none() {
			catalog.cancel_confirmation();

			if catalog.selection.ids.len() == catalog.rows.len() {
				catalog.selection.set(Default::default());
			} else {
				catalog.selection.set(catalog.rows.iter().map(|row| row.id.clone()).collect());
			}

			cx.notify();
		}
	}

	fn delete_selected_archives(&mut self, cx: &mut Context<Self>) {
		self.delete_archive_items(
			self.workspace.archives.selection.ids.iter().cloned().collect(),
			cx,
		);
	}

	fn toggle_archived_conversation(&mut self, id: &str, extend: bool, cx: &mut Context<Self>) {
		if self.workspace.archives.mutation.is_some() {
			return;
		}

		self.workspace.archives.toggle_selected(id, extend);
		cx.notify();
	}

	fn archive_heading(&self, wide: bool, cx: &mut Context<Self>) -> impl IntoElement {
		let catalog = &self.workspace.archives;
		let selecting = catalog.selection.editing;
		let content = if selecting {
			self.archive_selection_content(cx)
		} else {
			ui_empty::catalog_heading(
				Symbol::Archive,
				catalog.count().map_or_else(|| "Archived".into(), |n| format!("Archived ({n})")),
			)
			.into_any_element()
		};

		gpui::div()
			.id("archive-heading")
			.flex_none()
			.h(gpui::px(CHROME_CONTROL_SIZE))
			.when(wide, |row| row.w(gpui::relative(LIST_FRACTION)))
			.child(
				ui_motion::arrival(
					if selecting { "archive-selected" } else { "archive-browsing" },
					content,
				)
				.starting_opacity(0.35),
			)
	}

	fn archive_selection_content(&self, cx: &mut Context<Self>) -> AnyElement {
		let catalog = &self.workspace.archives;
		let confirming = catalog.confirming_selection();
		let unavailable = catalog.mutation.is_some();
		let all = !catalog.rows.is_empty() && catalog.selection.ids.len() == catalog.rows.len();
		let check = selection::select_all_button(
			"select-all-archives",
			all,
			!all && !catalog.selection.ids.is_empty(),
		)
		.on_click(cx.listener(|s, _, _, cx| s.select_all_archived(cx)))
		.on_key_down(cx.listener(|s, e: &KeyDownEvent, _, cx| {
			if !e.is_held && ["enter", "space"].contains(&e.keystroke.key.as_str()) {
				cx.stop_propagation();
				s.select_all_archived(cx);
			}
		}));
		let delete = archive_action(
			"delete-archive-selection",
			Symbol::Trash,
			"Delete selected conversations and their subagents",
			catalog.confirmation.as_ref().filter(|_| confirming).map(|(_, at)| *at),
		)
		.aria_label(if confirming {
			"Permanently delete selected conversations and any subagents"
		} else {
			"Delete selected conversations and any subagents"
		})
		.when(unavailable, |d| d.opacity(0.4).cursor_default())
		.on_click(cx.listener(|s, _, _, cx| s.delete_selected_archives(cx)))
		.on_key_down(cx.listener(|s, e: &KeyDownEvent, _, cx| {
			if !e.is_held && ["enter", "space"].contains(&e.keystroke.key.as_str()) {
				cx.stop_propagation();
				s.delete_selected_archives(cx);
			}
		}));
		let selected_count = catalog.selection.ids.len();

		gpui::div()
			.id("archive-batch-bar")
			.debug_selector(|| "archive-batch-bar".into())
			.w_full()
			.min_w_0()
			.h_full()
			.flex()
			.items_center()
			.justify_between()
			.child(selection::heading(
				"archive-exit-selection",
				format!("{selected_count} {}", if unavailable { "deleting…" } else { "selected" }),
				cx,
				|s, _, cx| {
					s.dismiss_catalog_selection(cx);
				},
			))
			.child(
				ui_theme::spaced_actions()
					.child(check.smooth().enabled(!unavailable))
					.child(delete.smooth().enabled(!unavailable && selected_count > 0)),
			)
			.into_any_element()
	}

	fn archive_catalog_toolbar(&self, wide: bool, cx: &mut Context<Self>) -> impl IntoElement {
		let catalog = &self.workspace.archives;

		catalog_browser::search_toolbar(wide, "archive-search", catalog.search.as_ref())
			.id("archive-toolbar")
			.debug_selector(|| "archive-toolbar".into())
			.when(catalog.count().is_some_and(|n| n > 1), |bar| {
				bar.child(Segmented::new(
					"archive-sort",
					"Sort archive",
					[
						("Recent", "Newest updates first"),
						("Oldest", "Oldest updates first"),
						("Name", "Sort by name"),
					]
					.map(|(label, description)| {
						Choice::new(format!("archive-sort-{label}"), label, description)
					}),
					match catalog.sort {
						Sort::Recent => 0,
						Sort::Oldest => 1,
						Sort::Name => 2,
					},
					cx.listener(|s, index: &usize, _, cx| {
						s.workspace.archives.sort =
							[Sort::Recent, Sort::Oldest, Sort::Name][*index];

						s.workspace.archives.cancel_confirmation();
						cx.notify();
					}),
				))
			})
	}
}

impl AgentSurface {
	pub(in crate::shell::agent_surface) fn load_navigation_archives(
		&mut self,
		cx: &mut Context<Self>,
	) {
		self.load_archive_catalog(cx);
	}

	pub(in crate::shell::agent_surface) fn navigation_archived_items(&self) -> Vec<Item> {
		self.workspace
			.archives
			.data
			.iter()
			.flat_map(|data| {
				data.work_items.iter().filter(|w| data.archived_work_ids.contains(&w.id)).map(|w| {
					let project = data.projects.iter().find(|p| p.agent_ids.contains(&w.id));
					let assistant = data.assistant.agent_id.as_ref() == Some(&w.id);

					Item {
						external: None,
						assignment: None,
						id: w.id.clone(),
						title: Self::conversation_label_in(Some(data), w),
						location: Item::location_label(assistant, project),
						project: project.map(|p| p.id.clone()),
						updated: w.updated_at_micros,
						draft: false,
						assistant,
						archived: true,
						state: "Archived".into(),
					}
				})
			})
			.collect()
	}
}

#[derive(Clone, Copy, Default, Eq, PartialEq)]
enum Sort {
	#[default]
	Recent,
	Oldest,
	Name,
}

fn finish_archive_selection(
	ids: &[String],
	s: &mut AgentSurface,
	deleted: &[String],
	refusal: Option<String>,
) {
	if s.workspace.archives.selection.ids.is_empty() {
		s.workspace.archives.clear_selection();
	}
	if s.workspace.archives.viewed.as_ref().is_some_and(|id| deleted.contains(id)) {
		s.workspace.archives.viewed = None;
	}

	let remaining = ids.len() - deleted.len();

	if remaining > 0 {
		s.archive_action_error(
			&ids.iter().filter(|id| !deleted.contains(id)).cloned().collect::<Vec<_>>(),
			format!(
				"{remaining} not deleted. {}",
				refusal.as_deref().unwrap_or("Check the selection before retrying.")
			),
		);
	}
}

fn message_excerpt(items: impl DoubleEndedIterator<Item = AgentTimelineContent>) -> Option<String> {
	let text = items.rev().find_map(|item| match item {
		AgentTimelineContent::Item { kind, text, phase, .. }
			if matches!(kind.as_str(), "userMessage" | "agentMessage")
				&& phase.as_deref() != Some("commentary")
				&& !text.trim().is_empty() =>
			Some(text),
		AgentTimelineContent::Speech { text, .. } if !text.trim().is_empty() => Some(text),
		_ => None,
	})?;
	let mut chars = text.trim().chars();
	let mut excerpt: String = chars.by_ref().take(1_600).collect();

	if chars.next().is_some() {
		excerpt.push('…')
	}

	Some(excerpt)
}

fn archive_action(
	id: impl Into<gpui::SharedString>,
	symbol: Symbol,
	label: &'static str,
	confirmation_started: Option<Instant>,
) -> Stateful<Div> {
	let hint = if confirmation_started.is_some() {
		"Deletion is permanent and includes any subagents."
	} else {
		label
	};

	ui_theme::inline_icon_button(id, label).hover_hint(hint).child(ConfirmationNudge {
		started: confirmation_started,
		child: workspace_symbols::icon_sized(symbol, NAVIGATION_ACTION_SIZE),
	})
}

#[cfg(test)]
mod tests {
	use std::{
		thread,
		time::{Duration, Instant},
	};

	use futures_util::{SinkExt as _, StreamExt as _};
	use gpui::{AppContext as _, Focusable as _, IntoElement};
	use tokio_tungstenite::tungstenite::Message;

	use crate::shell::{
		agent_surface::{
			archive::catalog::{
				AgentActionDto, AgentArchiveResult, AgentSnapshotDto, AgentSnapshotResult,
				AgentSurface, AgentTimelineResult, BTreeSet, ComposerInput, Context, Entity,
				EntityId, ParentElement, WireText, catalog_browser, ui_theme,
			},
			native_timeline::Binding,
			wire_test_support,
			wire_test_support::SERVER,
		},
		tests,
	};
	use decodex_protocol::{
		AgentTimelineContent, AgentTimelineEntry, AgentTimelinePage, CURRENT_VERSION,
		ClientMessage, CommandPayload, QueryPayload, QueryResultEnvelope, QueryResultPayload,
		ServerId, ServerMessage,
	};

	struct ArchiveView(Entity<AgentSurface>, bool);
	impl gpui::Render for ArchiveView {
		fn render(
			&mut self,
			window: &mut gpui::Window,
			cx: &mut Context<Self>,
		) -> impl IntoElement {
			self.0.update(cx, |s, cx| {
				if self.1 {
					s.render_navigation_sidebar(window, cx)
				} else {
					s.render_archive_catalog(window.viewport_size().width, cx)
				}
			})
		}
	}

	fn bulk_archive_surface(cx: &mut Context<AgentSurface>) -> AgentSurface {
		let mut s = AgentSurface::new(cx);

		s.visual_workspace_fixture(cx);
		s.composer.update(cx, |i, cx| i.set_content("Keep Main draft", cx));
		s.open_archive_catalog(cx);

		s.workspace.archives.feedback = None;

		let mut data = s.snapshot.clone().unwrap();

		for (id, title, parent) in [
			("parent", "Remove parent", None),
			("child", "Remove child", Some("parent")),
			("keep", "Keep this one", None),
		] {
			let mut item = data.work_items[0].clone();

			item.id = id.into();
			item.title = title.into();
			item.parent_goal_id = parent.map(str::to_owned);
			item.codex_thread_id = Some(format!("native-{id}"));

			data.work_items.push(item);
			data.archived_work_ids.insert(id.into());
		}

		s.workspace.archives.data = Some(data);

		s
	}

	#[gpui::test]
	fn shift_click_selects_the_visible_range_in_current_order(cx: &mut gpui::TestAppContext) {
		let (view, visual) = cx.add_window_view(|_, cx| {
			let surface = cx.new(bulk_archive_surface);

			cx.observe(&surface, |_, _, cx| cx.notify()).detach();

			ArchiveView(surface, false)
		});
		let surface = view.read_with(visual, |view, _| view.0.clone());

		visual.update(crate::ui_frame::draw_current_frame);

		let click = |visual: &mut gpui::VisualTestContext, selector, shift| {
			let target = visual.debug_bounds(selector).unwrap();

			visual.simulate_click(target.center(), gpui::Modifiers { shift, ..Default::default() });
			visual.update(crate::ui_frame::draw_current_frame);
		};

		click(visual, "archive-sort-Name", false);
		click(visual, "archive-title-parent", false);
		click(visual, "archive-title-keep", true);

		surface.read_with(visual, |s, _| {
			assert_eq!(
				s.workspace.archives.selection.ids,
				BTreeSet::from(["child".into(), "keep".into(), "parent".into()])
			)
		});

		let search = surface.read_with(visual, |s, _| s.workspace.archives.search.clone().unwrap());

		search.update(visual, |input, cx| input.set_content("Remove", cx));
		visual.update(crate::ui_frame::draw_current_frame);

		click(visual, "archive-title-child", true);
		click(visual, "archive-title-parent", true);

		surface.read_with(visual, |s, _| {
			assert_eq!(
				s.workspace.archives.selection.ids,
				BTreeSet::from(["child".into(), "parent".into()])
			)
		});
	}

	#[gpui::test]
	fn archive_bulk_delete_confirms_exact_filtered_selection_and_keeps_failures_selected(
		cx: &mut gpui::TestAppContext,
	) {
		cx.background_executor.allow_parking();

		let (view, visual) = cx.add_window_view(|_, cx| {
			let surface = cx.new(bulk_archive_surface);

			cx.observe(&surface, |_, _, cx| cx.notify()).detach();

			ArchiveView(surface, false)
		});

		visual.simulate_resize(gpui::size(gpui::px(700.), gpui::px(600.)));

		let surface = view.read_with(visual, |v, _| v.0.clone());
		let active = surface.read_with(visual, |s, _| s.snapshot.clone().unwrap());
		let expected = active.clone();
		let mut remaining =
			surface.read_with(visual, |s, _| s.workspace.archives.data.clone().unwrap());

		remaining.work_items.retain(|w| w.id != "parent");
		remaining.archived_work_ids.remove("parent");

		let (_root, profile, server) = wire_test_support::fixture(move |listener| {
			serve_batch_deletion(listener, remaining, active)
		});

		surface.update(visual, |s, _| s.profile = Some(profile));

		visual.update(crate::ui_frame::draw_current_frame);

		let sort_before = visual.debug_bounds("archive-sort-Name").unwrap();
		let viewport_before = visual.debug_bounds("archive-viewport").unwrap();
		let search_before = visual.debug_bounds("archive-search").unwrap();
		let search = surface.read_with(visual, |s, _| s.workspace.archives.search.clone().unwrap());

		search.update(visual, |input, cx| input.set_content("Remove", cx));
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("select-all-archives").is_none());

		select_filtered_archives(visual, &surface, search);

		visual.update(crate::ui_frame::draw_current_frame);

		assert_eq!(
			visual.debug_bounds("archive-sort-Name").unwrap(),
			sort_before,
			"selection must not move the toolbar"
		);
		assert_eq!(visual.debug_bounds("archive-search").unwrap(), search_before);

		let bar = visual.debug_bounds("archive-batch-bar").unwrap();
		let viewport = visual.debug_bounds("archive-viewport").unwrap();

		assert_eq!(viewport, viewport_before, "selection must not shrink the viewport");
		assert!(bar.bottom() <= search_before.top(), "selection controls are in the header");

		let delete = visual.debug_bounds("delete-archive-selection").unwrap();

		visual.simulate_click(delete.center(), Default::default());
		surface.read_with(visual, |s, _| {
			assert!(s.workspace.archives.confirming_selection());
			assert!(s.workspace.archives.mutation.is_none());
		});
		visual.update(crate::ui_frame::draw_current_frame);

		let notice = visual.debug_bounds("selection-deletion-notice").unwrap();

		assert!(notice.top() >= search_before.bottom());
		assert!(notice.bottom() <= visual.debug_bounds("archive-viewport").unwrap().top());
		assert_eq!(visual.debug_bounds("archive-search"), Some(search_before));
		assert_eq!(visual.debug_bounds("delete-archive-selection"), Some(delete));

		let child = visual.debug_bounds("archive-title-child").unwrap();

		visual.simulate_click(child.center(), Default::default());
		surface.read_with(visual, |s, _| {
			assert!(s.workspace.archives.confirmation.is_none());
			assert!(s.workspace.archives.viewed.is_none(), "checking a row must not open it");
		});
		visual.update(crate::ui_frame::draw_current_frame);

		let child = visual.debug_bounds("archive-title-child").unwrap();

		visual.simulate_click(child.center(), Default::default());
		visual.update(crate::ui_frame::draw_current_frame);
		visual.simulate_click(delete.center(), Default::default());
		visual.update(crate::ui_frame::draw_current_frame);
		visual.simulate_click(delete.center(), Default::default());

		let until = Instant::now() + Duration::from_secs(5);

		while surface.read_with(visual, |s, _| s.workspace.archives.mutation.is_some()) {
			visual.run_until_parked();

			assert!(Instant::now() < until, "batch timed out");

			thread::sleep(Duration::from_millis(5));
		}

		server.join().unwrap();
		visual.update(crate::ui_frame::draw_current_frame);
		surface.read_with(visual, |s, cx| {
			assert_eq!(s.workspace.archives.selection.ids, BTreeSet::from(["child".into()]));
			assert!(s.workspace.archives.feedback.as_ref().unwrap().starts_with("1 not deleted"));
			assert_eq!(s.snapshot.as_ref(), Some(&expected));
			assert_eq!(s.composer.read(cx).content(), "Keep Main draft");
			assert!(s.workspace.archives.archived_work("keep").is_some());
		});

		assert!(visual.debug_bounds("archived-parent").is_none());
	}

	fn select_filtered_archives(
		visual: &mut gpui::VisualTestContext,
		surface: &Entity<AgentSurface>,
		search: Entity<ComposerInput>,
	) {
		let first = visual.debug_bounds("archive-title-parent").unwrap();

		visual.simulate_click(first.center(), Default::default());
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("select-all-archives").is_some());
		assert!(visual.debug_bounds("delete-archive-selection").is_some());

		let child_row = visual.debug_bounds("archive-title-child").unwrap();

		visual.simulate_click(child_row.center(), Default::default());
		surface.read_with(visual, |s, _| {
			assert!(s.workspace.archives.viewed.is_none(), "selection must not open a chat");
			assert_eq!(s.workspace.archives.selection.ids.len(), 2);
		});

		thread::sleep(Duration::from_millis(240));

		visual.update(crate::ui_frame::draw_current_frame);

		let all = visual.debug_bounds("select-all-archives").unwrap();

		visual.simulate_click(all.center(), Default::default());
		visual.update(crate::ui_frame::draw_current_frame);

		assert_eq!(visual.debug_bounds("select-all-archives"), Some(all));

		surface.read_with(visual, |s, _| assert!(s.workspace.archives.selection.ids.is_empty()));
		search.update(visual, |input, cx| input.set_content("no-match", cx));
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("delete-archive-selection").is_none());

		search.update(visual, |input, cx| input.set_content("Remove", cx));
		visual.update(crate::ui_frame::draw_current_frame);

		let first = visual.debug_bounds("archive-title-parent").unwrap();

		visual.simulate_click(first.center(), Default::default());

		thread::sleep(Duration::from_millis(240));

		visual.update(crate::ui_frame::draw_current_frame);

		let all = visual.debug_bounds("select-all-archives").unwrap();

		visual.simulate_click(all.center(), Default::default());
		surface.read_with(visual, |s, _| {
			assert_eq!(
				s.workspace.archives.selection.ids,
				BTreeSet::from(["child".into(), "parent".into()])
			)
		});
	}

	#[gpui::test]
	fn archive_search_keeps_its_size_and_clear_restores_list_and_focus(
		cx: &mut gpui::TestAppContext,
	) {
		let (shell, visual) = tests::open_shell(cx);

		visual.simulate_resize(gpui::size(gpui::px(1_280.), gpui::px(900.)));

		let input = shell.update(visual, |shell, cx| {
			shell.agent.update(cx, |s, cx| {
				s.visual_workspace_fixture(cx);
				s.open_archive_catalog(cx);

				let mut data = s.snapshot.clone().unwrap();
				let mut archived = data.work_items[0].clone();

				archived.id = "single-result".into();
				*data.archived_work_ids = BTreeSet::from([archived.id.clone()]);

				data.work_items.push(archived);

				s.workspace.archives.data = Some(data);
				s.workspace.archives.feedback = None;

				s.workspace.archives.search.clone().unwrap()
			})
		});

		visual.update(crate::ui_frame::draw_current_frame);

		let panel = visual.debug_bounds("workspace-overlay-panel").unwrap();

		assert_eq!(panel.size, gpui::size(gpui::px(1_000.), gpui::px(480.)));
		assert!(visual.debug_bounds("archive-sort").is_none());

		let field = visual.debug_bounds("archive-search").unwrap();
		let row = visual.debug_bounds("archived-single-result").unwrap();
		let title = visual.debug_bounds("archive-title-single-result").unwrap();
		let date = visual.debug_bounds("catalog-date-single-result").unwrap();

		assert!(visual.debug_bounds("archive-time-single-result").is_none());
		assert_eq!(row.left(), field.left());
		assert!((row.right() - field.right()).abs() <= gpui::px(1.));
		assert_eq!(date.top() - field.bottom(), gpui::px(8.));
		assert_eq!(title.left(), date.left());
		assert!(date.bottom() <= row.top());

		input.update(visual, |i, cx| i.set_content("qzx-no-match", cx));
		visual.update(crate::ui_frame::draw_current_frame);

		assert_eq!(visual.debug_bounds("workspace-overlay-panel"), Some(panel));

		let clear = visual.debug_bounds("catalog-clear-search").expect("recovery action");

		assert!(panel.contains(&clear.center()));

		visual.simulate_click(clear.center(), Default::default());
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("empty-list-title").is_none());

		visual.update(|window, cx| {
			assert!(input.read(cx).content().is_empty());
			assert!(input.focus_handle(cx).is_focused(window));
		});

		shell.update(visual, |shell, cx| {
			shell.agent.update(cx, |s, cx| {
				let catalog = &mut s.workspace.archives;

				catalog.data.as_mut().unwrap().archived_work_ids.clear();

				catalog.revision += 1;

				cx.notify();
			})
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("empty-list-title").is_some());
		assert!(visual.debug_bounds("archive-search").is_none());
		assert!(visual.debug_bounds("catalog-clear-search").is_none());
		assert_eq!(visual.debug_bounds("workspace-overlay-panel"), Some(panel));

		shell.update(visual, |shell, cx| {
			shell.agent.update(cx, |s, cx| {
				let catalog = &mut s.workspace.archives;
				let data = catalog.data.as_mut().unwrap();

				for index in 0..16 {
					let mut item = data.work_items[0].clone();

					item.id = format!("archived-{index}");

					data.archived_work_ids.insert(item.id.clone());
					data.work_items.push(item);
				}

				catalog.revision += 1;

				cx.notify();
			})
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("archive-sort").is_some());
		assert_eq!(visual.debug_bounds("workspace-overlay-panel"), Some(panel));
	}

	#[gpui::test]
	fn archive_layout_adapts_without_hiding_or_separating_actions(cx: &mut gpui::TestAppContext) {
		let (_view, visual) = cx.add_window_view(|_, cx| {
			let surface = cx.new(AgentSurface::new);

			surface.update(cx, |s, cx| {
				s.visual_workspace_fixture(cx);

				let mut data = s.snapshot.clone().unwrap();
				let mut item = data.work_items[0].clone();

				item.title =
					"Review the release plan and check the remaining acceptance work".into();

				for id in ["layout", "short-project", "no-project"] {
					item.id = id.into();

					if id == "no-project" {
						item.title = "Lunch".into();
						item.codex_thread_id = None;
					}

					data.work_items.push(item.clone());
					data.archived_work_ids.insert(id.into());

					item.updated_at_micros -= 1;
				}

				data.projects =
					[("layout", "A project with a long display name"), ("short-project", "AI")]
						.map(|(id, name)| decodex_protocol::ProjectDto {
							id: id.into(),
							name: name.into(),
							native_project_id: None,
							lead_agent_id: None,
							directory: format!("/tmp/{id}"),
							agent_ids: vec![id.into()],
						})
						.into();
				s.workspace.archives.data = Some(data);
			});

			ArchiveView(surface, false)
		});

		for width in [1_600., 900., 500., 360.] {
			visual.simulate_resize(gpui::size(gpui::px(width), gpui::px(720.)));
			visual.update(crate::ui_frame::draw_current_frame);

			let body = visual.debug_bounds("archive-browser-content").unwrap();
			let search = visual.debug_bounds("archive-search").unwrap();
			let sort = visual.debug_bounds("archive-sort").unwrap();

			assert_eq!(search.size.height, sort.size.height, "matching control heights");

			if width >= 500. {
				assert_eq!(search.center().y, sort.center().y, "aligned search and sorting");
			}

			let row = visual.debug_bounds("archived-layout").unwrap();
			let heading = visual.debug_bounds("catalog-date-layout").unwrap();
			let title = visual.debug_bounds("archive-title-layout").unwrap();
			let actions = visual.debug_bounds("archive-actions-layout").unwrap();
			let restore = visual.debug_bounds("unarchive-layout").unwrap();
			let delete = visual.debug_bounds("delete-archive-layout").unwrap();
			let short_title = visual.debug_bounds("archive-title-no-project").unwrap();
			let short_actions = visual.debug_bounds("archive-actions-no-project").unwrap();
			let selection_space = gpui::px(catalog_browser::ROW_GAP);

			assert_eq!(short_actions.left() - short_title.right(), selection_space);
			assert_eq!(short_actions.right(), actions.right());
			assert_eq!(actions.right(), row.right() - gpui::px(catalog_browser::ROW_INSET));
			assert!(row.left() >= body.left() && row.right() <= body.right());
			assert!(title.right() < actions.left(), "text does not cross actions at {width}");
			assert!(restore.left() >= actions.left() && delete.right() <= actions.right());
			assert_eq!(delete.left(), restore.right());
			assert_eq!(delete.size.width, gpui::px(ui_theme::CHROME_CONTROL_SIZE));
			assert!(heading.bottom() <= row.top(), "date labels stay above their group");
			assert_eq!(
				title.left(),
				search.left() + gpui::px(catalog_browser::ROW_INSET),
				"title starts at the list inset"
			);
			assert_eq!(heading.left(), title.left());

			if width >= 760. {
				assert_eq!(actions.left() - title.right(), selection_space);

				let detail = visual.debug_bounds("archive-preview").unwrap();
				let article = visual.debug_bounds("catalog-preview-article").unwrap();

				assert!(
					(article.center().y - body.center().y).abs() <= gpui::px(1.),
					"{article:?} in {body:?}"
				);
				assert_eq!(row.size.height, gpui::px(ui_theme::CONTROL_SIZE));
				assert!(restore.size.height >= gpui::px(ui_theme::CHROME_CONTROL_SIZE));
				assert!(row.right() < detail.left() && detail.right() <= body.right());
				assert!(
					visual.debug_bounds("archive-project-layout").is_none(),
					"project is in the preview"
				);
				assert!(visual.debug_bounds("preview-archive-layout").is_none());

				continue;
			}

			let project = visual.debug_bounds("archive-project-layout").unwrap();
			let time = visual.debug_bounds("archive-time-layout").unwrap();

			assert!(project.top() >= title.bottom());
			assert_eq!(project.center().y, time.center().y);
			assert!(time.bottom() <= row.bottom());
			assert_eq!(actions.left() - title.right(), selection_space);
			assert!(visual.debug_bounds("preview-archive-layout").is_some());
		}
	}

	#[gpui::test]
	fn archive_distinguishes_same_named_side_chats_by_source(cx: &mut gpui::TestAppContext) {
		let (view, visual) = cx.add_window_view(|_, cx| {
			let surface = cx.new(AgentSurface::new);

			cx.observe(&surface, |_, _, cx| cx.notify()).detach();

			surface.update(cx, |s, cx| {
				s.visual_workspace_fixture(cx);
				s.open_archive_catalog(cx);

				let mut data = s.snapshot.clone().unwrap();

				for (source_id, source_name, side_id) in [
					("agent", "Shipping plan", "shipping-side"),
					("release", "Log review", "review-side"),
				] {
					let source = data.work_items.iter_mut().find(|w| w.id == source_id).unwrap();
					let source_thread = format!("native-{source_id}");

					source.codex_thread_id = Some(source_thread.clone());

					let mut side = source.clone();
					let side_thread = format!("native-{side_id}");

					side.id = side_id.into();
					side.codex_thread_id = Some(side_thread.clone());

					data.conversation_titles.insert(source_thread, source_name.into());
					data.conversation_titles.insert(side_thread, "Side chat 1".into());
					data.side_chat_sources.insert(side_id.into(), source_id.into());
					data.work_items.push(side);
					data.archived_work_ids.insert(side_id.into());
				}

				data.archived_work_ids.insert("release".into());

				s.workspace.archives.data = Some(data);
			});

			ArchiveView(surface, false)
		});

		for width in [1_200., 650.] {
			visual.simulate_resize(gpui::size(gpui::px(width), gpui::px(760.)));
			visual.update(crate::ui_frame::draw_current_frame);

			for (row, title, source) in [
				(
					"archived-shipping-side",
					"archive-title-shipping-side",
					"archive-source-shipping-side",
				),
				("archived-review-side", "archive-title-review-side", "archive-source-review-side"),
			] {
				let row = visual.debug_bounds(row).unwrap();
				let title = visual.debug_bounds(title).unwrap();
				let source = visual.debug_bounds(source).unwrap();

				assert!(title.bottom() <= source.top());
				assert!(row.contains(&source.center()));
			}
		}

		let surface = view.read_with(visual, |view, _| view.0.clone());

		surface.update(visual, |s, _| {
			let catalog = &mut s.workspace.archives;

			for (query, id, caption) in [
				("side chat 1 SHIPPING PLAN", "shipping-side", "From Shipping plan"),
				("side chat 1 log review", "review-side", "From Log review"),
			] {
				catalog.prepare_rows(&query.to_lowercase());

				let [row] = catalog.rows.as_ref() else { panic!("one archive search hit") };

				assert_eq!(row.id, id);
				assert_eq!(row.title, "Side chat 1");
				assert_eq!(row.source.as_deref(), Some(caption));
				assert!(row.metadata.starts_with(caption));
			}
		});
	}

	#[gpui::test]
	fn archive_search_matches_visible_project_and_agent_names(cx: &mut gpui::TestAppContext) {
		let (view, visual) = cx.add_window_view(|_, cx| {
			let surface = cx.new(AgentSurface::new);

			cx.observe(&surface, |_, _, cx| cx.notify()).detach();

			surface.update(cx, |s, cx| {
				s.visual_workspace_fixture(cx);
				s.composer.update(cx, |input, cx| input.set_content("Keep this draft", cx));

				let mut data = s.snapshot.clone().unwrap();

				for (id, title) in [
					("design", "Design review"),
					("reading", "Reading plan"),
					("other", "Another design"),
				] {
					let mut item = data.work_items[0].clone();

					item.id = id.into();
					item.title = format!(
						"First prompt for {id}, saved before the conversation was renamed."
					);

					let thread = format!("native-{id}");

					item.codex_thread_id = Some(thread.clone());

					data.conversation_titles.insert(thread, title.into());
					data.work_items.push(item);
					data.archived_work_ids.insert(id.into());
				}

				data.projects = vec![decodex_protocol::ProjectDto {
					id: "books".into(),
					name: "Reading corner".into(),
					native_project_id: None,
					lead_agent_id: None,
					directory: "/tmp/books".into(),
					agent_ids: vec!["design".into(), "reading".into()],
				}];
				s.workspace.archives.data = Some(data);
				s.workspace.archives.search =
					Some(cx.new(|cx| {
						ComposerInput::with_placeholder(48, "Search", "Search archive", cx)
					}));
			});

			ArchiveView(surface, false)
		});
		let surface = view.read_with(visual, |v, _| v.0.clone());

		for (query, expected) in [
			("READING CORNER", [true, true, false]),
			("design reading", [true, false, false]),
			("first prompt", [false; 3]),
		] {
			surface.update(visual, |s, cx| {
				s.workspace
					.archives
					.search
					.as_ref()
					.unwrap()
					.update(cx, |input, cx| input.set_content(query, cx));
				cx.notify();
			});
			visual.update(crate::ui_frame::draw_current_frame);

			for (selector, present) in ["unarchive-design", "unarchive-reading", "unarchive-other"]
				.into_iter()
				.zip(expected)
			{
				assert_eq!(visual.debug_bounds(selector).is_some(), present, "query: {query}");
			}
		}

		surface.read_with(visual, |s, cx| {
			assert_eq!(s.composer.read(cx).content(), "Keep this draft");
			assert!(s.workspace.archives.mutation.is_none());
		});
	}

	#[gpui::test]
	fn archive_hover_previews_click_selects_and_open_is_explicit(cx: &mut gpui::TestAppContext) {
		let (view, visual) = cx.add_window_view(|_, cx| {
			let surface = cx.new(AgentSurface::new);

			cx.observe(&surface, |_, _, cx| cx.notify()).detach();

			surface.update(cx, |s, cx| {
				s.visual_workspace_fixture(cx);
				s.composer.update(cx, |i, cx| i.set_content("Keep the draft", cx));

				let mut data = s.snapshot.clone().unwrap();

				for (id, title, time) in
					[("z", "Zeta", 3), ("a", "Alpha", 2), ("b", "Beta", -86_400_000_000)]
				{
					let mut item = data.work_items[0].clone();

					item.id = id.into();
					item.codex_thread_id = Some(format!("native-{id}"));
					item.title = title.into();
					item.updated_at_micros = time;

					data.work_items.push(item);
					data.archived_work_ids.insert(id.into());
				}

				s.workspace.archives.data = Some(data);
			});

			ArchiveView(surface, false)
		});
		let surface = view.read_with(visual, |v, _| v.0.clone());

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("archived-z").is_some());
		assert!(visual.debug_bounds("catalog-date-z").is_some());
		assert!(visual.debug_bounds("catalog-date-a").is_none());
		assert!(visual.debug_bounds("catalog-date-b").is_some());

		let button = visual.debug_bounds("delete-archive-z").unwrap();

		visual.simulate_click(button.center(), Default::default());
		surface.read_with(visual, |s, cx| {
			assert!(s.workspace.archives.confirming("z"));
			assert!(s.workspace.archives.viewed.is_none());
			assert!(s.workspace.archives.mutation.is_none());
			assert_eq!(s.composer.read(cx).content(), "Keep the draft");
		});
		visual.update(crate::ui_frame::draw_current_frame);

		let name = visual.debug_bounds("archive-sort-Name").unwrap();

		visual.simulate_click(name.center(), Default::default());
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("catalog-date-z").is_none());
		assert!(visual.debug_bounds("catalog-date-b").is_none());

		surface.read_with(visual, |s, _| {
			assert!(s.workspace.archives.confirmation.is_none());
			assert_eq!(
				s.workspace.archives.rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
				vec!["a", "b", "z"]
			);
		});

		let row = visual.debug_bounds("archive-title-a").unwrap();

		visual.simulate_click(row.center(), Default::default());
		visual.update(crate::ui_frame::draw_current_frame);
		surface.read_with(visual, |s, _| {
			assert!(s.workspace.archives.selection.ids.contains("a"));
			assert!(s.workspace.archives.viewed.is_none());
		});

		let other = visual.debug_bounds("archive-title-b").unwrap();

		visual.simulate_mouse_move(other.center(), None, Default::default());
		surface.read_with(visual, |s, _| {
			assert_eq!(s.workspace.archives.preview.as_deref(), Some("b"));
			assert!(s.workspace.archives.selection.ids.contains("a"));
			assert!(s.workspace.archives.viewed.is_none());
		});
		visual.simulate_resize(gpui::size(gpui::px(600.), gpui::px(600.)));
		visual.update(crate::ui_frame::draw_current_frame);

		let preview = visual.debug_bounds("preview-archive-a").unwrap();

		visual.simulate_click(preview.center(), Default::default());
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("archive-preview").is_some());
		assert!(visual.debug_bounds("archive-list").is_none());

		surface.read_with(visual, |s, _| {
			assert_eq!(s.workspace.archives.preview.as_deref(), Some("a"));
			assert!(s.workspace.archives.viewed.is_none());
		});

		let back = visual.debug_bounds("archive-preview-back").unwrap();

		visual.simulate_click(back.center(), Default::default());
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("archive-list").is_some());

		let open = visual.debug_bounds("open-archive-b").unwrap();

		visual.simulate_click(open.center(), Default::default());
		surface.read_with(visual, |s, _| {
			assert_eq!(s.workspace.archives.viewed.as_deref(), Some("b"));
			assert!(!s.workspace.archives.selection.ids.contains("b"));
		});
	}

	fn single_archive_surface(cx: &mut Context<AgentSurface>) -> AgentSurface {
		let mut s = AgentSurface::new(cx);

		s.visual_workspace_fixture(cx);
		s.composer.update(cx, |i, cx| i.set_content("Preserve Main draft", cx));

		let mut data = s.snapshot.clone().unwrap();
		let mut item = data.work_items[0].clone();

		item.id = "discard".into();
		item.codex_thread_id = Some("native-discard".into());

		data.work_items.push(item);
		data.archived_work_ids.insert("discard".into());

		s.workspace.archives.data = Some(data);

		s
	}

	#[gpui::test]
	fn archive_second_delete_click_sends_once_and_removes_only_the_confirmed_row(
		cx: &mut gpui::TestAppContext,
	) {
		check_archive_two_click_deletion(cx, false);
	}

	#[gpui::test]
	fn sidebar_archive_opens_catalog_with_confirmed_deletion(cx: &mut gpui::TestAppContext) {
		check_archive_two_click_deletion(cx, true);
	}

	fn check_archive_two_click_deletion(cx: &mut gpui::TestAppContext, sidebar: bool) {
		cx.background_executor.allow_parking();

		let (view, visual) = cx.add_window_view(|_, cx| {
			let surface = cx.new(single_archive_surface);

			cx.observe(&surface, |_, _, cx| cx.notify()).detach();

			cx.subscribe(
				&surface,
				|view: &mut ArchiveView,
				 _,
				 event: &crate::shell::agent_surface::CatalogEvent,
				 cx| {
					if matches!(
						event,
						crate::shell::agent_surface::CatalogEvent::Open(
							crate::shell::agent_surface::Catalog::Archived
						)
					) {
						view.1 = false;

						cx.notify();
					}
				},
			)
			.detach();

			ArchiveView(surface, sidebar)
		});

		visual.simulate_resize(gpui::size(gpui::px(700.), gpui::px(600.)));

		let surface = view.read_with(visual, |v, _| v.0.clone());
		let active = surface.read_with(visual, |s, _| s.snapshot.clone().unwrap());
		let expected = active.clone();
		let (_root, profile, server) = archive_delete_server(active);

		if sidebar {
			visual.update(crate::ui_frame::draw_current_frame);

			let archive = visual.debug_bounds("archive-browser").unwrap();

			visual.simulate_click(archive.center(), Default::default());
		}

		surface.update(visual, |s, _| s.profile = Some(profile));

		visual.update(crate::ui_frame::draw_current_frame);

		let delete = "delete-archive-discard";

		assert!(visual.debug_bounds("unarchive-discard").is_some());

		let button = visual.debug_bounds(delete).unwrap();

		visual.simulate_click(button.center(), Default::default());
		surface.read_with(visual, |s, _| {
			assert!(s.workspace.archives.mutation.is_none());
			assert!(s.workspace.archives.confirming("discard"));
		});
		visual.update(crate::ui_frame::draw_current_frame);

		let confirmed = visual.debug_bounds(delete).unwrap();

		assert_eq!(confirmed, button, "confirmation must keep its click target");

		surface.read_with(visual, |s, _| {
			assert!(
				s.workspace.archives.confirming("discard"),
				"confirmation expired during render"
			);
		});
		visual.simulate_click(confirmed.center(), Default::default());
		surface.read_with(visual, |s, _| {
			assert!(
				s.workspace.archives.confirmation.is_none(),
				"second click must leave confirmation"
			)
		});

		let until = Instant::now() + Duration::from_secs(5);

		loop {
			visual.run_until_parked();

			if surface.read_with(visual, |s, _| s.workspace.archives.mutation.is_none()) {
				break;
			}

			assert!(Instant::now() < until, "delete request timed out");

			thread::sleep(Duration::from_millis(5));
		}

		server.join().unwrap();
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds(delete).is_none());

		surface.read_with(visual, |s, cx| {
			assert_eq!(s.snapshot.as_ref(), Some(&expected));
			assert_eq!(s.composer.read(cx).content(), "Preserve Main draft");
			assert!(s.workspace.archives.viewed.is_none());
			assert!(s.workspace.archives.feedback.is_none());
		});
	}

	#[gpui::test]
	fn archive_footer_deletes_the_bound_thread_without_opening_the_catalog(
		cx: &mut gpui::TestAppContext,
	) {
		cx.background_executor.allow_parking();

		struct Footer(Entity<AgentSurface>);

		impl gpui::Render for Footer {
			fn render(&mut self, _: &mut gpui::Window, cx: &mut Context<Self>) -> impl IntoElement {
				self.0.update(cx, |s, cx| {
					gpui::div()
						.children(s.conversation_work().map(|work| s.archive_notice(&work, cx)))
				})
			}
		}

		let (view, visual) = cx.add_window_view(|_, cx| {
			let surface = cx.new(|cx| {
				let mut s = single_archive_surface(cx);

				s.selected = Some("discard".into());
				s.snapshot = s.workspace.archives.data.take();

				s
			});

			cx.observe(&surface, |_, _, cx| cx.notify()).detach();

			Footer(surface)
		});
		let surface = view.read_with(visual, |v, _| v.0.clone());
		let active = surface.read_with(visual, |s, _| {
			let mut active = s.snapshot.clone().unwrap();

			active.archived_work_ids.clear();
			active.work_items.retain(|w| w.id != "discard");

			active
		});
		let (_root, profile, server) = archive_delete_server(active);

		visual.update(crate::ui_frame::draw_frame);

		let restore = visual.debug_bounds("unarchive-discard").expect("footer restore");
		let delete = visual.debug_bounds("delete-archive-discard").expect("footer delete");
		let bar = visual.debug_bounds("archive-banner").unwrap();
		let lock = visual.debug_bounds("composer-input-lock").unwrap();
		let label = visual.debug_bounds("status-row-detail").unwrap();

		assert_eq!(lock.size.width, delete.size.width);
		assert_eq!(lock.center().x - bar.left(), bar.right() - delete.center().x);
		assert_eq!(delete.right(), bar.right());
		assert_eq!(label.center().x, bar.center().x);
		assert_eq!(restore.right(), delete.left());

		visual.simulate_click(delete.center(), Default::default());

		surface.update(visual, |s, _| {
			assert!(s.workspace.archives.confirming("discard"));
			assert!(s.workspace.archives.mutation.is_none());
			assert!(s.workspace.archives.data.is_none());

			s.profile = Some(profile);
		});

		visual.update(crate::ui_frame::draw_frame);

		assert_eq!(visual.debug_bounds("delete-archive-discard"), Some(delete));

		visual.simulate_click(delete.center(), Default::default());

		let deadline = Instant::now() + Duration::from_secs(5);

		while surface.read_with(visual, |s, _| s.workspace.archives.mutation.is_some()) {
			visual.run_until_parked();

			assert!(Instant::now() < deadline);

			thread::sleep(Duration::from_millis(5));
		}

		server.join().unwrap();
		surface.read_with(visual, |s, _| {
			assert_ne!(s.selected.as_deref(), Some("discard"));
			assert!(s.workspace.archives.archived_work("discard").is_none());
		});
	}

	fn archive_delete_server(
		active: AgentSnapshotDto,
	) -> (tempfile::TempDir, decodex_protocol::ClientProfile, std::thread::JoinHandle<()>) {
		wire_test_support::fixture(move |listener| async move {
			for step in 0..3 {
				let mut socket = wire_test_support::accept(&listener).await;
				let Message::Text(text) = socket.next().await.unwrap().unwrap() else {
					panic!("request")
				};
				let request: ClientMessage = serde_json::from_str(&text).unwrap();
				let result = if step == 0 {
					let ClientMessage::Command(command) = request else { panic!("delete command") };

					assert!(
						matches!(&command.payload,CommandPayload::Agent {action} if matches!(&**action,AgentActionDto::DeleteArchivedThread {work_id,thread_id} if work_id.as_str()=="discard" && thread_id.as_str()=="native-discard"))
					);

					let receipt = ServerMessage::CommandReceipt(decodex_protocol::CommandReceipt {
						version: CURRENT_VERSION,
						server_id: ServerId::new(SERVER).unwrap(),
						client_command_id: command.client_command_id.clone(),
						idempotency_key: command.idempotency_key.clone(),
						disposition: decodex_protocol::ReceiptDisposition::Executed,
						original_client_command_id: command.client_command_id.clone(),
					});

					socket
						.send(Message::Text(serde_json::to_string(&receipt).unwrap().into()))
						.await
						.unwrap();

					ServerMessage::CommandResult(decodex_protocol::CommandResultEnvelope {
						version: CURRENT_VERSION,
						server_id: ServerId::new(SERVER).unwrap(),
						client_command_id: command.client_command_id,
						idempotency_key: command.idempotency_key,
						outcome: decodex_protocol::CommandOutcome::Succeeded,
						entity_revision: Some(decodex_protocol::EntityRevision(0)),
						payload: Some(decodex_protocol::ResultPayload::AgentAccepted {
							work_id: EntityId::new("discard").unwrap(),
						}),
						error: None,
					})
				} else {
					let ClientMessage::Query(query) = request else { panic!("refresh") };

					assert!(matches!(
						(&query.payload, step),
						(QueryPayload::GetAgentArchiveCatalog, 1)
							| (QueryPayload::GetAgentSnapshot, 2)
					));

					ServerMessage::QueryResult(QueryResultEnvelope {
						version: CURRENT_VERSION,
						server_id: ServerId::new(SERVER).unwrap(),
						query_id: query.query_id,
						payload: QueryResultPayload::AgentSnapshot(AgentSnapshotResult::Available(
							active.clone(),
						)),
					})
				};

				socket
					.send(Message::Text(serde_json::to_string(&result).unwrap().into()))
					.await
					.unwrap();
			}
		})
	}

	#[gpui::test]
	fn archive_scrollbar_moves_rows_within_the_bounded_viewport(cx: &mut gpui::TestAppContext) {
		let (view, visual) = cx.add_window_view(|_, cx| {
			let surface = cx.new(AgentSurface::new);

			cx.observe(&surface, |_, _, cx| cx.notify()).detach();

			surface.update(cx, |s, cx| {
				s.visual_workspace_fixture(cx);

				let mut data = s.snapshot.clone().unwrap();

				for index in 0..100 {
					let mut item = data.work_items[0].clone();

					item.id = format!("scroll-{index:02}");
					item.title = item.id.clone();

					data.archived_work_ids.insert(item.id.clone());
					data.work_items.push(item);
				}

				s.workspace.archives.data = Some(data);
			});

			ArchiveView(surface, false)
		});

		visual.update(crate::ui_frame::draw_current_frame);

		let surface = view.read_with(visual, |v, _| v.0.clone());
		let viewport_before = visual.debug_bounds("archive-viewport").unwrap();
		let before = visual.debug_bounds("archived-scroll-00").unwrap();
		let bar = visual.debug_bounds("archive-scrollbar").unwrap();
		let body = visual.debug_bounds("archive-browser-content").unwrap();

		assert!(
			bar.bottom() <= body.bottom(),
			"scroll viewport must fit below the toolbar: {bar:?} {body:?}"
		);
		// Keep enough compact rows to exercise scrolling, rather than grabbing a large thumb.
		assert!(visual.debug_bounds("archived-scroll-99").unwrap().bottom() > bar.bottom());

		visual.simulate_click(bar.center(), Default::default());
		visual.update(crate::ui_frame::draw_current_frame);

		let after = visual.debug_bounds("archived-scroll-00").unwrap();

		assert!(
			after.top() < before.top(),
			"scrollbar must move overflowing archive rows: bar={bar:?}, before={before:?}, after={after:?}"
		);

		// Grab off-center, inside the generous hit target but outside the painted thumb.
		visual.simulate_click(
			gpui::point(bar.left() + gpui::px(1.), bar.center().y + gpui::px(5.)),
			Default::default(),
		);
		visual.update(crate::ui_frame::draw_current_frame);

		let held = visual.debug_bounds("archived-scroll-00").unwrap();

		assert!((held.top() - after.top()).abs() < gpui::px(1.), "grabbing must not jump");

		visual.simulate_click(
			gpui::point(bar.center().x, bar.bottom() - gpui::px(1.)),
			Default::default(),
		);
		visual.update(crate::ui_frame::draw_current_frame);

		let last = visual.debug_bounds("archived-scroll-99").unwrap();

		assert!(
			last.bottom() <= body.bottom(),
			"last row must be fully visible at the end: {last:?} {body:?}"
		);

		let title = visual.debug_bounds("archive-title-scroll-99").unwrap();

		visual.simulate_click(title.center(), Default::default());

		thread::sleep(Duration::from_millis(240));

		visual.update(crate::ui_frame::draw_current_frame);

		let viewport = visual.debug_bounds("archive-viewport").unwrap();
		let actions = visual.debug_bounds("archive-batch-bar").unwrap();

		assert_eq!(viewport.origin, viewport_before.origin);
		assert_eq!(viewport, viewport_before, "selection preserves the preview and list");
		assert!(actions.bottom() <= viewport.top(), "batch actions stay above the list");

		let bar = visual.debug_bounds("archive-scrollbar").unwrap();

		visual.simulate_click(
			gpui::point(bar.center().x, bar.bottom() - gpui::px(1.)),
			Default::default(),
		);
		visual.update(crate::ui_frame::draw_current_frame);

		let last = visual.debug_bounds("archived-scroll-99").unwrap();

		assert!(viewport.contains(&last.center()) && last.bottom() <= viewport.bottom());

		visual.simulate_click(
			gpui::point(bar.center().x, bar.top() + gpui::px(1.)),
			Default::default(),
		);
		visual.update(crate::ui_frame::draw_current_frame);

		let first = visual.debug_bounds("archive-title-scroll-00").unwrap();

		visual
			.simulate_click(first.center(), gpui::Modifiers { shift: true, ..Default::default() });
		surface.read_with(visual, |s, _| {
			assert_eq!(s.workspace.archives.selection.ids.len(), 100, "range crosses the viewport");
		});
	}

	#[gpui::test]
	fn archived_history_keeps_the_native_composer_and_reading_gap(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		visual.simulate_resize(gpui::size(gpui::px(1_000.), gpui::px(700.)));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);

			s.workspace.graph_visible = false;

			let mut catalog = s.snapshot.clone().unwrap();

			s.snapshot.as_mut().unwrap().runtime_source = Some(EntityId::new("source").unwrap());

			let work = catalog.work_items.iter_mut().find(|work| work.id == "agent").unwrap();

			work.codex_thread_id = Some("native-thread".into());

			catalog.archived_work_ids.insert("agent".into());

			s.workspace.archives.data = Some(catalog);
			s.workspace.archives.viewed = Some("agent".into());

			s.snapshot.as_mut().unwrap().work_items.retain(|work| work.id != "agent");
			s.timeline.native.replace(
				Binding {
					work: "agent".into(),
					thread: "native-thread".into(),
					account: "account".into(),
				},
				AgentTimelinePage {
					scheduled_followup_turns: Default::default(),
					terminal_turns: Default::default(),
					thread_id: "native-thread".into(),
					entries: vec![AgentTimelineEntry {
						position: 0,
						content: AgentTimelineContent::Item {
							turn_id: "turn".into(),
							item_id: "answer".into(),
							kind: "agentMessage".into(),
							text: "A paragraph in the completed response.\n\n".repeat(40),
							phase: Some("final_answer".into()),
							truncated: false,
							activity: None,
							attachments: vec![],
							collaboration: None,
						},
					}],
					source_threads: Default::default(),
					next_cursor: None,
					weather: Default::default(),
					thread_token_total: None,
					thread_token_breakdown: None,
					thread_metrics: None,
					safety_buffering_turn_id: None,
					observed_activities: Vec::new(),
					active_realtime_session_at_page_start: None,
				},
			);

			s.timeline.latest_follow_work = s.selected.clone();

			assert!(s.selected_is_archived());
			assert!(!s.selected_is_agent(), "the archive is absent from the active catalog");
			assert_eq!(
				s.usage_estimate_binding("agent"),
				Some((EntityId::new("source").unwrap(), "native-thread".into()))
			);
			assert!(
				s.activity_detail_key(&("agent".into(), "turn".into(), "tool".into())).is_some(),
				"archived native tool output remains readable"
			);
			assert!(s.native_composer_requested(true, true), "read-only keeps native material");

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_frame);

		thread::sleep(Duration::from_millis(240));

		for _ in 0..4 {
			visual.update(crate::ui_frame::draw_frame);
		}

		assert!(visual.debug_bounds("conversation-content").is_some());
		assert!(visual.debug_bounds("workspace-followup").is_none());
		assert!(visual.debug_bounds("composer-editor-area").is_none());
		assert!(visual.debug_bounds("archive-banner").is_some());
		assert!(visual.debug_bounds("archive-recap").is_none());

		let answer = visual.debug_bounds("native-promotion-content").unwrap();
		let footer = visual.debug_bounds("floating-composer").unwrap();
		let gap = footer.top() - answer.bottom() + gpui::px(ui_theme::COMPOSER_TOP_GAP);

		assert!(
			gap >= gpui::px(16.) && gap <= gpui::px(28.),
			"archived replies retain the same reading gap as active replies, got {gap:?}"
		);
	}

	#[gpui::test]
	fn assistant_entry_loads_its_archived_conversation_before_first_archive_visit(
		cx: &mut gpui::TestAppContext,
	) {
		for cancelled in [false, true] {
			check_archived_assistant_open(cx, cancelled);
		}
	}

	fn check_archived_assistant_open(cx: &mut gpui::TestAppContext, cancelled: bool) {
		let surface = cx.new(AgentSurface::new);
		let catalog = surface.update(cx, |s, cx| {
			s.visual_workspace_fixture(cx);
			s.visual_personal_navigation(cx);
			s.open_navigation_conversation("research-chat", cx);

			let snapshot = s.snapshot.as_mut().unwrap();
			let mut catalog = snapshot.clone();
			let main = catalog.work_items.iter_mut().find(|work| work.id == "agent").unwrap();

			main.codex_thread_id = Some("archived-native-main".into());

			catalog.archived_work_ids.insert("agent".into());
			snapshot.work_items.retain(|work| work.id != "agent");
			snapshot.agents.retain(|agent| agent.id != "agent");

			assert!(snapshot.archived_work_ids.is_empty());

			catalog
		});
		let (_root, profile, server) = wire_test_support::fixture(move |listener| async move {
			let mut socket = wire_test_support::accept(&listener).await;
			let Message::Text(request) = socket.next().await.unwrap().unwrap() else {
				panic!("expected archive query")
			};
			let ClientMessage::Query(query) = serde_json::from_str(&request).unwrap() else {
				panic!("expected archive query")
			};

			assert!(matches!(query.payload, QueryPayload::GetAgentArchiveCatalog));

			wire_test_support::answer_query(
				&mut socket,
				query.query_id,
				QueryResultPayload::AgentSnapshot(AgentSnapshotResult::Available(catalog)),
			)
			.await;
		});

		surface.update(cx, |s, cx| {
			s.profile = Some(profile);

			s.open_assistant(cx);

			assert_eq!(s.workspace.archives.open_after_read.as_deref(), Some("agent"));
			assert_eq!(s.selected.as_deref(), Some("research-chat"));

			if cancelled {
				s.close_catalog(cx);
			}
		});

		let deadline = Instant::now() + Duration::from_secs(5);

		while surface.read_with(cx, |s, _| s.workspace.archives.read.is_some()) {
			cx.run_until_parked();

			assert!(Instant::now() < deadline);

			thread::sleep(Duration::from_millis(5));
		}

		server.join().unwrap();
		surface.read_with(cx, |s, _| {
			assert_eq!(
				s.selected.as_deref(),
				Some(if cancelled { "research-chat" } else { "agent" })
			);
			assert_eq!(s.selected_is_archived(), !cancelled);
			assert!(s.workspace.archives.open_after_read.is_none());
		});
	}

	#[gpui::test]
	fn opening_archive_is_read_only_and_retains_the_active_draft(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);

			let active = s.snapshot.clone().unwrap();
			let selected = s.selected.clone().unwrap();

			s.open_page(&selected, cx);
			s.composer.update(cx, |input, cx| input.set_content("Keep the active draft", cx));

			let mut catalog = active.clone();
			let mut archived = catalog.work_items[0].clone();

			archived.id = "archived-test".into();
			archived.codex_thread_id = Some("native-archived-test".into());
			archived.parent_goal_id = None;

			catalog.work_items.push(archived);
			catalog.archived_work_ids.insert("archived-test".into());

			s.workspace.archives.data = Some(catalog);

			s.open_archived_conversation("archived-test", cx);

			assert_eq!(s.selected.as_deref(), Some("archived-test"));
			assert!(s.selected_is_archived());
			assert_eq!(
				s.conversation_work().unwrap().codex_thread_id.as_deref(),
				Some("native-archived-test")
			);
			assert!(s.build_submission("Do not send this", cx).is_err());
			assert_eq!(s.snapshot.as_ref(), Some(&active));
			assert!(s.workspace.archives.mutation.is_none());

			s.apply_refreshed_snapshot(Ok(AgentSnapshotResult::Available(active)), cx);

			assert_eq!(s.selected.as_deref(), Some("archived-test"));
			assert!(
				s.selected_is_archived(),
				"background refresh must preserve an explicit archive read"
			);

			let location = s.navigation_location();

			s.open_page(&selected, cx);

			assert!(!s.selected_is_archived());
			assert_eq!(s.composer.read(cx).content(), "Keep the active draft");
			assert!(s.restore_location(&location, cx));
			assert!(s.selected_is_archived(), "navigation restores the read-only archive view");
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("archive-recap").is_none());

		surface.read_with(visual, |s, _| {
			assert!(s.selected_is_archived());
			assert!(s.workspace.archives.mutation.is_none(), "viewing history must not unarchive");
		});
	}

	#[gpui::test]
	fn archive_browser_restores_the_exact_thread_after_a_lost_reply_and_keeps_main(
		cx: &mut gpui::TestAppContext,
	) {
		cx.background_executor.allow_parking();

		let (view, visual) = cx.add_window_view(|_, cx| {
			let surface = cx.new(AgentSurface::new);

			cx.observe(&surface, |_, _, cx| cx.notify()).detach();

			ArchiveView(surface, false)
		});
		let surface = view.read_with(visual, |view, _| view.0.clone());
		let (catalog, active, selection) = surface.update(visual, |s, cx| {
			s.visual_workspace_fixture(cx);
			s.composer.update(cx, |input, cx| input.set_content("Keep the current Main draft", cx));

			let mut catalog = s.snapshot.clone().unwrap();
			let mut archived = catalog.work_items[0].clone();

			archived.id = "archived-test".into();
			archived.title = "Archived design review".into();
			archived.parent_goal_id = Some(catalog.work_items[0].id.clone());
			archived.codex_thread_id = Some("native-archived-test".into());

			catalog.work_items.push(archived);
			catalog.archived_work_ids.insert("archived-test".into());

			let mut active = catalog.clone();

			active.archived_work_ids.clear();

			(catalog, active, s.selected.clone())
		});
		let expected = active.clone();
		let (_root, profile, server) = wire_test_support::fixture(move |listener| {
			serve_archive_restore(listener, catalog, active)
		});

		surface.update(visual, |s, cx| {
			s.profile = Some(profile);

			s.open_archive_catalog(cx);
		});

		let wait = |visual: &mut gpui::VisualTestContext, restoring: bool| {
			let deadline = Instant::now() + Duration::from_secs(5);

			loop {
				visual.run_until_parked();

				let pending = surface.read_with(visual, |s, _| {
					if restoring {
						s.workspace.archives.mutation.is_some()
					} else {
						s.workspace.archives.read.is_some()
							|| s.workspace.archives.preview_read.is_some()
					}
				});

				if !pending {
					break;
				}

				assert!(Instant::now() < deadline, "archive request timed out");

				thread::sleep(Duration::from_millis(5));
			}
		};

		wait(visual, false);

		visual.update(crate::ui_frame::draw_frame);

		wait(visual, false);

		surface.read_with(visual, |s, _| {
			assert_eq!(
				s.workspace.archives.excerpts["native-archived-test"],
				Ok(Some("Notes for the **design review**".into()))
			)
		});

		let restore = visual.debug_bounds("unarchive-archived-test").unwrap();

		visual.simulate_click(restore.center(), Default::default());

		wait(visual, true);

		server.join().unwrap();
		visual.update(crate::ui_frame::draw_frame);

		assert!(visual.debug_bounds("unarchive-archived-test").is_none());

		surface.read_with(visual, |s, cx| {
			assert_eq!(s.selected, selection);
			assert_eq!(s.composer.read(cx).content(), "Keep the current Main draft");
			assert_eq!(s.snapshot.as_ref(), Some(&expected));
			assert!(s.workspace.archives.feedback.is_none());
		});
	}

	async fn serve_batch_deletion(
		listener: tokio::net::UnixListener,
		remaining: AgentSnapshotDto,
		active: AgentSnapshotDto,
	) {
		for (id, accepted) in [("child", false), ("parent", true)] {
			let mut socket = wire_test_support::accept(&listener).await;
			let Message::Text(text) = socket.next().await.unwrap().unwrap() else {
				panic!("command")
			};
			let ClientMessage::Command(command) = serde_json::from_str(&text).unwrap() else {
				panic!("delete")
			};

			assert!(
				matches!(&command.payload, CommandPayload::Agent {action} if matches!(&**action, AgentActionDto::DeleteArchivedThread {work_id,thread_id} if work_id.as_str()==id && thread_id.as_str()==format!("native-{id}")))
			);

			let receipt = ServerMessage::CommandReceipt(decodex_protocol::CommandReceipt {
				version: CURRENT_VERSION,
				server_id: ServerId::new(SERVER).unwrap(),
				client_command_id: command.client_command_id.clone(),
				idempotency_key: command.idempotency_key.clone(),
				disposition: decodex_protocol::ReceiptDisposition::Executed,
				original_client_command_id: command.client_command_id.clone(),
			});
			let result = ServerMessage::CommandResult(decodex_protocol::CommandResultEnvelope {
				version: CURRENT_VERSION,
				server_id: ServerId::new(SERVER).unwrap(),
				client_command_id: command.client_command_id,
				idempotency_key: command.idempotency_key,
				outcome: if accepted {
					decodex_protocol::CommandOutcome::Succeeded
				} else {
					decodex_protocol::CommandOutcome::Rejected
				},
				entity_revision: accepted.then_some(decodex_protocol::EntityRevision(0)),
				payload: accepted.then(|| decodex_protocol::ResultPayload::AgentAccepted {
					work_id: EntityId::new(id).unwrap(),
				}),
				error: (!accepted).then(|| {
					decodex_protocol::CommandError::ApplicationUnavailable {
						message: WireText::new("Still in use").unwrap(),
					}
				}),
			});

			for message in [receipt, result] {
				socket
					.send(Message::Text(serde_json::to_string(&message).unwrap().into()))
					.await
					.unwrap();
			}
		}
		for (kind, data) in [(0, remaining), (1, active)] {
			let mut socket = wire_test_support::accept(&listener).await;
			let Message::Text(text) = socket.next().await.unwrap().unwrap() else {
				panic!("query")
			};
			let ClientMessage::Query(query) = serde_json::from_str(&text).unwrap() else {
				panic!("refresh")
			};

			assert!(matches!(
				(kind, &query.payload),
				(0, QueryPayload::GetAgentArchiveCatalog) | (1, QueryPayload::GetAgentSnapshot)
			));

			wire_test_support::answer_query(
				&mut socket,
				query.query_id,
				QueryResultPayload::AgentSnapshot(AgentSnapshotResult::Available(data)),
			)
			.await;
		}
	}

	async fn serve_archive_restore(
		listener: tokio::net::UnixListener,
		catalog: AgentSnapshotDto,
		active: AgentSnapshotDto,
	) {
		for index in 0..5 {
			let mut socket = wire_test_support::accept(&listener).await;
			let Message::Text(text) = socket.next().await.unwrap().unwrap() else {
				panic!("request")
			};
			let request: ClientMessage = serde_json::from_str(&text).unwrap();

			if index == 2 {
				let ClientMessage::Command(command) = request else { panic!("unarchive command") };
				let CommandPayload::Agent { action } = command.payload else {
					panic!("agent action")
				};

				assert!(
					matches!(*action, AgentActionDto::RestoreArchivedThread { work_id, thread_id } if work_id.as_str() == "archived-test" && thread_id.as_str() == "native-archived-test")
				);

				// The exact readback, rather than a second send, resolves this lost response.
				socket.close(None).await.unwrap();

				continue;
			}

			let ClientMessage::Query(query) = request else { panic!("query") };
			let payload = match (&query.payload, index) {
				(QueryPayload::GetAgentArchiveCatalog, 0) => QueryResultPayload::AgentSnapshot(
					AgentSnapshotResult::Available(catalog.clone()),
				),
				(QueryPayload::GetAgentTimeline { work_id, thread_id, cursor: None }, 1)
					if work_id.as_str() == "archived-test"
						&& thread_id.as_str() == "native-archived-test" =>
					QueryResultPayload::AgentTimeline(AgentTimelineResult::Saved {
						work_id: work_id.clone(),
						account_id: EntityId::new("account").unwrap(),
						thread_id: thread_id.as_str().into(),
						items: vec![AgentTimelineContent::Speech {
							session_id: "session".into(),
							item_id: "item".into(),
							role: "user".into(),
							text: "Notes for the **design review**".into(),
							truncated: false,
						}],
						observed_activities: vec![],
						scheduled_followup_turns: Default::default(),
						next_cursor: None,
					}),
				(QueryPayload::GetAgentArchiveState { work_id }, 3)
					if work_id.as_str() == "archived-test" =>
					QueryResultPayload::AgentArchiveState(AgentArchiveResult::Active {
						thread_id: "native-archived-test".into(),
					}),
				(QueryPayload::GetAgentSnapshot, 4) => QueryResultPayload::AgentSnapshot(
					AgentSnapshotResult::Available(active.clone()),
				),
				_ => panic!("unexpected archive request: {:?}", query.payload),
			};

			socket
				.send(Message::Text(
					serde_json::to_string(&ServerMessage::QueryResult(QueryResultEnvelope {
						version: CURRENT_VERSION,
						server_id: ServerId::new(SERVER).unwrap(),
						query_id: query.query_id,
						payload,
					}))
					.unwrap()
					.into(),
				))
				.await
				.unwrap();
		}
	}
}
