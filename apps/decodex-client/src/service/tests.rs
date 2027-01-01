use std::{fs, os::unix::fs::MetadataExt as _, time::Duration};

use futures_util::{SinkExt as _, StreamExt as _};
use tempfile::TempDir;
use tokio::time;
use tokio_tungstenite::{WebSocketStream, tungstenite};

use crate::service::{
	Event, Service,
	mutation::{self, Receipt},
	view::Source,
};
use decodex_core::{DecodexClientConfig, DecodexRoot, LocalTrustPolicy};
use decodex_protocol::{
	AgentActionDto, AgentArchiveResult, AgentClient, AgentDispatchStateDto,
	AgentExecutionOverrides, AgentHistoryResult, AgentLiveMessageDto, AgentOutputResult,
	AgentSnapshotDto, AgentSnapshotResult, AgentTaskReferenceDto, AgentTimelineResult,
	AgentWorkItemDto, AgentWorkKindDto, AgentWorkStatusDto, AttachedBranchesResult,
	CURRENT_VERSION, ClientMessage, ClientProfile, CommandPayload, Cursor, EntityId,
	IdempotencyKey, LocalTransportAuthority, LocalTransportListener, LocalTransportStream,
	PermissionMode, PromptForkBoundary, PromptForkPhase, PromptForkStatus, QueryPayload,
	QueryResultEnvelope, QueryResultPayload, ReconnectMode, ServerId, ServerMessage, ServerWelcome,
	SnapshotEnvelope, WireText,
};

type Socket = WebSocketStream<LocalTransportStream>;

#[test]
fn only_a_new_message_creates_a_conversation_and_steering_keeps_the_exact_turn() {
	let message = || crate::service::Message {
		text: "Check the venue capacity.".into(),
		..Default::default()
	};
	let create = crate::service::Message {
		project: Some("event".into()),
		cwd: Some("/private/tmp/venue".into()),
		execution: AgentExecutionOverrides {
			permission_mode: Some(PermissionMode::ReadOnly),
			..Default::default()
		},
		..message()
	};

	assert!(matches!(
		create.into_action().expect("new chat"),
		AgentActionDto::NewConversation {
			project_id: Some(project), cwd: Some(cwd), permission_mode: Some(PermissionMode::ReadOnly), ..
		} if project.as_str() == "event" && cwd.as_str() == "/private/tmp/venue"
	));

	let followup = crate::service::Message { work: Some("venue".into()), ..message() };

	assert!(matches!(
		followup.into_action().expect("queue"),
		AgentActionDto::SendConfigured { root_id, execution, .. }
			if root_id.as_str() == "venue" && execution.is_empty()
	));

	let steer = crate::service::Message { steer_turn: Some("turn-a".into()), ..message() };

	assert!(steer.into_action().is_err());

	let steer = crate::service::Message {
		work: Some("venue".into()),
		steer_turn: Some("turn-a".into()),
		..message()
	};

	assert!(matches!(
		steer.into_action().expect("steer"),
		AgentActionDto::Steer { work_id, turn_id, .. }
			if work_id.as_str() == "venue" && turn_id.as_str() == "turn-a"
	));
	assert!(
		crate::service::Message { work: Some(String::new()), ..message() }.into_action().is_err()
	);
	assert!(crate::service::Message::default().into_action().is_err());

	let reference = AgentTaskReferenceDto {
		work_id: EntityId::new("travel").expect("task"),
		thread_id: WireText::new("travel-thread").expect("source"),
		title: WireText::new("Travel options").expect("label"),
	};
	let reference_only =
		crate::service::Message { task_references: vec![reference.clone()], ..Default::default() };

	assert!(matches!(
		reference_only.into_action().expect("reference"),
		AgentActionDto::NewConversation { text, task_references, .. }
			if text.as_str().is_empty() && task_references == [reference]
	));
}

