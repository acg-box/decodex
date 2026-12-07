//! Native item navigation through the rendered conversation and public query.
use super::{AgentSurface, EntityId, ItemContextRequest, ItemContextResult, WireText};
use crate::shell::agent_surface::wire_test_support;
use decodex_protocol::{ClientMessage, QueryPayload, QueryResultPayload};
use futures_util::StreamExt as _;
use gpui::{
	AppContext as _, InteractiveElement as _, IntoElement as _, ParentElement as _,
	StatefulInteractiveElement as _, Styled as _,
};
use tokio_tungstenite::tungstenite::Message;

struct Quiet(gpui::Entity<AgentSurface>);
impl gpui::Render for Quiet {
	fn render(
		&mut self,
		_: &mut gpui::Window,
		_: &mut gpui::Context<Self>,
	) -> impl gpui::IntoElement {
		gpui::div()
	}
}
struct AnchorView(gpui::Entity<AgentSurface>);
impl gpui::Render for AnchorView {
	fn render(
		&mut self,
		_: &mut gpui::Window,
		cx: &mut gpui::Context<Self>,
	) -> impl gpui::IntoElement {
		self.0.update(cx, |s, cx| {
			s.item_context_panel(&("agent".into(), "turn".into(), "item".into()), cx)
		})
	}
}

struct HistoryView(gpui::Entity<AgentSurface>);
impl gpui::Render for HistoryView {
	fn render(
		&mut self,
		window: &mut gpui::Window,
		cx: &mut gpui::Context<Self>,
	) -> impl gpui::IntoElement {
		self.0.update(cx, |s, cx| {
			let work = s.conversation_work().unwrap();
			let scroll = s.timeline.scroll.entry(work.id.clone()).or_default().clone();
			let body =
				gpui::div().min_h(gpui::px(1_200.)).w_full().child(s.history_panel(&work, cx));
			let content = s.anchored_native_content(body.into_any_element());
			let transcript = gpui::div()
				.id("item-history-test-scroll")
				.h(gpui::px(600.))
				.w_full()
				.overflow_y_scroll()
				.track_scroll(&scroll)
				.child(content);
			gpui::div()
				.size_full()
				.flex()
				.flex_col()
				.children(s.item_context_navigation(cx))
				.child(s.conversation_find_region(window, cx))
				.child(s.anchored_native_viewport(transcript.into_any_element(), scroll))
				.into_any_element()
		})
	}
}

fn message(turn: &str, id: &str) -> decodex_protocol::AgentTimelineContent {
	decodex_protocol::AgentTimelineContent::Item {
		turn_id: turn.into(),
		item_id: id.into(),
		kind: "agentMessage".into(),
		text: format!("Message {id}"),
		truncated: false,
		phase: None,

		activity: None,
		attachments: vec![],
		collaboration: None,
	}
}

fn request(item: &str) -> ItemContextRequest {
	ItemContextRequest {
		work_id: EntityId::new("agent").unwrap(),
		thread_id: EntityId::new("thread").unwrap(),
		turn_id: WireText::new("turn").unwrap(),
		item_id: WireText::new(item).unwrap(),
		cursor: None,
		before: false,
	}
}

#[gpui::test]
fn cancelling_a_find_match_keeps_other_reads_and_displayed_history(cx: &mut gpui::TestAppContext) {
	let surface = cx.new(AgentSurface::new);
	surface.update(cx, |s, cx| {
		let target = request("match");
		let other = request("other");
		let hit = super::ConversationMatch {
			thread_id: target.thread_id.clone(),
			turn_id: target.turn_id.clone(),
			item_id: target.item_id.clone(),
			snippet: "A match".into(),
		};
		let panel = &mut s.nearby_history;
		panel.request = Some(other);
		panel.task = Some(cx.spawn(async |_, _| std::future::pending().await));
		assert!(!panel.cancel_pending_find_match("agent", &hit));
		assert!(panel.task.is_some());
		assert_eq!(panel.epoch, 0);

		panel.request = Some(target.clone());
		assert!(panel.cancel_pending_find_match("agent", &hit));
		assert!(panel.task.is_none() && panel.request.is_none());
		assert_eq!(panel.epoch, 1);

		panel.request = Some(target.clone());
		panel.task = Some(cx.spawn(async |_, _| std::future::pending().await));
		panel.result = Some(answer(target, &["match"], None));
		let offset = gpui::point(gpui::px(0.), gpui::px(-60.));
		panel.return_offset = Some(offset);
		assert!(panel.cancel_pending_find_match("agent", &hit));
		assert!(panel.task.is_none() && panel.result.is_some());
		assert_eq!(panel.return_offset, Some(offset));
		assert_eq!(panel.epoch, 2);
	});
}

