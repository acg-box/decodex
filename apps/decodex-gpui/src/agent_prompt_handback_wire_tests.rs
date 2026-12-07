//! Handback requires saved input and refreshed presentation before acknowledgement.
use std::{
	fs::{self, Permissions},
	os::unix::fs::PermissionsExt as _,
	sync::{
		mpsc,
		mpsc::{Receiver, Sender},
	},
	thread::{self, JoinHandle},
	time::Duration,
};

use futures_util::{SinkExt as _, StreamExt as _};
#[cfg(test)] use gpui::AppContext as _;
use gpui::{ParentElement as _, TestAppContext};
use tokio::{runtime::Builder, time};
use tokio_tungstenite::tungstenite::Message;

#[cfg(test)]
use crate::shell::agent_surface::drafts::storage::{
	self, Entity, IntoElement, LoadState, Render, Window,
};
use crate::shell::agent_surface::drafts::{
	storage::{
		AgentSurface, ClientDraftStore, ClientProfile, Context, DesktopDraftDocument,
		DesktopPromptEditDraft, EntityId, Storage, WireText,
	},
	tests,
};
use decodex_protocol::{
	AgentActionDto, AgentHistoryResult, AgentTimelinePage, AgentTimelineResult, CURRENT_VERSION,
	ClientMessage, CommandPayload, Cursor, PromptDraft, PromptEditEvidence, PromptEditPhase,
	PromptEditStatus, QueryPayload, QueryResultEnvelope, QueryResultPayload, ReconnectMode,
	ServerId, ServerMessage, ServerWelcome, SnapshotEnvelope,
};

const SERVER: &str = "018f0f9e-7b6e-4a31-8f4c-1d2e3f405162";
struct View {
	surface: Entity<AgentSurface>,
	work: String,
}
impl Render for View {
	fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		self.surface.update(cx, |s, cx| {
			gpui::div()
				.child(s.saved_prompt_edits_panel(&self.work, cx))
				.child(s.prompt_edit_panel(&self.work, cx))
		})
	}
}

#[gpui::test]
fn prompt_handback_saves_and_refreshes_before_acknowledgement(cx: &mut TestAppContext) {
	cx.background_executor.allow_parking();

	let (service, profile, _) = tests::profiles();
	let directory = tempfile::tempdir().unwrap();
	let store =
		ClientDraftStore::open_at(&directory.path().canonicalize().unwrap().join("desktop"))
			.unwrap();
	let socket_path = service.path().join("server/decodex.sock");
	let listener = std::os::unix::net::UnixListener::bind(&socket_path).unwrap();

	fs::set_permissions(socket_path, Permissions::from_mode(0o600)).unwrap();

	listener.set_nonblocking(true).unwrap();

	let scope = profile.draft_scope_key();
	let inspect = store.clone();
	let inspect_scope = scope.clone();
	let (acknowledged, acknowledgement) = mpsc::channel();
	let (checked, check) = mpsc::channel();
	let server = spawn_server(listener, inspect, inspect_scope, acknowledged, check);
	let (view, visual) = cx.add_window_view(|_, cx| handback_view(&store, &profile, cx));
	let surface = view.read_with(visual, |v, _| v.surface.clone());

	for button in [
		"saved-prompt-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
		"prompt-handback",
	] {
		visual.run_until_parked();
		visual.update(|window, cx| {
			window.resize(gpui::size(storage::px(1_000.), storage::px(900.)));
			window.draw(cx).clear(cx);
		});

		let bounds = visual.debug_bounds(button).expect("send control");

		visual.simulate_click(bounds.center(), Default::default());
	}

	let mut checked_presentation = false;

	for _ in 0..400 {
		visual.run_until_parked();
		visual.executor().advance_clock(Duration::from_millis(20));

		if acknowledgement.try_recv().is_ok() {
			surface.read_with(visual, |s, _| {
				let work = s.selected.as_ref().unwrap();

				assert!(!s.timeline.older_history.contains_key(work));
				assert!(s.timeline.cache.contains_key(work));
				assert_eq!(s.timeline.native.binding.as_ref().unwrap().thread, "thread");
				assert!(s.timeline.native.entries.is_empty());
			});
			checked_presentation = true;

			checked.send(()).unwrap();
		}

		let disk = DesktopDraftDocument::decode(&store.load().unwrap().payload).unwrap();

		if disk
			.profiles
			.get(&scope)
			.and_then(|p| p.prompt_edits.get(&"a".repeat(64)))
			.is_some_and(|draft| !draft.handback_pending)
		{
			break;
		}

		thread::sleep(Duration::from_millis(5));
	}

	server.join().unwrap();

	assert!(checked_presentation);

	visual.run_until_parked();

	let disk = DesktopDraftDocument::decode(&store.load().unwrap().payload).unwrap();
	let draft = &disk.profiles[&scope].prompt_edits[&"a".repeat(64)];

	assert!(!draft.handback_pending);
	assert_eq!(draft.receipt_id, Some(10));
	assert!(draft.pending_send.is_none());
	assert_eq!(draft.input.parts()[0]["text"], "Edited input");
	assert_eq!(draft.input.parts()[1]["fileId"], "retained-file");
	assert_eq!(disk.profiles[&scope].composer.text, "Unrelated main input");
}

