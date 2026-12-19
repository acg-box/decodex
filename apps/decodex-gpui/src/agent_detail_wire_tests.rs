//! Rendered detail continuation through the public same-UID query contract.
use std::{thread::JoinHandle, time::Duration};

use futures_util::{SinkExt as _, StreamExt as _};
#[cfg(test)] use gpui::AppContext as _;
use gpui::{ParentElement, TestAppContext};
use tempfile::TempDir;
use tokio::net::UnixListener;
use tokio_tungstenite::tungstenite::Message;

#[cfg(test)]
use crate::shell::agent_surface::detail::{
	AgentDispatchStateDto, AgentSnapshotDto, AgentSnapshotResult, AgentWorkStatusDto,
	ClientProfile, Entity, Render, Window,
};
use crate::shell::agent_surface::{
	detail::{
		AgentActivityDetailCursor, AgentActivityDetailResult, AgentActivityDto, AgentSurface,
		AgentWorkItemDto, Context, EntityId, IntoElement, WireText,
	},
	wire_test_support::{self, SERVER},
};
use decodex_protocol::{
	AgentWorkKindDto, CURRENT_VERSION, ClientMessage, QueryPayload, QueryResultEnvelope,
	QueryResultPayload, ServerId, ServerMessage,
};

struct DetailView {
	surface: Entity<AgentSurface>,
	kind: &'static str,
}
impl Render for DetailView {
	fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		self.surface.update(cx, |s, cx| {
			s.detail_row(
				&work(),
				&AgentActivityDto {
					retained_output_lines: None,
					review: None,
					turn_id: "turn".into(),
					item_id: "item".into(),
					kind: self.kind.into(),
					status: "completed".into(),
					label: "Patch".into(),
					detail: String::new(),
					plugin_id: None,
					mcp_progress: None,
					read_only_hint: None,
					native_timestamp_ms: None,
					duration_ms: None,
				},
				None,
				gpui::div().child("Patch"),
				cx,
			)
		})
	}
}

fn fixture() -> (TempDir, ClientProfile, JoinHandle<usize>) {
	wire_test_support::fixture(serve)
}

fn work() -> AgentWorkItemDto {
	AgentWorkItemDto {
		id: "work".into(),
		parent_goal_id: None,
		kind: AgentWorkKindDto::Manager,
		title: "Manager".into(),
		codex_thread_id: Some("thread".into()),
		active_turn_id: None,
		dispatch_state: AgentDispatchStateDto::Idle,
		status: AgentWorkStatusDto::Open,
		next_check_at_micros: None,
		created_at_micros: 1,
		updated_at_micros: 1,
	}
}

#[gpui::test]
fn rendered_detail_continuation_reads_exact_cursor_without_accumulating_pages(
	cx: &mut TestAppContext,
) {
	for kind in [
		"fileChange",
		"commandExecution",
		"webSearch",
		"mcpToolCall",
		"functionCallOutput",
		"imageView",
	] {
		let (_directory, profile, server) = fixture();
		let (view, visual) = cx.add_window_view(|_, cx| {
			let surface = cx.new(AgentSurface::new);

			cx.observe(&surface, |_, _, cx| cx.notify()).detach();

			surface.update(cx, |s, cx| {
				s.apply_result(Ok(AgentSnapshotResult::Available(AgentSnapshotDto {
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
					runtime_source: Some(EntityId::new("source").unwrap()),
					projects: vec![],
					dependencies: vec![],
					pending_events: vec![],
					work_items: vec![work()],
				})));

				s.profile = Some(profile);

				s.load_activity_detail(("work".into(), "turn".into(), "item".into()), None, cx);
			});

			DetailView { surface, kind }
		});

		visual.run_until_parked();
		visual.update(|w, cx| {
			w.resize(gpui::size(gpui::px(800.), gpui::px(600.)));
			w.draw(cx).clear(cx);
		});
		// Advance the same GPUI clock that drives disclosure presentation.
		visual.update(crate::ui_frame::draw_current_frame);
		visual.executor().advance_clock(Duration::from_millis(250));
		visual.update(crate::ui_frame::draw_current_frame);

		let before = view
			.read_with(visual, |v, cx| v.surface.read_with(cx, |s, _| s.activity_detail.revision));
		let button =
			visual.debug_bounds("detail-next-action").expect("manager can continue its full patch");

		assert!(button.size.height > gpui::px(0.), "{button:?}");

		visual.simulate_click(button.center(), Default::default());
		view.read_with(visual, |v, cx| {
			v.surface.read_with(cx, |s, _| {
				assert!(
					s.activity_detail.revision == before + 1,
					"click missed: {button:?}, revision {}",
					s.activity_detail.revision
				)
			})
		});
		visual.run_until_parked();

		assert_eq!(server.join().unwrap(), 2);

		view.read_with(visual,|v,cx| v.surface.read_with(cx,|s,_| {
  assert!(matches!(&s.activity_detail.value,Some((_,Some(AgentActivityDetailResult::Available {text,offset:5,next:None,..}))) if text=="last"));
 }));
	}
}

async fn serve(listener: UnixListener) -> usize {
	for index in 0..2 {
		let mut socket = wire_test_support::accept(&listener).await;
		let Message::Text(text) = socket.next().await.unwrap().unwrap() else { panic!("query") };
		let ClientMessage::Query(query) = serde_json::from_str(&text).unwrap() else {
			panic!("query")
		};
		let QueryPayload::GetAgentActivityDetail { work_id, turn_id, item_id, cursor } =
			query.payload
		else {
			panic!("detail")
		};

		assert_eq!(
			(work_id.as_str(), turn_id.as_str(), item_id.as_str()),
			("work", "turn", "item")
		);

		let continuation = AgentActivityDetailCursor {
			offset: 5,
			fingerprint: WireText::new("a".repeat(64)).unwrap(),
		};

		assert_eq!(cursor, (index == 1).then_some(continuation.clone()));

		let result = AgentActivityDetailResult::Available {
			text: if index == 0 { "first" } else { "last" }.into(),
			offset: if index == 0 { 0 } else { 5 },
			truncated: index == 0,
			next: (index == 0).then_some(continuation),
		};

		socket
			.send(Message::Text(
				serde_json::to_string(&ServerMessage::QueryResult(QueryResultEnvelope {
					version: CURRENT_VERSION,
					server_id: ServerId::new(SERVER).unwrap(),
					query_id: query.query_id,
					payload: QueryResultPayload::AgentActivityDetail(result),
				}))
				.unwrap()
				.into(),
			))
			.await
			.unwrap();
	}

	2
}