fn snapshot() -> AgentSnapshotDto {
	AgentSnapshotDto {
		assistant: Default::default(),
		agents: Default::default(),
		guardian: Default::default(),
		work_status: Default::default(),
		pending_questions: Default::default(),
		archived_work_ids: Default::default(),
		side_chat_sources: Default::default(),
		agent_slots: Default::default(),
		conversation_titles: Default::default(),
		assignment_previews: Default::default(),
		active_chat_requests: Default::default(),
		unread_threads: Default::default(),
		context_references: Default::default(),
		connection_initializing: false,
		runtime_source: Some(EntityId::new("runtime").expect("runtime")),
		model_catalog_revision: None,
		projects: Vec::new(),
		work_items: vec![AgentWorkItemDto {
			id: "venue".into(),
			parent_goal_id: None,
			kind: AgentWorkKindDto::Task,
			title: "Venue".into(),
			codex_thread_id: Some("venue-thread".into()),
			active_turn_id: Some("turn-a".into()),
			status: AgentWorkStatusDto::Open,
			dispatch_state: AgentDispatchStateDto::Running,
			next_check_at_micros: None,
			created_at_micros: 1,
			updated_at_micros: 1,
		}],
		pending_events: Vec::new(),
	}
}

#[test]
fn selected_chat_ignores_other_turns_and_observes_its_own_changes() {
	let mut before = snapshot();
	let (source, active) = Source::from_snapshot(&before, "venue", 1).expect("selected chat");

	assert!(active);

	let mut next = before.clone();

	next.work_items.push(AgentWorkItemDto {
		id: "travel".into(),
		codex_thread_id: Some("travel-thread".into()),
		..before.work_items[0].clone()
	});
	next.unread_threads.insert("travel-thread".into(), "new".into());

	assert!(!source.changed(&before, &next));

	before = next.clone();

	next.unread_threads.insert("venue-thread".into(), "revision-1".into());

	assert!(source.changed(&before, &next));

	before = next.clone();

	next.unread_threads.insert("venue-thread".into(), "revision-2".into());

	assert!(source.changed(&before, &next));

	next.unread_threads.clear();

	assert!(!source.changed(&before, &next), "marking read does not change history");

	next.work_items[0].active_turn_id = None;
	next.work_items[0].dispatch_state = AgentDispatchStateDto::Idle;

	assert!(source.changed(&before, &next));

	let (idle, active) = Source::from_snapshot(&next, "venue", 1).expect("same chat");

	assert!(source == idle && !active);

	before = next.clone();
	next.work_status.latest_reply_link += 1;

	assert!(source.changed(&before, &next));

	next = before.clone();
	next.runtime_source = EntityId::new("after-rollback").ok();

	assert!(source.changed(&before, &next));

	next = before.clone();

	next.archived_work_ids.insert("venue".into());

	assert!(source.changed(&before, &next));
}

#[test]
fn a_restored_or_rebound_chat_has_an_independent_source() {
	let mut state = snapshot();
	let original = Source::from_snapshot(&state, "venue", 1);

	assert!(original.is_some());
	assert!(original != Source::from_snapshot(&state, "venue", 3));

	state.runtime_source = EntityId::new("other-runtime").ok();

	assert!(original != Source::from_snapshot(&state, "venue", 1));

	state = snapshot();
	state.work_items[0].codex_thread_id = Some("other-thread".into());

	assert!(original != Source::from_snapshot(&state, "venue", 1));

	state.archived_work_ids.insert("venue".into());

	assert!(Source::from_snapshot(&state, "venue", 1).is_none());

	state.archived_work_ids.clear();
	state.work_items.clear();

	assert!(Source::from_snapshot(&state, "venue", 1).is_none());
}