fn handback_view(
	store: &ClientDraftStore,
	profile: &ClientProfile,
	cx: &mut Context<View>,
) -> View {
	let surface = cx.new(AgentSurface::new);

	cx.observe(&surface, |_, _, cx| cx.notify()).detach();

	let work = surface.update(cx, |s, cx| {
		s.draft_profiles.storage = Storage::open(Ok(store.clone()));

		s.bind_drafts(Some(profile), cx);

		s.profile = Some(profile.clone());
		s.poll_task = None;

		s.visual_workspace_fixture(cx);

		s.state = LoadState::Ready;

		let work = s.selected.clone().unwrap();

		s.snapshot
			.as_mut()
			.unwrap()
			.work_items
			.iter_mut()
			.find(|item| item.id == work)
			.unwrap()
			.codex_thread_id = Some("thread".into());

		s.composer.update(cx, |input, cx| input.set_content("Unrelated main input", cx));

		let input = PromptDraft::new(vec![
			serde_json::json!({"type":"text","text":"Edited input"}),
			serde_json::json!({"type":"image","fileId":"retained-file","detail":"original"}),
		])
		.unwrap();
		let mut original = input.clone();

		original.replace_text(0, 0..6, "Original").unwrap();
		s.stage_prompt_editor(
			DesktopPromptEditDraft {
				work_id: EntityId::new(&work).unwrap(),
				thread_id: WireText::new("thread").unwrap(),
				before_turn_id: WireText::new("turn").unwrap(),
				item_id: WireText::new("item").unwrap(),
				original_hash: original.fingerprint().unwrap(),
				review_token: WireText::new("a".repeat(64)).unwrap(),
				receipt_id: Some(10),
				confirmation_key: None,
				fork: None,
				pending_send: None,
				handback_pending: true,
				input,
			},
			cx,
		)
		.unwrap();
		s.timeline.older_history.insert(work.clone(), (vec![], Some(99)));

		work
	});

	View { surface, work }
}

