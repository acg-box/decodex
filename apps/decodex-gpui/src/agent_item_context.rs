//! Locate native items in the conversation, reading an anchor only when needed.
use crate::ui_theme::typography;
use std::{
	collections::BTreeSet,
	time::{Duration, Instant},
};

use gpui::{AnyElement, Div, InteractiveElement as _, Pixels, Point};
use tokio::runtime::Builder;

use crate::shell::agent_surface::{
	AgentClient, AgentSurface, AgentWorkItemDto, Context, EntityId, IntoElement, ParentElement,
	Styled, Task, WireText,
};
use decodex_protocol::{
	AgentTimelineContent, AgentTimelineResult, ConversationMatch, ItemContextRequest,
	ItemContextResult,
};

use super::native_timeline::{Binding, ContextReveal};

const MAX_LOCATE_PAGES: usize = 40;

#[derive(Default)]
pub(super) struct Panel {
	request: Option<ItemContextRequest>,
	result: Option<ItemContextResult>,
	source: Option<EntityId>,
	return_offset: Option<Point<Pixels>>,
	task: Option<Task<()>>,
	epoch: u64,
	seen_cursors: [BTreeSet<String>; 2],
	page_reveal: ContextReveal,
	locating_original: bool,
}

impl Panel {
	fn merge_page(
		&mut self,
		page: ItemContextResult,
		request: &ItemContextRequest,
		now: Instant,
	) -> bool {
		let Some(cursor) = request.cursor.as_ref() else { return false };
		let Some(ItemContextResult::Available { items, previous_cursor, next_cursor, .. }) =
			&mut self.result
		else {
			return false;
		};
		let ItemContextResult::Available {
			request: echoed,
			items: mut incoming,
			previous_cursor: previous,
			next_cursor: next,
		} = page
		else {
			return false;
		};
		let (edge, continuation) =
			if request.before { (previous_cursor, previous) } else { (next_cursor, next) };
		let seen = &mut self.seen_cursors[usize::from(request.before)];
		if &echoed != request
			|| edge.as_ref() != Some(cursor)
			|| continuation
				.as_ref()
				.is_some_and(|next| next == cursor || seen.contains(next.as_str()))
			|| incoming.iter().any(|item| item_id(item, request.turn_id.as_str()).is_none())
		{
			return false;
		}

		let mut ids: BTreeSet<_> = items
			.iter()
			.filter_map(|item| item_id(item, request.turn_id.as_str()).map(str::to_owned))
			.collect();
		incoming.retain(|item| {
			item_id(item, request.turn_id.as_str()).is_some_and(|id| ids.insert(id.to_owned()))
		});
		// Match the transcript's retention limits without evicting the selected message.
		if (incoming.is_empty() && continuation.is_some())
			|| items.len() + incoming.len() > 1_000
			|| items
				.iter()
				.chain(&incoming)
				.try_fold(0, |bytes, item| {
					let size = bytes + serde_json::to_vec(item).ok()?.len();
					(size <= 2 * 1_024 * 1_024).then_some(size)
				})
				.is_none()
		{
			return false;
		}

		if !incoming.is_empty() {
			self.page_reveal.reveal(
				request.before,
				incoming
					.iter()
					.filter_map(|item| item_id(item, request.turn_id.as_str()))
					.map(str::to_owned),
				now,
			);
		}
		if request.before {
			incoming.append(items);
			*items = incoming;
		} else {
			items.extend(incoming);
		}
		seen.insert(cursor.as_str().to_owned());
		*edge = continuation;
		true
	}

	pub(super) fn cancel_pending_find_match(
		&mut self,
		work: &str,
		hit: &ConversationMatch,
	) -> bool {
		let matching = self.request.as_ref().is_some_and(|request| {
			request.cursor.is_none()
				&& request.work_id.as_str() == work
				&& request.thread_id == hit.thread_id
				&& request.turn_id == hit.turn_id
				&& request.item_id == hit.item_id
		});
		if !matching || self.task.take().is_none() {
			return false;
		}

		self.epoch = self.epoch.wrapping_add(1);
		self.locating_original = false;
		if !matches!(self.result, Some(ItemContextResult::Available { .. })) {
			*self = Self { epoch: self.epoch, ..Self::default() };
		}
		true
	}
}