fn prepare(s: &mut AgentSurface, cx: &mut gpui::Context<AgentSurface>) {
	s.visual_workspace_fixture(cx);
	s.composer.update(cx, |input, cx| input.set_content("Keep this draft", cx));
	let snapshot = s.snapshot.as_mut().unwrap();
	snapshot.runtime_source = Some(EntityId::new("source").unwrap());
	let work = snapshot.work_items.iter_mut().find(|work| work.id == "agent").unwrap();
	work.codex_thread_id = Some("thread".into());
	s.timeline.scroll.entry("agent".into()).or_default();
	s.timeline.native.binding = Some(crate::shell::agent_surface::native_timeline::Binding {
		work: "agent".into(),
		thread: "thread".into(),
		account: "account".into(),
	});
	// The same item ID in another turn must not satisfy an exact-item location.
	s.timeline.native.entries = vec![decodex_protocol::AgentTimelineEntry {
		position: 100,
		content: message("recent-turn", "item"),
	}];
}

fn answer(request: ItemContextRequest, ids: &[&str], next: Option<&str>) -> ItemContextResult {
	ItemContextResult::Available {
		items: ids.iter().map(|id| message(request.turn_id.as_str(), id)).collect(),
		request,
		previous_cursor: Some(WireText::new("earlier").unwrap()),
		next_cursor: next.map(|v| WireText::new(v).unwrap()),
	}
}

#[gpui::test]
fn located_loaded_item_reveals_its_fold_without_a_native_read(cx: &mut gpui::TestAppContext) {
	let (view, visual) = cx.add_window_view(|_, cx| {
		let surface = cx.new(AgentSurface::new);
		cx.observe(&surface, |_, _, cx| cx.notify()).detach();
		surface.update(cx, |s, cx| {
			prepare(s, cx);
			let mut content = message("turn", "reasoning");
			if let decodex_protocol::AgentTimelineContent::Item { kind, .. } = &mut content {
				*kind = "reasoning".into();
			}
			s.timeline.native.entries = vec![
				decodex_protocol::AgentTimelineEntry { position: 1, content },
				decodex_protocol::AgentTimelineEntry {
					position: 2,
					content: message("turn", "final"),
				},
				decodex_protocol::AgentTimelineEntry {
					position: 3,
					content: decodex_protocol::AgentTimelineContent::TurnBoundary {
						started_at_micros: None,
						turn_id: "turn".into(),
						completed: true,
						status: Some("completed".into()),
						duration_ms: None,
						usage: None,
						timing: None,
						usage_summary: None,
						error: None,
					},
				},
			];
		});
		HistoryView(surface)
	});
	visual.update(crate::ui_frame::draw_frame);
	view.update(visual, |v, cx| {
		v.0.update(cx, |s, cx| {
			assert!(s.profile.is_none());
			s.locate_item_context(request("reasoning"), cx);
			assert!(s.nearby_history.task.is_none());
			assert!(!s.item_context_window_active());
			assert_eq!(s.timeline.native.entries.len(), 3);
		})
	});
	visual.update(crate::ui_frame::draw_frame);
	assert!(visual.debug_bounds("conversation-located-item").is_some());
	assert!(visual.debug_bounds("conversation-item-history").is_none());
	view.read_with(visual, |v, cx| {
		v.0.read_with(cx, |s, cx| {
			assert_eq!(s.composer.read(cx).content(), "Keep this draft");
		})
	});
}