fn spawn_server(
	listener: std::os::unix::net::UnixListener,
	inspect: ClientDraftStore,
	inspect_scope: String,
	acknowledged: Sender<()>,
	check: Receiver<()>,
) -> JoinHandle<()> {
	thread::spawn(move || {
		Builder::new_current_thread().enable_all().build().unwrap().block_on(
			async {
				let listener = tokio::net::UnixListener::from_std(listener).unwrap();

				time::timeout(Duration::from_secs(10), async {

					for step in 0..6 {
						let mut socket =
							tokio_tungstenite::accept_async(listener.accept().await.unwrap().0)
								.await
								.unwrap();
						let _ = socket.next().await;

						for message in [
							ServerMessage::Welcome(ServerWelcome {
								version: CURRENT_VERSION,
								server_id: ServerId::new(SERVER).unwrap(),
								instance_id: None,
								cursor: Cursor(0),
								reconnect: ReconnectMode::Snapshot,
							}),
							ServerMessage::Snapshot(SnapshotEnvelope {
								version: CURRENT_VERSION,
								server_id: ServerId::new(SERVER).unwrap(),
								cursor: Cursor(0),
								items: vec![],
							}),
						] {
							socket
								.send(Message::Text(
									serde_json::to_string(&message).unwrap().into(),
								))
								.await
								.unwrap();
						}

						let Message::Text(text) = socket.next().await.unwrap().unwrap() else {
							panic!("request")
						};
						let request: ClientMessage = serde_json::from_str(&text).unwrap();

						match request {
							ClientMessage::Command(command) => {
								let CommandPayload::Agent { action } = command.payload else { panic!("Agent command") };

								match *action {
									AgentActionDto::RecoverPromptEdit { .. } if step == 0 => {},
									AgentActionDto::AcknowledgePromptEditDraft { work_id, thread_id, receipt_id, review_token } if step == 4 => {
										let disk = DesktopDraftDocument::decode(&inspect.load().unwrap().payload).unwrap();
										let draft = &disk.profiles[&inspect_scope].prompt_edits[review_token.as_str()];

										assert_eq!(draft.work_id, work_id);
										assert_eq!(draft.thread_id, thread_id);
										assert_eq!(draft.receipt_id, Some(receipt_id));
										assert!(draft.handback_pending);
										assert_eq!(draft.input.parts()[0]["text"], "Edited input");
										assert_eq!(disk.profiles[&inspect_scope].composer.text, "Unrelated main input");

										acknowledged.send(()).unwrap();
										check.recv_timeout(Duration::from_secs(5)).unwrap();
									},
									_ => panic!("unexpected mutation at step {step}"),
								}
								// Lose command replies; the next read must establish actual state.
							},
							ClientMessage::Query(query) => {
								let payload = match query.payload {
									QueryPayload::GetAgentPromptEdit { work_id, thread_id, .. } if step == 1 || step == 5 => {
										let fragment = serde_json::json!([{"type":"text","text":"Original input"},{"type":"image","fileId":"retained-file","detail":"original"}]).to_string();

										QueryResultPayload::AgentPromptEdit(PromptEditStatus { work_id, thread_id, phase: if step == 1 { PromptEditPhase::Applied } else { PromptEditPhase::Restored }, evidence: Some(PromptEditEvidence { review_token: WireText::new("a".repeat(64)).unwrap(), receipt_id: Some(10), before_turn_id: WireText::new("turn").unwrap(), item_id: WireText::new("item").unwrap(), removed_turns: 2, content_bytes: fragment.len() as u64, offset: 0, fragment }) })
									},
									QueryPayload::GetAgentHistory { .. } if step == 2 => QueryResultPayload::AgentHistory(AgentHistoryResult::Available { questions: vec![], expired_question_ids: Vec::new(), missing_folder: None, questions_truncated: false, questions_recovering: false, misalignment: None, usage: None, entries: vec![], has_more: false, next_before: None, live: vec![] }),
									QueryPayload::GetAgentTimeline { work_id, thread_id, .. } if step == 3 => QueryResultPayload::AgentTimeline(AgentTimelineResult::Available { work_id, account_id: EntityId::new("account").unwrap(), page: AgentTimelinePage { scheduled_followup_turns: Default::default(), terminal_turns: Default::default(), source_threads:Default::default(), thread_id: thread_id.as_str().into(), entries: vec![], next_cursor: None, weather: Default::default(), thread_token_total: None, thread_token_breakdown: None,
		thread_metrics: None, safety_buffering_turn_id: None, observed_activities: Vec::new(), active_realtime_session_at_page_start: None } }),
									_ => panic!("unexpected query at step {step}"),
								};
								let response = ServerMessage::QueryResult(QueryResultEnvelope { version: CURRENT_VERSION, server_id: ServerId::new(SERVER).unwrap(), query_id: query.query_id, payload });

								socket.send(Message::Text(serde_json::to_string(&response).unwrap().into())).await.unwrap();
							},
							_ => panic!("unexpected request"),
						}
					}
				})
				.await
				.unwrap();
			},
		);
	})
}