fn item_id<'a>(content: &'a AgentTimelineContent, turn: &str) -> Option<&'a str> {
	match content {
		AgentTimelineContent::Item { turn_id, item_id, .. } if turn_id == turn =>
			Some(item_id.as_str()),
		_ => None,
	}
}

impl AgentSurface {
	pub(super) fn reset_item_context(&mut self) {
		if self.item_context_matches_source()
			&& let Some(offset) = self.nearby_history.return_offset
			&& let Some(scroll) = self.selected.as_ref().and_then(|id| self.timeline.scroll.get(id))
		{
			scroll.set_offset(offset);
			self.clear_item_history_viewport();
		}
		self.nearby_history =
			Panel { epoch: self.nearby_history.epoch.wrapping_add(1), ..Default::default() };
	}

	/// This action belongs to an existing evidence/reference detail, not each message.
	pub(super) fn item_context_panel(
		&self,
		ids: &(String, String, String),
		cx: &mut Context<Self>,
	) -> AnyElement {
		let Some(thread) = self
			.conversation_work()
			.filter(|work| work.id == ids.0)
			.and_then(|work| work.codex_thread_id)
		else {
			return gpui::div().into_any_element();
		};
		let request = ItemContextRequest {
			work_id: EntityId::new(&ids.0).expect("work"),
			thread_id: EntityId::new(thread).expect("thread"),
			turn_id: WireText::new(&ids.1).expect("native turn"),
			item_id: WireText::new(&ids.2).expect("native item"),
			cursor: None,
			before: false,
		};
		self.workspace_action(
			format!("item-context-{}", ids.2),
			"Show in conversation".into(),
			move |s, cx| s.locate_item_context(request.clone(), cx),
			cx,
		)
	}

	pub(super) fn item_context_matches_source(&self) -> bool {
		self.nearby_history.source.is_some()
			&& self.snapshot.as_ref().and_then(|s| s.runtime_source.as_ref())
				== self.nearby_history.source.as_ref()
			&& self.nearby_history.request.as_ref().is_some_and(|request| {
				self.conversation_work().is_some_and(|work| {
					work.id == request.work_id.as_str()
						&& (work.codex_thread_id.as_deref() == Some(request.thread_id.as_str())
							|| self.snapshot.as_ref().is_some_and(|s| {
								s.assistant.agent_id.as_deref() == Some(&work.id)
									&& s.assistant
										.previous_thread_ids
										.iter()
										.any(|t| t == request.thread_id.as_str())
							}))
				})
			})
	}

	pub(super) fn item_context_window_active(&self) -> bool {
		self.item_context_matches_source()
			&& matches!(&self.nearby_history.result,
				Some(ItemContextResult::Available { items, .. }) if !items.is_empty())
	}

	pub(super) fn item_history_location_active(&self) -> bool {
		self.item_context_matches_source()
			&& !matches!(
				self.nearby_history.result,
				Some(ItemContextResult::Unavailable | ItemContextResult::Unsupported)
			)
	}

	pub(super) fn is_located_item(
		&self,
		thread: Option<&str>,
		content: &AgentTimelineContent,
	) -> bool {
		self.item_context_matches_source()
			&& matches!(content, AgentTimelineContent::Item { turn_id, item_id, .. }
				if self.nearby_history.request.as_ref().is_some_and(|r|
					Some(r.thread_id.as_str()) == thread && r.turn_id.as_str() == turn_id && r.item_id.as_str() == item_id))
	}

	pub(super) fn located_item_row(
		&self,
		thread: Option<&str>,
		content: &AgentTimelineContent,
		body: AnyElement,
	) -> AnyElement {
		if !self.is_located_item(thread, content) {
			return body;
		}
		let (find_match, excerpt) = self.located_find_excerpt(content);
		let color = crate::ui_theme::rgb(if find_match {
			crate::ui_theme::ACCENT
		} else {
			crate::ui_theme::BLUE
		});
		gpui::div()
			.debug_selector(|| "conversation-located-item".into())
			.w_full()
			.min_w_0()
			.border_l_2()
			.pl_2()
			.border_color(color)
			.children(excerpt.map(|line| {
				gpui::div().text_size(typography::text_size(12.)).text_color(color).child(line)
			}))
			.child(body)
			.into_any_element()
	}