#[gpui::test]
fn unloaded_item_opens_in_the_main_transcript_and_returns_to_the_saved_position(
	cx: &mut gpui::TestAppContext,
) {
	let (_home, profile, server) = wire_test_support::fixture(|listener| async move {
		let mut socket = wire_test_support::accept(&listener).await;
		let Message::Text(text) = socket.next().await.unwrap().unwrap() else {
			panic!("query");
		};
		let ClientMessage::Query(query) = serde_json::from_str(&text).unwrap() else {
			panic!("query");
		};
		let QueryPayload::GetItemContext { request } = query.payload else {
			panic!("context");
		};
		assert_eq!(request.thread_id.as_str(), "thread");
		assert_eq!(request.turn_id.as_str(), "turn");
		assert_eq!(request.item_id.as_str(), "item");
		wire_test_support::answer_query(
			&mut socket,
			query.query_id,
			QueryResultPayload::ItemContext(answer(
				request,
				&["before", "item", "after"],
				Some("later"),
			)),
		)
		.await;
	});
	let (view, visual) = cx.add_window_view(|_, cx| {
		let surface = cx.new(AgentSurface::new);
		cx.observe(&surface, |_, _, cx| cx.notify()).detach();
		surface.update(cx, |s, cx| {
			prepare(s, cx);
			s.profile = Some(profile);
		});
		HistoryView(surface)
	});
	visual.update(crate::ui_frame::draw_frame);
	view.update(visual, |v, cx| {
		v.0.update(cx, |s, cx| {
			s.timeline.scroll["agent"].set_offset(gpui::point(gpui::px(0.), gpui::px(-120.)));
			s.locate_item_context(request("item"), cx);
		})
	});
	visual.run_until_parked();
	server.join().unwrap();
	visual.update(crate::ui_frame::draw_frame);
	assert!(visual.debug_bounds("conversation-item-history").is_some());
	assert!(visual.debug_bounds("conversation-located-item").is_some());
	assert!(visual.debug_bounds("item-context-item").is_none());
	view.update(visual, |v, cx| v.0.update(cx, |s, cx| s.refresh_open_native_history(cx)));
	view.read_with(visual, |v, cx| {
		v.0.read_with(cx, |s, _| {
			assert_eq!(s.timeline.native.entries[0].content, message("recent-turn", "item"));
			assert!(!s.history_viewport_fill_ready());
		})
	});
	let close = visual.debug_bounds("item-history-return").unwrap();
	visual.simulate_click(close.center(), Default::default());
	view.read_with(visual, |v, cx| {
		v.0.read_with(cx, |s, cx| {
			assert!(!s.item_context_window_active());
			assert_eq!(s.timeline.scroll["agent"].offset().y, gpui::px(-120.));
			assert_eq!(s.composer.read(cx).content(), "Keep this draft");
		})
	});
}

#[gpui::test]
fn reopening_find_refocuses_without_leaving_displayed_item_history(cx: &mut gpui::TestAppContext) {
	let (view, visual) = cx.add_window_view(|_, cx| {
		let surface = cx.new(AgentSurface::new);
		cx.observe(&surface, |_, _, cx| cx.notify()).detach();
		surface.update(cx, prepare);
		HistoryView(surface)
	});
	let surface = view.read_with(visual, |view, _| view.0.clone());
	surface.update(visual, |s, cx| {
		s.timeline.native.older_cursor = Some("older".into());
		cx.notify();
	});
	visual.update(|window, cx| surface.update(cx, |s, cx| s.open_conversation_find(window, cx)));
	visual.update(crate::ui_frame::draw_frame);
	visual.executor().advance_clock(std::time::Duration::from_millis(220));
	visual.update(crate::ui_frame::draw_frame);
	assert!(visual.debug_bounds("find-earlier").is_some());
	surface.update(visual, |s, cx| {
		let located = request("item");
		s.nearby_history.source = Some(EntityId::new("source").unwrap());
		s.nearby_history.request = Some(located.clone());
		s.nearby_history.result = Some(answer(located, &["before", "item", "after"], None));
		s.nearby_history.return_offset = Some(gpui::point(gpui::px(0.), gpui::px(-30.)));
		cx.notify();
	});
	visual.update(crate::ui_frame::draw_frame);
	assert!(visual.debug_bounds("conversation-located-item").is_some());
	assert!(visual.debug_bounds("find-earlier").is_none());
	let reading = gpui::point(gpui::px(0.), gpui::px(-90.));
	surface.update(visual, |s, _| s.timeline.scroll["agent"].set_offset(reading));

	visual.update(|window, cx| surface.update(cx, |s, cx| s.open_conversation_find(window, cx)));

	surface.read_with(visual, |s, _| {
		assert!(s.conversation_find_open() && s.item_context_window_active());
		assert_eq!(s.timeline.scroll["agent"].offset(), reading);
	});
	visual.update(crate::ui_frame::draw_frame);
	assert!(visual.debug_bounds("conversation-located-item").is_some());
	assert!(visual.debug_bounds("find-earlier").is_none());
	surface.update(visual, |s, cx| {
		s.reset_item_context();
		cx.notify();
	});
	visual.update(crate::ui_frame::draw_frame);
	assert!(visual.debug_bounds("find-earlier").is_some());
}