fn visible_query(payload: QueryPayload) -> QueryResultPayload {
	match payload {
		QueryPayload::GetAgentSnapshot =>
			QueryResultPayload::AgentSnapshot(AgentSnapshotResult::Available(Box::new(snapshot()))),
		QueryPayload::GetAgentHistory { work_id, before: None } if work_id.as_str() == "venue" =>
			QueryResultPayload::AgentHistory(AgentHistoryResult::Available {
				missing_folder: None,
				questions: vec![],
				expired_question_ids: vec![],
				questions_truncated: false,
				questions_recovering: false,
				misalignment: None,
				usage: None,
				entries: vec![],
				has_more: false,
				next_before: None,
				live: vec![],
			}),
		QueryPayload::GetAgentTimeline { work_id, thread_id, cursor }
			if work_id.as_str() == "venue" && thread_id.as_str() == "venue-thread" =>
		{
			let next_cursor = match cursor {
				None => Some("older".into()),
				Some(cursor) if cursor.as_str() == "older" => None,
				_ => panic!("wrong continuation"),
			};

			QueryResultPayload::AgentTimeline(AgentTimelineResult::Saved {
				work_id,
				account_id: EntityId::new("account-a").expect("account"),
				thread_id: thread_id.as_str().into(),
				items: vec![],
				observed_activities: vec![],
				scheduled_followup_turns: Default::default(),
				next_cursor,
			})
		},
		QueryPayload::WaitForAgentOutput { work_id, after_revision: None }
			if work_id.as_str() == "venue" =>
			QueryResultPayload::AgentOutput(AgentOutputResult::Available {
				revision: 1,
				work_id,
				messages: vec![AgentLiveMessageDto {
					turn_id: "turn-a".into(),
					item_id: "answer".into(),
					kind: Default::default(),
					text: "Capacity".into(),
					truncated: false,
				}],
			}),
		_ => panic!("unexpected read"),
	}
}

async fn fixture() -> (TempDir, ClientProfile, LocalTransportListener) {
	let home = TempDir::new_in("/private/tmp").expect("private test directory");
	let root = DecodexRoot::from_home(home.path()).expect("isolated profile");

	DecodexClientConfig::load_or_initialize_local(&root.paths()).expect("profile");

	let uid = fs::metadata(home.path()).expect("test directory metadata").uid();
	let authority =
		LocalTransportAuthority::new(root.paths(), LocalTrustPolicy::SameUid, Some(uid))
			.expect("test authority");
	let listener = authority.bind().await.expect("bind isolated socket");
	let profile = ClientProfile::load(root.as_path(), None).expect("read test profile");

	(home, profile, listener)
}

async fn write(socket: &mut Socket, message: ServerMessage) {
	let text = serde_json::to_string(&message).expect("encode");

	socket.send(tungstenite::Message::Text(text.into())).await.expect("send response");
}

async fn read(socket: &mut Socket) -> ClientMessage {
	let frame = socket.next().await.expect("request").expect("read frame");

	serde_json::from_str(frame.to_text().expect("text frame")).expect("decode request")
}

async fn accept(listener: &mut LocalTransportListener, id: &ServerId) -> (Socket, ClientMessage) {
	let stream = listener.accept().await.expect("accept");
	let mut socket = tokio_tungstenite::accept_async(stream).await.expect("handshake");

	assert!(matches!(read(&mut socket).await, ClientMessage::Hello(hello)
		if hello.expected_server_id.as_ref() == Some(id)));

	write(
		&mut socket,
		ServerMessage::Welcome(ServerWelcome {
			version: CURRENT_VERSION,
			server_id: id.clone(),
			instance_id: None,
			cursor: Cursor(0),
			reconnect: ReconnectMode::Snapshot,
		}),
	)
	.await;
	write(
		&mut socket,
		ServerMessage::Snapshot(SnapshotEnvelope {
			version: CURRENT_VERSION,
			server_id: id.clone(),
			cursor: Cursor(0),
			items: vec![],
		}),
	)
	.await;

	let request = read(&mut socket).await;

	(socket, request)
}