	pub(super) fn item_context_history(
		&self,
		work: &AgentWorkItemDto,
		cx: &mut Context<Self>,
	) -> Option<Div> {
		if !self.item_context_window_active() {
			return None;
		}
		let ItemContextResult::Available { items, previous_cursor, next_cursor, .. } =
			self.nearby_history.result.as_ref()?
		else {
			return None;
		};
		let gap = gpui::rems(1.);
		let now = cx.background_executor().now();
		let mut body = gpui::div()
			.debug_selector(|| "conversation-item-history".into())
			.w_full()
			.min_w_0()
			.flex()
			.flex_col()
			.gap(gap);
		body = body.children(self.item_history_page_action(true, previous_cursor.as_ref(), cx));
		let source = self.nearby_history.request.as_ref()?.thread_id.as_str();
		let archived = work.codex_thread_id.as_deref() != Some(source);
		let mut origin = work.clone();
		origin.codex_thread_id = Some(source.into());
		let rows = items.iter().filter_map(|content| {
			let AgentTimelineContent::Item { turn_id, item_id, .. } = content else {
				return None;
			};
			let identity = serde_json::json!([work.id, source, turn_id, item_id]).to_string();
			let row = self.native_item_content(&origin, content, &identity, archived, cx);
			let row = self.located_item_row(Some(source), content, row);
			let row = self.item_history_scroll_row(work, turn_id, item_id, row, cx);
			Some((item_id.as_str(), row))
		});
		body = body.children(self.nearby_history.page_reveal.rows(rows, gap, now));
		body = body.children(self.item_history_page_action(false, next_cursor.as_ref(), cx));
		Some(body)
	}

	pub(super) fn item_context_navigation(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
		self.item_context_window_active().then(|| {
			gpui::div()
				.flex_none()
				.px(gpui::px(16.))
				.pb(gpui::px(8.))
				.flex()
				.items_center()
				.justify_between()
				.child(crate::shell::agent_surface::muted("Conversation history (this turn)"))
				.child(
					gpui::div()
						.flex()
						.items_center()
						.child(if self.nearby_history.locating_original {
							self.workspace_action(
								"item-history-cancel-locate".into(),
								"Cancel locating".into(),
								|s, cx| s.cancel_original_location(cx),
								cx,
							)
						} else {
							self.workspace_action(
								"item-history-show-original".into(),
								"Show in conversation".into(),
								Self::show_in_original_conversation,
								cx,
							)
						})
						.child(self.workspace_action(
							"item-history-return".into(),
							"Return to conversation".into(),
							|s, cx| {
								s.cancel_original_location(cx);
								s.reset_item_context();
								cx.notify();
							},
							cx,
						)),
				)
				.into_any_element()
		})
	}

	fn show_in_original_conversation(&mut self, cx: &mut Context<Self>) {
		if !self.item_context_window_active() || self.nearby_history.task.is_some() {
			return;
		}
		let Some(request) = self.nearby_history.request.clone() else { return };
		if self.has_loaded_history_item(&request) {
			self.show_loaded_item(request, cx);
			return;
		}
		let (Some(profile), Some(binding), Some(cursor)) = (
			self.profile.clone(),
			self.timeline.native.binding.clone(),
			self.timeline.native.older_cursor.clone(),
		) else {
			self.feedback = crate::ui_feedback::Feedback::neutral(
				"Could not locate that message in the conversation.",
			);
			cx.notify();
			return;
		};
		self.nearby_history.locating_original = true;
		self.nearby_history.epoch = self.nearby_history.epoch.wrapping_add(1);
		let epoch = self.nearby_history.epoch;
		let read_binding = binding.clone();
		let read_request = request.clone();
		let future = cx.background_executor().spawn(async move {
			let runtime = Builder::new_current_thread().enable_all().build().ok()?;
			runtime.block_on(async move {
				tokio::time::timeout(
					Duration::from_secs(15),
					read_through_item(
						&AgentClient::new(profile),
						&read_binding,
						&read_request,
						cursor,
					),
				)
				.await
				.ok()
				.flatten()
			})
		});
		self.nearby_history.task = Some(cx.spawn(async move |s, cx| {
			let pages = future.await;
			let _ = s.update(cx, |s, cx| {
				if s.nearby_history.epoch != epoch || !s.nearby_history.locating_original {
					return;
				}
				s.nearby_history.task = None;
				s.nearby_history.locating_original = false;
				if !s.item_context_window_active()
					|| s.nearby_history.request.as_ref() != Some(&request)
				{
					return;
				}
				if pages
					.is_some_and(|pages| s.install_located_history_pages(&request, &binding, pages))
				{
					s.show_loaded_item(request, cx);
				} else {
					s.feedback = crate::ui_feedback::Feedback::neutral(
						"Could not locate that message in the conversation. This context is still open.",
					);
					cx.notify();
				}
			});
		}));
		self.feedback = crate::ui_feedback::Feedback::neutral("Locating message…");
		cx.notify();
	}