#[gpui::test]
fn item_history_pages_use_native_cursors_and_keep_the_visible_page_on_failure(
	cx: &mut gpui::TestAppContext,
) {
	let (_home, profile, server) = wire_test_support::fixture(|listener| async move {
		for page in 0..4 {
			let mut socket = wire_test_support::accept(&listener).await;
			let Message::Text(text) = socket.next().await.unwrap().unwrap() else {
				panic!("query");
			};
			let ClientMessage::Query(query) = serde_json::from_str(&text).unwrap() else {
				panic!("query");
			};
			let QueryPayload::GetItemContext { request } = query.payload else {
				panic!("context");
			};
			assert_eq!(request.before, page == 1);
			assert_eq!(
				request.cursor.as_ref().map(WireText::as_str),
				[None, Some("earlier"), Some("later"), Some("later-2")][page]
			);
			let result = match page {
				0 => answer(request, &["start", "item", "after"], Some("later")),
				1 => {
					let mut older =
						answer(request, &["prior-1", "prior-2", "start"], Some("opposite"));
					if let ItemContextResult::Available { previous_cursor, .. } = &mut older {
						*previous_cursor = None;
					}
					older
				},
				2 => answer(request, &["after", "next-1", "next-2"], Some("later-2")),
				_ => ItemContextResult::Unavailable,
			};
			wire_test_support::answer_query(
				&mut socket,
				query.query_id,
				QueryResultPayload::ItemContext(result),
			)
			.await;
		}
	});
	let (view, visual) = cx.add_window_view(|_, cx| {
		let surface = cx.new(AgentSurface::new);
		cx.observe(&surface, |_, _, cx| cx.notify()).detach();
		surface.update(cx, |s, cx| {
			prepare(s, cx);
			s.profile = Some(profile);
			s.locate_item_context(request("item"), cx);
		});
		HistoryView(surface)
	});
	visual.run_until_parked();
	visual.update(crate::ui_frame::draw_frame);
	let surface = view.read_with(visual, |view, _| view.0.clone());
	surface.update(visual, |s, cx| {
		s.timeline.scroll["agent"].set_offset(gpui::Point::default());
		cx.notify();
	});
	visual.update(crate::ui_frame::draw_frame);
	let location_y = visual.debug_bounds("conversation-located-item").unwrap().top();
	for selector in ["item-context-page-true", "item-context-page-false", "item-context-page-false"]
	{
		visual.update(crate::ui_frame::draw_frame);
		let next = visual.debug_bounds(selector).unwrap();
		let x = if selector == "item-context-page-true" {
			next.left() + gpui::px(12.)
		} else {
			next.right() - gpui::px(12.)
		};
		visual.simulate_click(gpui::point(x, next.center().y), Default::default());
		visual.run_until_parked();
		visual.update(crate::ui_frame::draw_frame);
		let actual = visual.debug_bounds("conversation-located-item").unwrap().top();
		assert!((actual - location_y).abs() < gpui::px(1.), "{location_y:?} -> {actual:?}");
	}
	server.join().unwrap();
	view.read_with(visual, |v, cx| {
		v.0.read_with(cx, |s, _| {
			let Some(ItemContextResult::Available { items, previous_cursor, next_cursor, .. }) =
				&s.nearby_history.result
			else {
				panic!("retained context")
			};
			assert_eq!(
				items.iter().map(|item| super::item_id(item, "turn").unwrap()).collect::<Vec<_>>(),
				["prior-1", "prior-2", "start", "item", "after", "next-1", "next-2"],
			);
			assert!(previous_cursor.is_none());
			assert_eq!(next_cursor.as_ref().map(WireText::as_str), Some("later-2"));
			assert_eq!(s.feedback.message, "Could not load more messages.");
			assert_eq!(s.timeline.native.entries.len(), 1);
		})
	});
}

