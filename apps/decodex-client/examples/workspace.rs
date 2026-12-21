//! In-memory service for manual desktop validation. Run
//! `cargo +stable run --offline -p decodex-client --example workspace` and pass the
//! printed DECODEX_CLIENT_PROFILE to the desktop process. Ctrl-C removes the profile.

use std::{
	collections::HashMap,
	fs,
	os::unix::fs::MetadataExt as _,
	sync::Arc,
	time::{Duration, SystemTime, UNIX_EPOCH},
};

use decodex_core::{DecodexClientConfig, DecodexRoot, LocalTrustPolicy};
use decodex_protocol::{
	AccountsResult, AgentActionDto, AgentCapabilitiesResult, AgentDispatchStateDto,
	AgentHistoryResult, AgentLiveMessageDto, AgentModelDto, AgentModelSettingsResult,
	AgentOutputResult, AgentSnapshotDto, AgentSnapshotResult, AgentTimelineContent,
	AgentTimelineEntry, AgentTimelinePage, AgentTimelineResult, AgentWorkItemDto, AgentWorkKindDto,
	AgentWorkStatusDto, CURRENT_VERSION, ClientMessage, ClientProfile, CommandError,
	CommandOutcome, CommandPayload, CommandReceipt, CommandResultEnvelope, ConversationModel,
	ConversationReasoningEffort as Effort, Cursor, DoctorCheck, DoctorComponent, DoctorIssue,
	DoctorReport, DoctorStatus, EntityId, EntityRevision, InitialExecutionDefaults,
	InitialModelCatalogResult, InitialModelDefaults, LocalTransportAuthority,
	LocalTransportListener, LocalTransportStream, NativeThreadPage, ProjectDto, QueryPayload,
	QueryResultEnvelope, QueryResultPayload, ReceiptDisposition, ReconnectMode, ResultPayload,
	ServerId, ServerInstanceId, ServerMessage, ServerWelcome, SnapshotEnvelope, WireText,
};
use futures_util::{SinkExt as _, StreamExt as _};
use tempfile::TempDir;
use tokio::sync::Mutex;
use tokio_tungstenite::{WebSocketStream, tungstenite::Message};

type Socket = WebSocketStream<LocalTransportStream>;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
	let (home, profile, listener) = workspace().await?;
	println!("DECODEX_CLIENT_PROFILE={}", DecodexRoot::from_home(home.path())?.as_path().display());
	tokio::select! {
		done = tokio::signal::ctrl_c() => Ok(done?),
		result = listen(&home, profile, listener) => result,
	}
}

async fn workspace() -> Result<(TempDir, ClientProfile, LocalTransportListener)> {
	let home = TempDir::new_in("/private/tmp")?;
	let root = DecodexRoot::from_home(home.path())?;
	DecodexClientConfig::load_or_initialize_local(&root.paths())?;
	let uid = fs::metadata(home.path())?.uid();
	let authority =
		LocalTransportAuthority::new(root.paths(), LocalTrustPolicy::SameUid, Some(uid))?;
	let listener = authority.bind().await?;
	let profile = ClientProfile::load(root.as_path(), None)?;
	Ok((home, profile, listener))
}

async fn listen(
	home: &TempDir,
	profile: ClientProfile,
	mut listener: LocalTransportListener,
) -> Result<()> {
	let project = home.path().join("Field Notes");
	fs::create_dir(&project)?;
	let state = Arc::new(Mutex::new(Workspace::new(project.display().to_string())));
	loop {
		let stream = match listener.accept().await {
			Ok(stream) => stream,
			Err(err) if !err.invalidates_listener() => continue,
			Err(err) => return Err(err.into()),
		};
		let state = Arc::clone(&state);
		let id = profile.expected_server_id().clone();
		tokio::spawn(async move {
			let _ = serve(stream, id, state).await;
		});
	}
}

async fn write(socket: &mut Socket, message: ServerMessage) -> Result<()> {
	socket.send(Message::Text(serde_json::to_string(&message)?.into())).await?;
	Ok(())
}