async fn lost_reply(
	action: AgentActionDto,
	lookup: impl FnOnce(QueryPayload) -> QueryResultPayload,
) -> Event {
	let (_home, profile, mut listener) = fixture().await;
	let id = profile.expected_server_id().clone();
	let client = AgentClient::new(profile);
	let key = IdempotencyKey::new("original").expect("key");
	let receipt = Receipt::capture(&action, &key, &snapshot());
	let server = async {
		let (socket, command) = accept(&mut listener, &id).await;

		assert!(matches!(command, ClientMessage::Command(command)
			if command.idempotency_key.as_str() == "original"
			&& matches!(command.payload, CommandPayload::Agent { .. })));

		drop(socket);

		let (mut socket, query) = accept(&mut listener, &id).await;
		let ClientMessage::Query(query) = query else { panic!("replayed command") };

		write(
			&mut socket,
			ServerMessage::QueryResult(QueryResultEnvelope {
				version: CURRENT_VERSION,
				server_id: id.clone(),
				query_id: query.query_id,
				payload: lookup(query.payload),
			}),
		)
		.await;
	};
	let (event, ()) = time::timeout(Duration::from_secs(5), async {
		tokio::join!(mutation::execute(&client, action, key, receipt), server)
	})
	.await
	.expect("receipt lookup");

	event
}

#[tokio::test]
async fn lost_send_reply_reads_exact_receipt_without_replaying_even_when_missing() {
	for received in [false, true] {
		let action = crate::service::Message {
			work: Some("venue".into()),
			text: "Check capacity".into(),
			..Default::default()
		}
		.into_action()
		.expect("message");
		let event = lost_reply(action, |payload| {
			assert!(matches!(payload, QueryPayload::GetAgentMessageReceipt { work_id, key }
				if work_id.as_str() == "venue" && key.as_str() == "original"));

			QueryResultPayload::AgentMessageReceived(received)
		})
		.await;

		match event {
			Event::Accepted { key, work } if received => {
				assert_eq!(key, "original");
				assert_eq!(work, "venue");
			},
			Event::Unknown { key, .. } if !received => assert_eq!(key, "original"),
			_ => panic!("receipt did not control acceptance"),
		}
	}
}

#[tokio::test]
async fn lost_side_chat_reply_opens_only_the_requested_confirmed_temporary_target() {
	let receipt = PromptForkStatus {
		work_id: EntityId::new("venue").expect("work"),
		thread_id: WireText::new("venue-thread").expect("thread"),
		target_work_id: EntityId::new("side").expect("target"),
		target_thread_id: WireText::new("temporary-thread").ok(),
		boundary: PromptForkBoundary::TemporarySideChat,
		phase: PromptForkPhase::Forked,
		review_token: WireText::new("review").expect("token"),
		edit_receipt_id: None,
		model_provider: None,
	};
	let action = AgentActionDto::OpenSideChat {
		work_id: receipt.work_id.clone(),
		thread_id: receipt.thread_id.clone(),
		target_work_id: receipt.target_work_id.clone(),
	};

	for (branch, confirmed) in [
		(PromptForkStatus { phase: PromptForkPhase::Uncertain, ..receipt.clone() }, false),
		(
			PromptForkStatus { boundary: PromptForkBoundary::AttachedAfterTurn, ..receipt.clone() },
			false,
		),
		(PromptForkStatus { target_thread_id: None, ..receipt.clone() }, false),
		(
			PromptForkStatus {
				thread_id: WireText::new("other-thread").expect("thread"),
				..receipt.clone()
			},
			false,
		),
		(
			PromptForkStatus {
				target_work_id: EntityId::new("other").expect("target"),
				..receipt.clone()
			},
			false,
		),
		(receipt, true),
	] {
		let event = lost_reply(action.clone(), |query| {
			assert!(
				matches!(query,QueryPayload::GetAttachedBranches {work_id} if work_id.as_str()=="venue")
			);

			QueryResultPayload::AttachedBranches(AttachedBranchesResult::Available {
				branches: vec![branch],
				truncated: false,
			})
		})
		.await;

		match event {
			Event::Accepted { work, .. } if confirmed => assert_eq!(work, "side"),
			Event::Unknown { .. } if !confirmed => {},
			_ => panic!("unexpected side chat confirmation"),
		}
	}
}