#[gpui::test]
fn show_in_conversation_seeks_the_exact_unloaded_item_in_ordinary_pages(
	cx: &mut gpui::TestAppContext,
) {
	let (_home, profile, server) = wire_test_support::fixture(|listener| async move {
		for (step, expected) in [None, Some("older"), Some("older-2")].into_iter().enumerate() {
			let mut socket = wire_test_support::accept(&listener).await;
			let Message::Text(text) = socket.next().await.unwrap().unwrap() else {
				panic!("query");
			};
			let ClientMessage::Query(query) = serde_json::from_str(&text).unwrap() else {
				panic!("query");
			};
			let result = match query.payload {
				QueryPayload::GetItemContext { request } if step == 0 => {
					assert_eq!(request.thread_id.as_str(), "previous");
					QueryResultPayload::ItemContext(answer(request, &["before", "item"], None))
				},
				QueryPayload::GetAgentTimeline { work_id, thread_id, cursor } if step != 0 => {
					assert_eq!(work_id.as_str(), "agent");
					assert_eq!(thread_id.as_str(), "thread");
					assert_eq!(cursor.as_ref().map(WireText::as_str), expected);
					let position = if step == 1 { 90 } else { 80 };
					let page = decodex_protocol::AgentTimelinePage {
						scheduled_followup_turns: Default::default(),
						terminal_turns: Default::default(),
						thread_id: "thread".into(),
						entries: vec![decodex_protocol::AgentTimelineEntry {
							position,
							content: message("turn", "item"),
						}],
						next_cursor: (step == 1).then(|| "older-2".into()),
						weather: Default::default(),
						thread_token_total: None,
						thread_token_breakdown: None,
						thread_metrics: None,
						safety_buffering_turn_id: None,
						observed_activities: vec![],
						active_realtime_session_at_page_start: None,
						source_threads: if step == 1 {
							Default::default()
						} else {
							[(position, "previous".into())].into()
						},
					};
					QueryResultPayload::AgentTimeline(
						decodex_protocol::AgentTimelineResult::Available {
							work_id,
							account_id: EntityId::new("account").unwrap(),
							page,
						},
					)
				},
				_ => panic!("expected hit context followed by ordinary pages"),
			};
			wire_test_support::answer_query(&mut socket, query.query_id, result).await;
		}
	});
	let (view, visual) = cx.add_window_view(|_, cx| {
		let surface = cx.new(AgentSurface::new);
		cx.observe(&surface, |_, _, cx| cx.notify()).detach();
		surface.update(cx, |s, cx| {
			prepare(s, cx);
			let snapshot = s.snapshot.as_mut().unwrap();
			snapshot.assistant.agent_id = Some("agent".into());
			snapshot.assistant.previous_thread_ids = vec!["previous".into()];
			s.timeline.native.older_cursor = Some("older".into());
			s.profile = Some(profile);
			s.locate_find_match(
				ItemContextRequest {
					thread_id: EntityId::new("previous").unwrap(),
					..request("item")
				},
				cx,
			);
		});
		HistoryView(surface)
	});
	visual.run_until_parked();
	visual.update(crate::ui_frame::draw_frame);
	assert!(visual.debug_bounds("conversation-item-history").is_some());
	let show = visual.debug_bounds("item-history-show-original").unwrap();
	visual.simulate_click(show.center(), Default::default());
	visual.run_until_parked();
	server.join().unwrap();
	visual.update(crate::ui_frame::draw_frame);
	assert!(visual.debug_bounds("conversation-item-history").is_none());
	assert!(visual.debug_bounds("conversation-located-item").is_some());
	view.read_with(visual, |v, cx| {
		v.0.read_with(cx, |s, cx| {
			let native = &s.timeline.native;
			assert_eq!(
				native.entries.iter().map(|entry| entry.position).collect::<Vec<_>>(),
				[80, 90, 100]
			);
			assert!(
				s.is_located_item(s.entry_thread(&native.entries[0]), &native.entries[0].content)
			);
			assert!(
				!s.is_located_item(s.entry_thread(&native.entries[1]), &native.entries[1].content)
			);
			assert_eq!(s.composer.read(cx).content(), "Keep this draft");
		})
	});
}

#[gpui::test]
fn known_message_actions_stay_out_of_the_transcript(cx: &mut gpui::TestAppContext) {
	struct Transcript(gpui::Entity<AgentSurface>);
	impl gpui::Render for Transcript {
		fn render(
			&mut self,
			_: &mut gpui::Window,
			cx: &mut gpui::Context<Self>,
		) -> impl gpui::IntoElement {
			self.0.update(cx, |s, cx| {
				let work = s.conversation_work().unwrap();
				s.native_timeline_panel(&work, cx).unwrap()
			})
		}
	}
	let (_, visual) = cx.add_window_view(|_, cx| {
		let surface = cx.new(AgentSurface::new);
		surface.update(cx, |s, cx| {
			s.visual_workspace_fixture(cx);
			let work = s
				.snapshot
				.as_mut()
				.unwrap()
				.work_items
				.iter_mut()
				.find(|work| work.id == "agent")
				.unwrap();
			work.codex_thread_id = Some("thread".into());
			s.timeline.native.binding =
				Some(crate::shell::agent_surface::native_timeline::Binding {
					work: "agent".into(),
					thread: "thread".into(),
					account: "account".into(),
				});
			s.timeline.native.entries = vec![decodex_protocol::AgentTimelineEntry {
				position: 1,
				content: decodex_protocol::AgentTimelineContent::Item {
					turn_id: "turn".into(),
					item_id: "item".into(),
					kind: "userMessage".into(),
					text: "A retained message".into(),
					truncated: false,
					phase: None,

					activity: None,
					attachments: vec![],
					collaboration: None,
				},
			}];
		});
		Transcript(surface)
	});
	visual.update(crate::ui_frame::draw_frame);
	assert!(
		visual.debug_bounds("item-context-item").is_none(),
		"Ordinary messages must not show a redundant nearby-history action"
	);
}