async fn serve(
	stream: LocalTransportStream,
	id: ServerId,
	state: Arc<Mutex<Workspace>>,
) -> Result<()> {
	let mut socket = tokio_tungstenite::accept_async(stream).await?;
	let Some(frame) = socket.next().await else { return Ok(()) };
	let ClientMessage::Hello(hello) = serde_json::from_str(frame?.to_text()?)? else {
		return Ok(());
	};
	if hello.version != CURRENT_VERSION || hello.expected_server_id.as_ref() != Some(&id) {
		return Ok(());
	}
	write(
		&mut socket,
		ServerMessage::Welcome(ServerWelcome {
			version: CURRENT_VERSION,
			server_id: id.clone(),
			instance_id: Some(ServerInstanceId::new("example").expect("example instance")),
			cursor: Cursor(0),
			reconnect: ReconnectMode::Snapshot,
		}),
	)
	.await?;
	write(
		&mut socket,
		ServerMessage::Snapshot(SnapshotEnvelope {
			version: CURRENT_VERSION,
			server_id: id.clone(),
			cursor: Cursor(0),
			items: vec![],
		}),
	)
	.await?;
	while let Some(frame) = socket.next().await {
		let frame = frame?;
		if frame.is_close() {
			socket.flush().await?;
			break;
		}
		if !frame.is_text() {
			continue;
		}
		match serde_json::from_str(frame.to_text()?)? {
			ClientMessage::Query(query) => {
				if matches!(
					query.payload,
					QueryPayload::WaitForAgentOutput { after_revision: Some(_), .. }
				) {
					tokio::time::sleep(Duration::from_secs(2)).await;
				}
				let Some(payload) = state.lock().await.query(&id, query.payload) else { break };
				write(
					&mut socket,
					ServerMessage::QueryResult(QueryResultEnvelope {
						version: CURRENT_VERSION,
						server_id: id.clone(),
						query_id: query.query_id,
						payload,
					}),
				)
				.await?;
			},
			ClientMessage::Command(command) => {
				let accepted = state.lock().await.send(command.payload);
				write(
					&mut socket,
					ServerMessage::CommandReceipt(CommandReceipt {
						version: CURRENT_VERSION,
						server_id: id.clone(),
						client_command_id: command.client_command_id.clone(),
						idempotency_key: command.idempotency_key.clone(),
						original_client_command_id: command.client_command_id.clone(),
						disposition: if accepted.is_some() {
							ReceiptDisposition::Executed
						} else {
							ReceiptDisposition::Refused
						},
					}),
				)
				.await?;
				write(
					&mut socket,
					ServerMessage::CommandResult(CommandResultEnvelope {
						version: CURRENT_VERSION,
						server_id: id.clone(),
						client_command_id: command.client_command_id,
						idempotency_key: command.idempotency_key,
						outcome: if accepted.is_some() {
							CommandOutcome::Succeeded
						} else {
							CommandOutcome::Rejected
						},
						entity_revision: accepted.as_ref().map(|_| EntityRevision(1)),
						error: accepted.is_none().then(|| CommandError::ApplicationUnavailable {
							message: WireText::new(
								"This example only supports text messages in idle chats.",
							)
							.expect("example error"),
						}),
						payload: accepted.map(|work_id| ResultPayload::AgentAccepted { work_id }),
					}),
				)
				.await?;
			},
			_ => break,
		}
	}
	Ok(())
}

fn now() -> i64 {
	SystemTime::now().duration_since(UNIX_EPOCH).expect("current time").as_micros() as i64
}

const SAMPLE_MODEL: &str = "gpt-5.4";

fn models() -> Vec<AgentModelDto> {
	[(SAMPLE_MODEL, "GPT-5.4"), ("gpt-5.4-mini", "GPT-5.4 mini")]
		.into_iter()
		.map(|(id, label)| AgentModelDto {
			model: ConversationModel::new(id).expect("sample model"),
			name: label.into(),
			efforts: vec![Effort::Low, Effort::Medium, Effort::High],
			default_effort: Some(Effort::Medium),
			supports_fast: false,
			service_tiers: vec![],
			default_service_tier: None,
			available_cyber_programs: None,
			specialty: None,
			supports_images: false,
			availability: None,
			upgrade: None,
		})
		.collect()
}