	fn show_loaded_item(&mut self, request: ItemContextRequest, cx: &mut Context<Self>) {
		self.reset_item_context();
		self.nearby_history.source = self.snapshot.as_ref().and_then(|s| s.runtime_source.clone());
		self.nearby_history.request = Some(request.clone());
		if self.locate_loaded_history_item(&request) {
			self.pause_item_history_navigation();
		}
		self.feedback = Default::default();
		cx.notify();
	}

	fn cancel_original_location(&mut self, cx: &mut Context<Self>) {
		if self.nearby_history.locating_original {
			self.nearby_history.task = None;
			self.nearby_history.locating_original = false;
			self.nearby_history.epoch = self.nearby_history.epoch.wrapping_add(1);
			self.feedback = Default::default();
			cx.notify();
		}
	}

	fn item_history_page_action(
		&self,
		before: bool,
		cursor: Option<&WireText>,
		cx: &mut Context<Self>,
	) -> Option<AnyElement> {
		let mut request = self.nearby_history.request.clone()?;
		request.cursor = Some(cursor?.clone());
		request.before = before;
		let (id, label) = if before {
			("item-context-page-true", "Show earlier messages")
		} else {
			("item-context-page-false", "Show later messages")
		};
		Some(super::native_timeline::context_expand_control(
			id,
			before,
			label,
			cx,
			move |s, _, cx| s.load_item_context(request.clone(), cx),
		))
	}

	fn locate_item_context(&mut self, request: ItemContextRequest, cx: &mut Context<Self>) {
		self.dismiss_conversation_search();
		self.locate_find_match(request, cx);
	}

	pub(super) fn locate_find_match(
		&mut self,
		request: ItemContextRequest,
		cx: &mut Context<Self>,
	) {
		let in_window = self.item_context_window_active()
			&& self
				.nearby_history
				.request
				.as_ref()
				.is_some_and(|r| r.thread_id == request.thread_id && r.work_id == request.work_id)
			&& matches!(&self.nearby_history.result,
				Some(ItemContextResult::Available { items, .. }) if items.iter().any(|item|
					matches!(item, AgentTimelineContent::Item { turn_id, item_id, .. }
						if turn_id == request.turn_id.as_str() && item_id == request.item_id.as_str())));
		if in_window {
			self.nearby_history.task = None;
			self.nearby_history.epoch = self.nearby_history.epoch.wrapping_add(1);
			self.nearby_history.request = Some(request.clone());
			self.focus_item_history(request.turn_id.as_str(), request.item_id.as_str());
		} else {
			self.reset_item_context();
			self.nearby_history.source =
				self.snapshot.as_ref().and_then(|s| s.runtime_source.clone());
			self.nearby_history.request = Some(request.clone());
			if !self.item_context_matches_source() {
				return;
			}
			if !self.locate_loaded_history_item(&request) {
				self.feedback = crate::ui_feedback::Feedback::neutral("Locating message…");
				self.load_item_context(request, cx);
			}
		}
		self.pause_item_history_navigation();
		self.workspace.details_visible = false;
		cx.notify();
	}