#[gpui::test]
fn nearby_history_action_reads_the_selected_native_child(cx: &mut gpui::TestAppContext) {
	let (_home, profile, server) = wire_test_support::fixture(|listener| async move {
		let mut socket = wire_test_support::accept(&listener).await;
		let Message::Text(text) = socket.next().await.unwrap().unwrap() else { panic!("query") };
		let ClientMessage::Query(query) = serde_json::from_str(&text).unwrap() else {
			panic!("query")
		};
		let QueryPayload::GetItemContext { request } = query.payload else { panic!("context") };
		assert_eq!(request.thread_id.as_str(), "native-child");
		wire_test_support::answer_query(
			&mut socket,
			query.query_id,
			QueryResultPayload::ItemContext(answer(request, &["item"], None)),
		)
		.await;
	});
	let (view, visual) = cx.add_window_view(|_, cx| {
		let surface = cx.new(AgentSurface::new);
		cx.observe(&surface, |_, _, cx| cx.notify()).detach();
		surface.update(cx, |s, cx| {
			s.visual_workspace_fixture(cx);
			s.profile = Some(profile);
			s.snapshot.as_mut().unwrap().runtime_source = Some(EntityId::new("source").unwrap());
			s.native_agents.selected = Some(("agent".into(), "native-child".into()));
		});
		AnchorView(surface)
	});
	visual.update(crate::ui_frame::draw_frame);
	let button = visual.debug_bounds("item-context-item").expect("nearby history action");
	visual.simulate_click(button.center(), Default::default());
	visual.run_until_parked();
	server.join().unwrap();
	view.read_with(visual, |v, cx| {
		v.0.read_with(cx, |s, _| assert!(s.nearby_history.result.is_some()))
	});
}

#[gpui::test]
fn nearby_history_query_keeps_identity_and_discards_a_changed_source(
	cx: &mut gpui::TestAppContext,
) {
	for changed in [false, true] {
		let (_home, profile, server) = wire_test_support::fixture(|listener| async move {
			let mut socket = wire_test_support::accept(&listener).await;
			let Message::Text(text) = socket.next().await.unwrap().unwrap() else {
				panic!("query")
			};
			let ClientMessage::Query(query) = serde_json::from_str(&text).unwrap() else {
				panic!("query")
			};
			let QueryPayload::GetItemContext { request } = query.payload else {
				panic!("item context")
			};
			assert_eq!(request.turn_id.as_str(), "turn");
			assert_eq!(request.item_id.as_str(), "item");
			wire_test_support::answer_query(
				&mut socket,
				query.query_id,
				QueryResultPayload::ItemContext(answer(request, &["item"], None)),
			)
			.await;
		});
		let (view, visual) = cx.add_window_view(|_, cx| Quiet(cx.new(AgentSurface::new)));
		let surface = view.read_with(visual, |view, _| view.0.clone());
		surface.update(visual, |s, cx| {
			prepare(s, cx);
			s.profile = Some(profile);
			s.snapshot.as_mut().unwrap().runtime_source = Some(EntityId::new("source").unwrap());
			s.load_item_context(
				ItemContextRequest {
					work_id: EntityId::new("agent").unwrap(),
					thread_id: EntityId::new("thread").unwrap(),
					turn_id: WireText::new("turn").unwrap(),
					item_id: WireText::new("item").unwrap(),
					cursor: None,
					before: false,
				},
				cx,
			);
			if changed {
				s.snapshot.as_mut().unwrap().runtime_source = Some(EntityId::new("other").unwrap());
			}
		});
		visual.run_until_parked();
		server.join().unwrap();
		surface.read_with(visual, |s, _| assert_eq!(s.nearby_history.result.is_some(), !changed));
	}
}