fn chat(id: &str, title: &str, micros: i64, live: bool) -> AgentWorkItemDto {
	AgentWorkItemDto {
		id: id.into(),
		parent_goal_id: None,
		kind: AgentWorkKindDto::Goal,
		title: title.into(),
		codex_thread_id: Some(format!("{id}-thread")),
		active_turn_id: live.then(|| "turn-live".into()),
		status: AgentWorkStatusDto::Open,
		dispatch_state: if live {
			AgentDispatchStateDto::Running
		} else {
			AgentDispatchStateDto::Idle
		},
		next_check_at_micros: None,
		created_at_micros: micros,
		updated_at_micros: micros,
	}
}

fn item(turn: &str, kind: &str, text: &str) -> AgentTimelineContent {
	AgentTimelineContent::Item {
		collaboration: None,
		turn_id: turn.into(),
		item_id: format!("{turn}-{kind}"),
		kind: kind.into(),
		phase: (kind == "agentMessage").then(|| "final_answer".into()),
		text: text.into(),
		truncated: false,
		activity: None,
		attachments: vec![],
	}
}

fn exchange(turn: &str, prompt: &str, reply: &str) -> Vec<AgentTimelineContent> {
	vec![
		item(turn, "userMessage", prompt),
		item(turn, "agentMessage", reply),
		AgentTimelineContent::TurnBoundary {
			turn_id: turn.into(),
			completed: true,
			status: Some("completed".into()),
			started_at_micros: None,
			duration_ms: Some(3248),
			usage_summary: None,
			usage: None,
			timing: None,
			error: None,
		},
	]
}

struct Workspace {
	snapshot: AgentSnapshotDto,
	threads: HashMap<String, Vec<AgentTimelineContent>>,
}

impl Workspace {
	fn new(directory: String) -> Self {
		let time = now();
		let snapshot = AgentSnapshotDto {
			assistant: Default::default(),
			agents: Default::default(),
			guardian: Default::default(),
			portfolio: Default::default(),
			archived_work_ids: Default::default(),
			side_chat_sources: Default::default(),
			agent_slots: Default::default(),
			conversation_titles: Default::default(),
			assignment_previews: Default::default(),
			context_references: vec![],
			connection_initializing: false,
			runtime_source: Some(EntityId::new("example").expect("source")),
			projects: vec![ProjectDto {
				id: "field-notes".into(),
				name: "Field Notes".into(),
				directory,
				native_project_id: None,
				lead_agent_id: None,
				agent_ids: vec!["tides".into()],
			}],
			work_items: vec![
				chat("tides", "Reading a tide chart", time - 420_000_000, false),
				chat("lisbon", "Lisbon walking route", time - 60_000_000, true),
			],
			dependencies: vec![],
			pending_events: vec![],
		};
		let saved = exchange(
			"turn-1",
			"Draft a short guide to reading a tide chart for the field notebook.",
			"## Reading a tide chart\n\n\
			The curve shows how the height of the water changes through the day. \
			**Peaks** mark high tide and **valleys** mark low tide.\n\n\
			- Check the station name and local time.\n\
			- Read the time along the bottom of the chart.\n\
			- Read the water height on the vertical axis.\n\n\
			### A worked example\n\n\
			If high tide reaches 3.2 m and low tide falls to 0.8 m, the tidal range is **2.4 m**.",
		);
		let mut live = exchange(
			"turn-2",
			"Where should I start a walking tour of Lisbon?",
			"Start at **Praça do Comércio**. The square opens onto the river, \
			and the arch on its north side leads straight into Baixa.",
		);
		live.push(item("turn-live", "userMessage", "Add a short detour for a view of the city."));
		Self {
			snapshot,
			threads: HashMap::from([("tides".into(), saved), ("lisbon".into(), live)]),
		}
	}

	fn timeline(&self, work_id: EntityId, thread_id: String) -> Option<AgentTimelineResult> {
		let items = self.threads.get(work_id.as_str())?.clone();
		let account_id = EntityId::new("example").expect("synthetic owner");

		Some(if work_id.as_str() == "tides" {
			AgentTimelineResult::Saved {
				work_id,
				account_id,
				thread_id,
				items,
				observed_activities: vec![],
				scheduled_followup_turns: Default::default(),
				next_cursor: None,
			}
		} else {
			AgentTimelineResult::Available {
				work_id,
				account_id,
				page: AgentTimelinePage {
					thread_id,
					entries: items
						.into_iter()
						.enumerate()
						.map(|(i, content)| AgentTimelineEntry { position: i as u64, content })
						.collect(),
					observed_activities: vec![],
					source_threads: Default::default(),
					thread_token_total: None,
					thread_token_breakdown: None,
					thread_metrics: None,
					safety_buffering_turn_id: None,
					terminal_turns: Default::default(),
					scheduled_followup_turns: Default::default(),
					next_cursor: None,
					weather: Default::default(),
					active_realtime_session_at_page_start: None,
				},
			}
		})
	}