	fn load_item_context(&mut self, request: ItemContextRequest, cx: &mut Context<Self>) {
		let Some(profile) = self.profile.clone() else {
			return;
		};
		let source = self.snapshot.as_ref().and_then(|snapshot| snapshot.runtime_source.clone());
		if source.is_none()
			|| self.selected.as_deref() != Some(request.work_id.as_str())
			|| self.nearby_history.task.is_some()
		{
			return;
		}
		if request.cursor.is_none() {
			self.reset_item_context();
			self.nearby_history.return_offset =
				self.timeline.scroll.get(request.work_id.as_str()).map(gpui::ScrollHandle::offset);
		}
		self.nearby_history.epoch = self.nearby_history.epoch.wrapping_add(1);
		let epoch = self.nearby_history.epoch;
		self.nearby_history.source = source.clone();
		self.nearby_history.request = Some(request.clone());
		let expected = request.clone();
		let future = cx.background_executor().spawn(async move {
			let runtime = Builder::new_current_thread().enable_all().build().ok()?;
			runtime.block_on(AgentClient::new(profile).item_context(request)).ok()
		});
		self.nearby_history.task = Some(cx.spawn(async move |s, cx| {
			let result = future.await.unwrap_or(ItemContextResult::Unavailable);
			let _ = s.update(cx, |s, cx| {
				if s.nearby_history.epoch != epoch
					|| s.nearby_history.request.as_ref() != Some(&expected)
					|| !s.item_context_matches_source()
				{
					return;
				}
				s.nearby_history.task = None;
				s.accept_item_history(result, &expected, cx.background_executor().now());
				cx.notify();
			});
		}));
		cx.notify();
	}

	fn accept_item_history(
		&mut self,
		result: ItemContextResult,
		request: &ItemContextRequest,
		now: Instant,
	) {
		if request.cursor.is_some() {
			self.nearby_history.request =
				Some(ItemContextRequest { cursor: None, before: false, ..request.clone() });
			if self.nearby_history.merge_page(result, request, now) {
				self.preserve_item_history_viewport(request.work_id.as_str());
				return;
			}
			self.feedback = crate::ui_feedback::Feedback::neutral("Could not load more messages.");
			return;
		}
		if let ItemContextResult::Available { request: echoed, items, .. } = &result
			&& echoed == request
			&& items.iter().any(|item| {
				item_id(item, request.turn_id.as_str()) == Some(request.item_id.as_str())
			}) {
			self.nearby_history.result = Some(result);
			self.focus_item_history(request.turn_id.as_str(), request.item_id.as_str());
			self.feedback = crate::ui_feedback::Feedback::neutral("History loaded.");
			return;
		}
		self.feedback = crate::ui_feedback::Feedback::neutral(match result {
			ItemContextResult::Unsupported => "This Codex version cannot locate unloaded messages.",
			_ => "Could not load that history. The current conversation is unchanged.",
		});
		if !self.item_context_window_active() {
			self.nearby_history.result = Some(ItemContextResult::Unavailable);
		}
	}
}

async fn read_through_item(
	client: &AgentClient,
	binding: &Binding,
	request: &ItemContextRequest,
	mut cursor: String,
) -> Option<Vec<(String, AgentTimelineResult)>> {
	let thread = EntityId::new(&binding.thread).ok()?;
	let mut pages = Vec::new();
	let mut seen = BTreeSet::new();
	for _ in 0..MAX_LOCATE_PAGES {
		if !seen.insert(cursor.clone()) {
			return None;
		}
		let result = client
			.timeline(request.work_id.clone(), thread.clone(), Some(WireText::new(&cursor).ok()?))
			.await
			.ok()?;
		let is_target =
			|content| item_id(content, request.turn_id.as_str()) == Some(request.item_id.as_str());
		let (found, next) = match &result {
			AgentTimelineResult::Available { work_id, account_id, page }
				if work_id.as_str() == binding.work
					&& account_id.as_str() == binding.account
					&& page.thread_id == binding.thread =>
			{
				let found = page.entries.iter().any(|entry| {
					page.source_threads.get(&entry.position).unwrap_or(&page.thread_id)
						== request.thread_id.as_str()
						&& is_target(&entry.content)
				});
				(found, page.next_cursor.clone())
			},
			AgentTimelineResult::Saved {
				work_id,
				account_id,
				thread_id,
				items,
				next_cursor,
				..
			} if work_id.as_str() == binding.work
				&& account_id.as_str() == binding.account
				&& thread_id == &binding.thread =>
				(
					thread_id == request.thread_id.as_str() && items.iter().any(is_target),
					next_cursor.clone(),
				),
			_ => return None,
		};
		pages.push((cursor, result));
		if found {
			return Some(pages);
		}
		cursor = next?;
	}
	None
}

#[cfg(test)]
#[path = "agent_item_context_tests.rs"]
mod tests;