#[tokio::test]
async fn lost_archive_or_restore_reply_requires_the_requested_state_of_the_exact_thread() {
	for archived in [false, true] {
		let work_id = EntityId::new("venue").expect("work");
		let thread_id = WireText::new("venue-thread").expect("thread");
		let action = if archived {
			AgentActionDto::ArchiveConversation { work_id, thread_id }
		} else {
			AgentActionDto::RestoreArchivedThread { work_id, thread_id }
		};

		for (state, confirmed) in [
			(AgentArchiveResult::Active { thread_id: "other-thread".into() }, false),
			(AgentArchiveResult::Archived { thread_id: "other-thread".into() }, false),
			(AgentArchiveResult::Active { thread_id: "venue-thread".into() }, !archived),
			(AgentArchiveResult::Archived { thread_id: "venue-thread".into() }, archived),
			(AgentArchiveResult::Unconfirmed, false),
		] {
			let event = lost_reply(action.clone(), |payload| {
				assert!(matches!(payload, QueryPayload::GetAgentArchiveState { work_id }
					if work_id.as_str() == "venue"));

				QueryResultPayload::AgentArchiveState(state)
			})
			.await;

			match event {
				Event::Accepted { work, .. } if confirmed => assert_eq!(work, "venue"),
				Event::Unknown { .. } if !confirmed => {},
				_ => panic!("archive readback did not match the target"),
			}
		}
	}
}

#[tokio::test]
async fn selected_chat_receives_history_live_output_and_the_requested_page_without_polling_ui() {
	let (_home, profile, mut listener) = fixture().await;
	let id = profile.expected_server_id().clone();
	let service = Service::start(profile).expect("background client");

	service.select(Some("venue"));

	let server = async {
		loop {
			let (mut socket, request) = accept(&mut listener, &id).await;
			let ClientMessage::Query(query) = request else { panic!("unexpected mutation") };

			write(
				&mut socket,
				ServerMessage::QueryResult(QueryResultEnvelope {
					version: CURRENT_VERSION,
					server_id: id.clone(),
					query_id: query.query_id,
					payload: visible_query(query.payload),
				}),
			)
			.await;
		}
	};
	let window = async {
		let updates = service.updates();
		let (mut history, mut visible, mut older, mut output) = (false, false, false, false);

		loop {
			updates.notified().await;

			while let Ok(event) = service.try_recv() {
				match event {
					Event::Snapshot(state) => assert_eq!(*state, snapshot()),
					Event::History { work, result } => {
						assert_eq!(work, "venue");
						assert!(matches!(*result, AgentHistoryResult::Available { .. }));

						history = true;
					},
					Event::Timeline { work, thread, cursor, result } => {
						assert_eq!(work, "venue");
						assert_eq!(thread, "venue-thread");

						let AgentTimelineResult::Saved { next_cursor, .. } = *result else {
							panic!("saved page")
						};

						if cursor.is_some() {
							assert_eq!(cursor.as_deref(), Some("older"));
							assert!(next_cursor.is_none());

							older = true;
						} else {
							service.older(&next_cursor.expect("continuation"));

							visible = true;
						}
					},
					Event::Output { work, messages } => {
						assert_eq!(work, "venue");
						assert_eq!(messages[0].text, "Capacity");

						output = true;
					},
					Event::Error(message) => panic!("{message}"),
					_ => panic!("unexpected event"),
				}
			}

			if history && visible && older && output {
				break;
			}
		}
	};

	tokio::select! {
		() = window => {},
		() = server => panic!("fixture quit"),
		() = time::sleep(Duration::from_secs(5)) => panic!("missing delivery"),
	}
}