	fn query(&self, server_id: &ServerId, payload: QueryPayload) -> Option<QueryResultPayload> {
		Some(match payload {
			QueryPayload::GetDoctorStatus => QueryResultPayload::DoctorStatus(
				DoctorReport::new(
					server_id.clone(),
					CURRENT_VERSION,
					DoctorComponent::ALL
						.into_iter()
						.map(|kind| {
							let status = match kind {
								DoctorComponent::Protocol
								| DoctorComponent::ProtocolVersion
								| DoctorComponent::ServerIdentity => DoctorStatus::Ready,
								_ => DoctorStatus::Unknown(DoctorIssue::NotProbed),
							};
							DoctorCheck::new(kind, status)
						})
						.collect(),
				)
				.ok()?,
			),
			QueryPayload::GetAgentSnapshot => QueryResultPayload::AgentSnapshot(
				AgentSnapshotResult::Available(self.snapshot.clone()),
			),
			QueryPayload::GetAgentHistory { work_id, .. }
				if self.threads.contains_key(work_id.as_str()) =>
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
			QueryPayload::GetAgentTimeline { work_id, thread_id, cursor: None }
				if thread_id.as_str() == format!("{}-thread", work_id.as_str()) =>
				QueryResultPayload::AgentTimeline(
					self.timeline(work_id, thread_id.as_str().to_owned())?,
				),
			QueryPayload::WaitForAgentOutput { work_id, .. } => {
				let messages = if work_id.as_str() == "lisbon" {
					let text = "From the square, walk east toward the **Miradouro de Santa Luzia**. \
						The terrace looks across the red roofs of Alfama to the Tagus.";
					vec![AgentLiveMessageDto {
						turn_id: "turn-live".into(),
						item_id: "live".into(),
						kind: Default::default(),
						text: text.into(),
						truncated: false,
					}]
				} else {
					vec![]
				};
				QueryResultPayload::AgentOutput(AgentOutputResult::Available {
					revision: 1,
					work_id,
					messages,
				})
			},
			QueryPayload::ListAccounts => QueryResultPayload::Accounts(AccountsResult::Available {
				accounts: vec![],
				routing: None,
			}),
			QueryPayload::ListPinnedThreads { .. } | QueryPayload::ListNativeThreads { .. } =>
				QueryResultPayload::NativeThreads(Some(NativeThreadPage {
					threads: vec![],
					next_cursor: None,
				})),
			QueryPayload::GetAgentCapabilities =>
				QueryResultPayload::AgentCapabilities(AgentCapabilitiesResult::Available {
					models: models(),
					memory_enabled: None,
				}),
			QueryPayload::GetInitialModelCatalog { request } =>
				QueryResultPayload::InitialModelCatalog(InitialModelCatalogResult::Available {
					account_id: EntityId::new("example").expect("synthetic owner"),
					account_revision: 1,
					working_directory: request.working_directory,
					models: models(),
					defaults: Some(Box::new(InitialModelDefaults {
						configured: InitialExecutionDefaults {
							reasoning_effort: Some(Effort::Medium),
							..Default::default()
						},
						managed: Default::default(),
						catalog_model: ConversationModel::new(SAMPLE_MODEL).ok(),
					})),
				}),
			QueryPayload::GetAgentModelSettings { work_id }
				if self.threads.contains_key(work_id.as_str()) =>
				QueryResultPayload::AgentModelSettings(AgentModelSettingsResult::Available {
					thread_id: EntityId::new(format!("{}-thread", work_id.as_str())).ok()?,
					work_id,
					account_id: EntityId::new("example").expect("synthetic owner"),
					model_provider: WireText::new("example").ok(),
					model: WireText::new(SAMPLE_MODEL).ok(),
					reasoning_effort: WireText::new("medium").ok(),
					service_tier: None,
				}),
			_ => return None,
		})
	}

	fn send(&mut self, payload: CommandPayload) -> Option<EntityId> {
		let CommandPayload::Agent { action } = payload else { return None };
		let (id, text) = match *action {
			AgentActionDto::NewConversation {
				work_id,
				project_id,
				text,
				attachments,
				task_references,
				..
			} if !self.threads.contains_key(work_id.as_str())
				&& attachments.is_empty()
				&& task_references.is_empty() =>
			{
				if let Some(project) = project_id {
					self.snapshot
						.projects
						.iter_mut()
						.find(|row| row.id == project.as_str())?
						.agent_ids
						.push(work_id.as_str().into());
				}
				self.snapshot.work_items.push(chat(
					work_id.as_str(),
					"Test conversation",
					now(),
					false,
				));
				self.threads.insert(work_id.as_str().into(), vec![]);
				(work_id, text)
			},
			AgentActionDto::SendConfigured {
				root_id, text, attachments, task_references, ..
			} if attachments.is_empty() && task_references.is_empty() => (root_id, text),
			_ => return None,
		};
		let work = self
			.snapshot
			.work_items
			.iter_mut()
			.find(|work| work.id == id.as_str() && work.active_turn_id.is_none())?;
		let items = self.threads.get_mut(id.as_str())?;
		items.extend(exchange(
			&format!("test-{}", items.len()),
			text.as_str(),
			"Your message reached the local example. It will disappear when the example closes.",
		));
		work.updated_at_micros = now();
		Some(id)
	}
}

#[tokio::test]
async fn desktop_can_probe_read_and_send_in_a_temporary_workspace() -> Result<()> {
	use decodex_protocol::{
		AgentClient, AgentCommandResponse, ConversationWorkingDirectory, HistoryText,
		IdempotencyKey, InitialModelCatalogRequest, ModelCatalogPurpose, RetainedSession,
		SessionCancellation,
	};
	let (home, profile, listener) = workspace().await?;
	let server = listen(&home, profile.clone(), listener);
	let desktop = async {
		let config = profile.retained_session_config()?;
		RetainedSession::connect(config, None, SessionCancellation::new()).await?.close().await?;
		let report = decodex_protocol::DoctorClient::new(profile.clone()).query().await?;
		assert!(report.has_current_component_set());
		assert_eq!(report.checks().iter().filter(|c| c.status == DoctorStatus::Ready).count(), 3);
		let client = AgentClient::new(profile);
		assert!(matches!(client.query().await?, AgentSnapshotResult::Available(snapshot)
			if snapshot.work_items.len() == 2 && snapshot.projects.len() == 1));
		let id = |text| EntityId::new(text).expect("example identity");
		let request = InitialModelCatalogRequest {
			account_id: None,
			purpose: ModelCatalogPurpose::Agent,
			working_directory: ConversationWorkingDirectory::new(home.path().display().to_string())
				.expect("home"),
		};
		assert!(matches!(client.initial_model_catalog(request).await?,
			InitialModelCatalogResult::Available { models, .. } if models.len() == 2));
		assert!(matches!(client.model_settings(id("lisbon")).await?,
			AgentModelSettingsResult::Available { model: Some(model), .. } if model.as_str() == SAMPLE_MODEL));
		assert!(matches!(client.timeline(id("lisbon"), id("lisbon-thread"), None).await?,
			AgentTimelineResult::Available { page, .. } if page.entries.len() == 4));
		let action = AgentActionDto::SendConfigured {
			root_id: id("tides"),
			text: HistoryText::new("Test response").expect("example text"),
			execution: Default::default(),
			attachments: vec![],
			task_references: vec![],
		};
		let key = IdempotencyKey::new("test-send").expect("key");
		assert!(matches!(client.execute(action, key).await?,
			AgentCommandResponse::Accepted { work_id } if work_id == id("tides")));
		assert!(matches!(client.timeline(id("tides"), id("tides-thread"), None).await?,
			AgentTimelineResult::Saved { items, .. } if items.len() == 6));
		Ok(())
	};
	tokio::select! {
		error = server => error,
		result = desktop => result,
	}
}
