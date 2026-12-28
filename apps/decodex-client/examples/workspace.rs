//! In-memory service for manual desktop validation. Run
//! `cargo +stable run --offline -p decodex-client --example workspace` and pass the
//! printed DECODEX_CLIENT_PROFILE to the desktop process. Ctrl-C removes the profile.
//! Add --team for linked project work, recent activity and native subagents.
//! Add --attention for two projects, a simulated permission prompt, an async
//! question and a real temporary Work database. No command can execute.
//! With --attention, add --plans for five proposals across both projects.
//! With --attention, add --methods for a retained tide chart method and a change check.
//! With --team, add --parent-managed to make the subagent read-only or
//! --native-resume to require a connection before sending a direct follow-up.
//! Add --accounts for two synthetic profiles and cancellable, in-memory switches.
//! Add --activity-errors with --accounts for a cached profile and a required sign-in.
//! Add --cards with --accounts for four synthetic reset cards. Redemption is refused by default.
//! Add --sample-resets to simulate a successful reset in North Lab and a refusal in South Lab.
//! Add --cold-cards to start with a temporary inventory failure.
//! Add --catalog for example schedules and paginated delivery records.
//! Add --scheduled for a linked run. Omit --catalog to exercise an unavailable run.
//! Add --reviews for a two-page saved decision that cannot execute anything.
//! Add --recovery for a paused turn, failed send, pending retry and unconfirmed inputs.
//! With a debug build, pass --headless to the client for isolated UI tests without
//! activating the app. This mode uses the normal NSH window below the desktop.
//! Add --refuse-once to refuse the first text message.
//! Add --late-receipt to drop the first reply and confirm it only on a later receipt read.
//! Add --question for an asynchronous tide question. Add --expire-question to end
//! its source turn when the Lisbon conversation is opened.
//! Add --long for a scrollable, multi-turn field notebook.
//! Add --benchmark with --long for the 101-turn performance fixture.
//! Add --reports for local Markdown, text and missing file links in the notebook.
//! Add --metrics to populate a mix of recorded counter values and unknowns.
//! Add --steps to compare the same read-only activity in active and saved conversations.
//! Add --exchanges with --team to inspect several native records on a single route.
//! Add --review-loop with --team to show typed review phases in the collaboration views.
//! Add --fleet with --team to exercise the overview and shared references.
//! Add --suggestions to return a canned native sample without a model call.

#[path = "workspace/accounts.rs"] mod accounts;
#[path = "workspace/attention.rs"] mod attention;
#[path = "workspace/history.rs"] mod history;
#[path = "workspace/recovery.rs"] mod recovery;
#[path = "workspace/reviews.rs"] mod reviews;
#[path = "workspace/steps.rs"] mod steps;

use std::{
	collections::HashMap,
	env, fs, hint,
	os::unix::fs::MetadataExt as _,
	sync::Arc,
	thread::{self, Builder},
	time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use decodex_core::{DecodexClientConfig, DecodexRoot, LocalTrustPolicy};
use decodex_protocol::{
	AgentActionDto, AgentCapabilitiesResult, AgentDispatchStateDto, AgentHistoryResult,
	AgentLiveMessageDto, AgentModelDto, AgentModelSettingsResult, AgentOutputResult,
	AgentPermissionState, AgentSampleAnswer, AgentSamplePhase, AgentSampleStatus, AgentSnapshotDto,
	AgentSnapshotResult, AgentTimelineContent, AgentTimelineEntry, AgentTimelinePage,
	AgentTimelineResult, AgentUsageEstimateResult, AgentWorkItemDto, AgentWorkKindDto,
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

// Run outside the client so its process CPU and memory measurements exclude
// the workers. The fixture exits with each sample. Bound load if the runner dies.
fn load_cpu(workers: usize) -> Result<()> {
	if !(1..=thread::available_parallelism()?.get()).contains(&workers) {
		return Err("Use at most one worker per logical CPU.".into());
	}

	let end = Instant::now() + Duration::from_secs(110);

	for seed in 1..=workers {
		Builder::new().name("benchmark-load".into()).spawn(move || {
			let mut value = seed;

			while Instant::now() < end {
				for _ in 0..120_000 {
					value = value.wrapping_mul(9_301).wrapping_add(49_297 + (value >> 16));
				}

				hint::black_box(value);
			}
		})?;
	}

	Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
	let (home, profile, listener) = workspace().await?;

	if env::args().any(|arg| arg == "--benchmark")
		&& let Ok(value) = env::var("DECODEX_BENCHMARK_WORKERS")
	{
		load_cpu(value.parse()?)?;
	}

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
	listener: LocalTransportListener,
) -> Result<()> {
	let project = home.path().join("Field Notes");
	fs::create_dir(&project)?;
	let mut workspace = Workspace::new(project.display().to_string());
	if std::env::args().any(|arg| arg == "--reports") {
		let report = project.join("Tide observations.md");
		let log = project.join("Readings.txt");
		let absent = project.join("Next visit.md");
		fs::write(
			&report,
			"# Tide observations\n\n## East pier\n\nThe team photographed the gauge at **09:20**. All heights use the chart datum.\n\n- Measured height 1.4 m\n- Forecast height 1.3 m\n\n## Next visit\n\nUse the same reference point and record the time zone in the field notebook.",
		)?;
		fs::write(
			&log,
			"Station A1\n09:20    1.4 m\n09:50    1.5 m\n\n# Keep this line as plain text.",
		)?;
		let link = |p: &std::path::Path| p.to_string_lossy().replace(' ', "%20");
		workspace.threads.get_mut("tides").expect("field notebook").extend(exchange(
			"reports",
			"Where are the field notes?",
			&format!(
				"[Tide observations]({})\n\n[Raw readings]({})\n\n[Next visit]({})",
				link(&report),
				link(&log),
				link(&absent)
			),
		));
	}
	if std::env::args().any(|a| a == "--team" || a == "--attention") {
		workspace.add_team();
	}
	if std::env::args().any(|a| a == "--attention") {
		workspace
			.add_attention(
				home,
				std::env::args().any(|a| a == "--plans"),
				std::env::args().any(|a| a == "--methods"),
			)
			.await?;
	}
	if std::env::args().any(|s| s == "--catalog") {
		workspace.add_catalog();
	}
	if std::env::args().any(|s| s == "--accounts") {
		workspace.accounts = accounts::Fixture::sample();
	}
	serve_workspace(profile, listener, workspace).await
}

async fn serve_workspace(
	profile: ClientProfile,
	mut listener: LocalTransportListener,
	workspace: Workspace,
) -> Result<()> {
	let state = Arc::new(Mutex::new(workspace));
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

async fn wait_for_update(state: &Mutex<Workspace>, payload: &QueryPayload) {
	if matches!(payload, QueryPayload::WaitForAgentOutput { after_revision: Some(_), .. }) {
		tokio::time::sleep(Duration::from_secs(2)).await;
	}
	if let QueryPayload::WaitForAccountObservation { after_generation, .. } = payload {
		for _ in 0..80 {
			if state.lock().await.accounts.observe() != *after_generation {
				break;
			}
			tokio::time::sleep(Duration::from_millis(250)).await;
		}
	}
}

async fn welcome(socket: &mut Socket, id: &ServerId) -> Result<bool> {
	let Some(frame) = socket.next().await else { return Ok(false) };
	let ClientMessage::Hello(hello) = serde_json::from_str(frame?.to_text()?)? else {
		return Ok(false);
	};
	if hello.version != CURRENT_VERSION || hello.expected_server_id.as_ref() != Some(id) {
		return Ok(false);
	}
	write(
		socket,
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
		socket,
		ServerMessage::Snapshot(SnapshotEnvelope {
			version: CURRENT_VERSION,
			server_id: id.clone(),
			cursor: Cursor(0),
			items: vec![],
		}),
	)
	.await?;
	Ok(true)
}

async fn serve(
	stream: LocalTransportStream,
	id: ServerId,
	state: Arc<Mutex<Workspace>>,
) -> Result<()> {
	let mut socket = tokio_tungstenite::accept_async(stream).await?;
	if !welcome(&mut socket, &id).await? {
		return Ok(());
	}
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
				wait_for_update(&state, &query.payload).await;

				let Some(payload) = state.lock().await.route(&id, query.payload).await else {
					if env::args().any(|s| s == "--benchmark") {
						println!("Unhandled benchmark query {}", query.query_id.as_str());
					}

					break;
				};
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
				let mut refused = false;
				let accepted = {
					let mut guard = state.lock().await;
					let input = matches!(&command.payload, CommandPayload::Agent { action } if matches!(action.as_ref(),
						AgentActionDto::NewConversation { .. } | AgentActionDto::SendConfigured { .. }));
					if input && std::mem::take(&mut guard.refuse) {
						refused = true;
						None
					} else if input && std::mem::take(&mut guard.defer) {
						guard.delayed = Some((
							command.idempotency_key.as_str().to_owned(),
							command.payload,
							false,
						));
						return Ok(());
					} else {
						match command.payload {
							CommandPayload::Agent { action }
								if matches!(&*action, AgentActionDto::ManageWork { .. }) =>
								guard
									.manage(*action, command.idempotency_key.as_str())
									.await
									.map(|work_id| ResultPayload::AgentAccepted { work_id }),
							agent @ CommandPayload::Agent { .. } => guard
								.send(agent, command.idempotency_key.as_str())
								.map(|work_id| ResultPayload::AgentAccepted { work_id }),
							other => guard.accounts.accept(
								other,
								command.idempotency_key.clone(),
								command.expected_revision,
							),
						}
					}
				};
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
						entity_revision: accepted.as_ref().map(|p| match p {
							ResultPayload::DesktopSettingsChanged { settings } => settings.revision,
							ResultPayload::AccountRoutingChanged { routing } => routing.revision,
							_ => EntityRevision(1),
						}),
						error: accepted.is_none().then(|| CommandError::ApplicationUnavailable {
							message: WireText::new(if refused {
								"The local service was busy. Try again."
							} else {
								"This example only supports text messages in idle chats."
							})
							.expect("example error"),
						}),
						payload: accepted,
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

fn sample_resources() -> HashMap<String, Vec<decodex_protocol::AgentResourceDto>> {
	if !std::env::args().any(|arg| arg == "--fleet") {
		return HashMap::new();
	}
	["stations", "tides"]
		.into_iter()
		.map(|id| {
			(
				id.to_owned(),
				vec![decodex_protocol::AgentResourceDto {
					id: format!("table-{id}"),
					attachment_type: "table".into(),
					identity_key: "chart".into(),
					payload_json: r#"{"title":"Station readings"}"#.into(),
					payload_omitted: false,
					created_at: 1700000000,
				}],
			)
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
			completed_at_micros: None,
			duration_ms: Some(3248),
			usage_summary: None,
			work_links: Vec::new(),
			usage: None,
			timing: None,
			error: None,
		},
	]
}

struct Workspace {
	work: Option<decodex_database::SqliteStore>,
	question: Option<decodex_protocol::AgentAsyncQuestionDto>,
	expired: Option<String>,
	refuse: bool,
	defer: bool,
	delayed: Option<(String, CommandPayload, bool)>,
	accounts: accounts::Fixture,
	editing: history::Fixture,
	reviews: reviews::Fixture,
	native_ready: bool,
	resources: HashMap<String, Vec<decodex_protocol::AgentResourceDto>>,
	recovery: recovery::Recovery,
	samples: Option<HashMap<String, AgentSampleStatus>>,
	snapshot: AgentSnapshotDto,
	threads: HashMap<String, Vec<AgentTimelineContent>>,
}

impl Workspace {
	fn field_notes(directory: String, time: i64) -> AgentSnapshotDto {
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
			unread_threads: Default::default(),
			context_references: Default::default(),
			connection_initializing: false,
			runtime_source: Some(EntityId::new("example").expect("source")),
			model_catalog_revision: None,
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
		}
	}

	fn new(directory: String) -> Self {
		let time = now();
		let benchmark = env::args().any(|s| s == "--benchmark");
		let snapshot = Self::field_notes(directory, time);
		let mut saved = exchange(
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
		if std::env::args().any(|s| s == "--long") {
			let prompts = if benchmark { 100 } else { 10 };

			for (i,(question,answer)) in [
                ("What does the zero line represent?", "It is the **chart datum**, the reference for all plotted water levels. Check the legend for the local convention."),
                ("Which station should I use?", "Choose a station near the site and on the same body of water. A headland or a narrow inlet can change the timing."),
                ("How do I compare measurements?", "Record the time, station, unit and chart datum alongside every observation. Keep the original measurement if you convert units."),
                ("Can the chart show currents?", "Height and current are different readings. A current table reports direction and speed. Mark these separately in the notebook."),
                ("What can shift the observed water level?", "Wind and atmospheric pressure can move the observed level away from the astronomical prediction. Note the conditions at the site."),
                ("Give me a short checklist.", "1. Find the chart station.\n2. Confirm the date, time zone and units.\n3. Write down each observed height with its timestamp."),
                ("Add a sample line.", "**09:20** — East pier, 1.4 m above chart datum. Overcast. Light wind from the west."),
                ("What do I record for the next visit?", "Keep the reference point, instrument and sampling interval the same. Photograph the gauge from the marked position."),
                ("How should I label the photographs?", "Use a short station name, date and time, for example `east-pier_0920.jpg`. Add the time zone to the notebook index."),
                ("Summarize the changes to the notebook.", "The first page now identifies the station and datum. The log has columns for observed height, local time, weather and a photograph reference."),
            ].into_iter().cycle().take(prompts).enumerate() {
                saved.extend(exchange(&format!("entry-{i}"),question,answer));
            }
		}
		if std::env::args().any(|s| s == "--metrics") {
			steps::metrics(&mut saved, time);
		}
		let mut live = exchange(
			"turn-2",
			"Where should I start a walking tour of Lisbon?",
			"Start at **Praça do Comércio**. The square opens onto the river, \
			and the arch on its north side leads straight into Baixa.",
		);
		live.push(item("turn-live", "userMessage", "Add a short detour for a view of the city."));
		if std::env::args().any(|s| s == "--exchanges") && std::env::args().any(|s| s == "--team") {
			live.extend(steps::exchanges());
		}
		if std::env::args().any(|s| s == "--steps") {
			saved.splice(
				1..1,
				steps::sample(
					"turn-1",
					"chart.csv",
					"stations.md",
					"I checked the two source files for units and station names.",
				),
			);
			live.extend(steps::sample(
				"turn-live",
				"route.md",
				"landmarks.csv",
				"I checked the route and the hilltop viewpoints within walking distance.",
			));
		}
		Self {
			work: None,
			expired: None,
			question: std::env::args().any(|s| s == "--question" || s == "--attention").then(
				|| decodex_protocol::AgentAsyncQuestionDto {
					arrived_live: true,
					id: decodex_protocol::agent_async_question_id("station", 0),
					title: "Which station should we check on Friday?".into(),
					options: vec!["East pier".into(), "Harbor entrance".into()],
				},
			),
			refuse: std::env::args().any(|arg| arg == "--refuse-once"),
			defer: std::env::args().any(|arg| arg == "--late-receipt"),
			delayed: None,
			accounts: accounts::Fixture::default(),
			editing: history::Fixture::default(),
			reviews: reviews::Fixture::default(),
			native_ready: !std::env::args().any(|s| s == "--native-resume"),
			resources: sample_resources(),
			snapshot,
			recovery: if std::env::args().any(|arg| arg == "--recovery") {
				recovery::Recovery::sample()
			} else {
				recovery::Recovery::default()
			},
			samples: (benchmark || std::env::args().any(|arg| arg == "--suggestions"))
				.then(HashMap::new),
			threads: HashMap::from([("tides".into(), saved), ("lisbon".into(), live)]),
		}
	}

	fn add_catalog(&mut self) {
		let time = self.snapshot.work_items[0].created_at_micros;
		for (id, title, summary) in [
			(
				"shores",
				"A guide to coastal birds",
				"Record wing shape, bill length and behavior before assigning a species.",
			),
			(
				"seasons",
				"Spring observations",
				"The first nesting pairs arrived in the second week of March.",
			),
		] {
			self.snapshot.work_items.push(chat(id, title, time - 86_400_000_000, false));
			self.snapshot.archived_work_ids.insert(id.into());
			self.threads.insert(id.into(), exchange("archived", title, summary));
		}
		self.snapshot.agents.push(decodex_protocol::work::Agent {
			id: "tides".into(),
			name: "Field Notes".into(),
			native_thread_id: Some("tides-thread".into()),
			assistant: false,
			managed_conversation_ids: vec![],
			scheduled_wakes: vec![decodex_protocol::AssistantWake {
				watch_work_id: None,
				id: "tide-summary".into(),
				instruction: "Compare the latest tide observations and update the field notebook."
					.into(),
				authority_event_id: 1,
				due_at_micros: Some(time + 86_400_000_000),
				interval_seconds: Some(86_400),
			}],
		});
		assert!(self.snapshot.is_valid());
	}

	fn recorded(
		&self,
		filter: Option<decodex_protocol::AgentAutomationSchedule>,
		before: Option<i64>,
	) -> Option<QueryResultPayload> {
		use decodex_protocol::{
			AgentAutomationHistoryResult, AgentAutomationRun, AgentAutomationRunStatus as Status,
			AgentScheduledFollowupOccurrence as Receipt, AgentScheduledFollowupOrigin,
		};
		let mut runs = Vec::new();
		let mut next_before = None;
		if std::env::args().any(|s| s == "--catalog") {
			let time = self.snapshot.work_items[0].created_at_micros;
			for (id, task, status) in [
				(8, "tide-summary", Status::Completed),
				(7, "station-review", Status::Failed),
				(6, "tide-summary", Status::Completed),
				(5, "field-visit", Status::Interrupted),
				(4, "tide-summary", Status::Completed),
				(3, "station-review", Status::Completed),
				(2, "tide-summary", Status::Completed),
			] {
				let origin =
					AgentScheduledFollowupOrigin::Agent { owner_id: EntityId::new("tides").ok()? };
				let task_id = Some(decodex_protocol::WireText::new(task).ok()?);
				if before.is_some_and(|bound| id >= bound)
					|| filter.as_ref().is_some_and(|s| s.task_id != task_id || s.origin != origin)
				{
					continue;
				}
				if runs.len() == 3 {
					next_before =
						runs.last().map(|r: &AgentAutomationRun| r.occurrence.occurrence_id);
					break;
				}
				runs.push(AgentAutomationRun {
					work_id: EntityId::new("tides").ok()?,
					thread_id: EntityId::new("tides-thread").ok()?,
					turn_id: EntityId::new("turn-1").ok()?,
					status,
					occurrence: Receipt {
						occurrence_id: id,
						origin,
						task_id,
						due_at_micros: time - (8 - id) * 43_200_000_000,
						interval_seconds: Some(86400),
						instruction: Some(
							decodex_protocol::WireText::new(match task {
								"tide-summary" =>
									"Compare the latest tide observations and update the field notebook.",
								"station-review" => "Check whether the station reports local time.",
								_ => "Write a summary of the field visit.",
							})
							.ok()?,
						),
						instruction_truncated: false,
					},
				})
			}
		}
		Some(QueryResultPayload::AgentAutomationHistory(AgentAutomationHistoryResult::Available {
			runs,
			next_before,
		}))
	}

	fn add_team(&mut self) {
		let mut viewpoint = exchange(
			"approach",
			"Check the approach on foot.",
			"The lane climbs steeply. I am checking the ramp.",
		);
		if std::env::args().any(|a| a == "--review-loop") {
			use decodex_protocol::AgentReviewActivity::{Prepare, Reviewer};
			self.threads
				.get_mut("lisbon")
				.expect("sample live chat")
				.push(steps::review("turn-live", Prepare));
			viewpoint
				.insert(1, steps::review("approach", Reviewer { role: "accessibility".into() }));
		}
		self.threads.insert("viewpoint".into(), viewpoint);
		let s = &mut self.snapshot;
		let project = &mut s.projects[0];
		project.lead_agent_id = Some("tides".into());
		let start = s.work_items[0].created_at_micros;
		for (id, title, assignment, reply, active) in [
			(
				"stations",
				"Station data",
				"Check nearby tide stations.",
				"The harbor and coast stations both report local time.",
				false,
			),
			(
				"examples",
				"Worked examples",
				"Compare high and low water.",
				"The 2.4 m range matches the station chart.",
				true,
			),
			(
				"proof",
				"Fact check",
				"Verify the field guide.",
				"I will review the final numbers once the examples are ready.",
				false,
			),
		] {
			let mut row = chat(id, title, start, active);
			row.parent_goal_id = Some("tides".into());
			row.kind = AgentWorkKindDto::Task;
			project.agent_ids.push(id.into());
			s.assignment_previews.insert(format!("{id}-thread"), assignment.into());
			s.work_items.push(row);
			self.threads.insert(id.into(), exchange("first", assignment, reply));
		}
		if std::env::args().any(|arg| arg == "--fleet") {
			for n in 1..=30 {
				let id = format!("observation-{n}");
				let title = format!("Field observation {n}");
				let mut task = chat(&id, &title, start, false);
				task.parent_goal_id = Some(["stations", "examples", "proof"][n % 3].into());
				task.kind = AgentWorkKindDto::Task;
				project.agent_ids.push(id.clone());
				s.work_items.push(task);
				self.threads.insert(id, exchange("visit", &title, "Added to the field notebook."));
			}
		}
		for (i, row) in s.work_items.iter().enumerate() {
			s.agent_slots.insert(row.id.clone(), (i + 1) as u32);
		}
		s.agent_slots
			.insert("native:lisbon:viewpoint-thread".into(), (s.work_items.len() + 1) as u32);
		s.dependencies.push(decodex_protocol::AgentDependencyDto {
			work_item_id: "proof".into(),
			depends_on_id: "examples".into(),
		});
		assert!(s.is_valid());
	}

	fn timeline(&self, work_id: EntityId, thread_id: String) -> Option<AgentTimelineResult> {
		let key = if thread_id == "viewpoint-thread" && work_id.as_str() == "lisbon" {
			"viewpoint"
		} else {
			work_id.as_str()
		};
		let items = self.threads.get(key)?.clone();
		let measured = matches!(key, "stations" | "examples");
		let scale = std::env::args().any(|s| s == "--metrics").then(|| {
			let slot = if key == "viewpoint" { "native:lisbon:viewpoint-thread" } else { key };
			u64::from(self.snapshot.agent_slots.get(slot).copied().unwrap_or(1))
		});
		let account_id = EntityId::new("example").expect("synthetic owner");

		Some(if work_id.as_str() == "tides" {
			AgentTimelineResult::Saved {
				work_id,
				account_id,
				thread_id,
				items,
				observed_activities: vec![],
				scheduled_followup_turns: if std::env::args().any(|s| s == "--scheduled") {
					["turn-1".into()].into()
				} else {
					Default::default()
				},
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
					thread_token_total: scale.map(|v| v * 525),
					thread_token_breakdown: scale.map(|v| {
						decodex_protocol::AgentThreadTokenBreakdown {
							input_tokens: v * 500,
							cached_input_tokens: v * 300,
							output_tokens: v * 25,
							reasoning_output_tokens: v * 10,
						}
					}),
					thread_metrics: scale.map(|n| {
						Box::new(decodex_protocol::AgentThreadMetrics {
							completed_ms: Some((n + 1) * 1480),
							rate: measured.then_some(decodex_protocol::AgentOutputRate {
								estimated: true,
								active: false,
								output_tokens: n * 25,
								duration_ms: 2000,
								started_at_ms: 1_800_000_000_000,
								completed_at_ms: Some(1_800_000_002_000),
							}),
							..Default::default()
						})
					}),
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

	fn query(&mut self, server_id: &ServerId, payload: QueryPayload) -> Option<QueryResultPayload> {
		if matches!(&payload, QueryPayload::GetAgentHistory { work_id, .. } if work_id.as_str() == "lisbon")
			&& std::env::args().any(|s| s == "--expire-question")
			&& let Some(question) = self.question.take()
		{
			self.expired = Some(question.id);
		}
		Some(match payload {
			QueryPayload::GetAgentMessageReceipt { work_id, key } => {
				let (expected, command, seen) = self.delayed.as_mut()?;
				let CommandPayload::Agent { action } = command else { return None };
				let target = match action.as_ref() {
					AgentActionDto::NewConversation { work_id, .. }
					| AgentActionDto::SendConfigured { root_id: work_id, .. } => work_id,
					_ => return None,
				};
				let received = if key.as_str() == expected
					&& target == &work_id
					&& std::mem::replace(seen, true)
				{
					let (id, command, _) = self.delayed.take()?;
					self.send(command, &id).is_some()
				} else {
					false
				};
				QueryResultPayload::AgentMessageReceived(received)
			},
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

			QueryPayload::GetAgentResources { work_id } => QueryResultPayload::AgentResources(
				decodex_protocol::AgentResourcesResult::Available {
					resources: self.resources.get(work_id.as_str()).cloned().unwrap_or_default(),
				},
			),
			QueryPayload::GetResourceOwners { request } => {
				let owners = self
					.snapshot
					.work_items
					.iter()
					.filter(|w| {
						request.archived != Some(true)
							&& self.resources.get(&w.id).is_some_and(|list| {
								list.iter().any(|r| {
									r.identity_key == request.identity_key.as_str()
										&& r.attachment_type == request.attachment_type.as_str()
								})
							})
					})
					.filter_map(|w| {
						Some(decodex_protocol::ResourceOwner {
							thread_id: WireText::new(w.codex_thread_id.as_ref()?).ok()?,
							archived: false,
							work_id: EntityId::new(w.id.clone()).ok(),
							title: w.title.clone(),
							account_id: None,
						})
					})
					.collect();
				QueryResultPayload::ResourceOwners(
					decodex_protocol::ResourceOwnersResult::Available {
						request,
						source: EntityId::new("example").ok()?,
						owners,
						next_cursor: None,
					},
				)
			},
			QueryPayload::GetAgentSample { work_id } => QueryResultPayload::AgentSample(
				self.samples
					.as_ref()?
					.get(work_id.as_str())
					.cloned()
					.unwrap_or_else(|| AgentSampleStatus::idle(work_id)),
			),
			QueryPayload::ListWorkMethods { .. } =>
				QueryResultPayload::WorkMethods(Some(Vec::new())),
			QueryPayload::ListWork(_) => QueryResultPayload::WorkPage(Some(Default::default())),
			QueryPayload::GetAgentArchiveCatalog | QueryPayload::GetAgentSnapshot => {
				let mut snapshot = self.snapshot.clone();
				if let Some(question) = &self.question {
					snapshot.pending_questions.insert(
						"tides".into(),
						decodex_protocol::AgentQuestionTargetDto {
							id: question.id.clone(),
							arrived_live: question.arrived_live,
						},
					);
				}
				QueryResultPayload::AgentSnapshot(AgentSnapshotResult::Available(Box::new(
					snapshot,
				)))
			},
			request @ (QueryPayload::GetAgentPromptEdit { .. }
			| QueryPayload::GetAgentPromptFork { .. }
			| QueryPayload::GetAgentPromptInputUpload { .. }
			| QueryPayload::GetAgentPromptInputSend { .. }) => return self.editing.query(request),
			payload => return self.automation_query(payload),
		})
	}

	fn automation_query(&self, payload: QueryPayload) -> Option<QueryResultPayload> {
		Some(match payload {
			QueryPayload::GetAgentScheduledFollowup { work_id, thread_id, turn_id, after }
				if work_id.as_str() == "tides"
					&& thread_id.as_str() == "tides-thread"
					&& turn_id.as_str() == "turn-1" =>
			{
				use decodex_protocol::{
					AgentAutomationHistoryResult, AgentScheduledFollowupResult,
				};
				let QueryResultPayload::AgentAutomationHistory(
					AgentAutomationHistoryResult::Available { runs, .. },
				) = self.recorded(None, None)?
				else {
					return None;
				};
				let page =
					runs.into_iter().rev().map(|r| r.occurrence).find(|v| {
						v.occurrence_id >= 7 && v.occurrence_id > after.unwrap_or_default()
					});
				QueryResultPayload::AgentScheduledFollowup(if let Some(item) = page {
					let next_after = (item.occurrence_id == 7).then_some(7);
					AgentScheduledFollowupResult::Available {
						work_id,
						thread_id,
						turn_id,
						occurrences: vec![item],
						next_after,
					}
				} else {
					AgentScheduledFollowupResult::Unavailable
				})
			},
			QueryPayload::GetAgentAutomationHistory { before } =>
				return self.recorded(None, before),
			QueryPayload::GetAgentAutomationScheduleHistory { schedule, before } =>
				return self.recorded(Some(schedule), before),
			request @ (QueryPayload::GetAgentGuardianReviews { .. }
			| QueryPayload::GetAgentGuardianDetail { .. }) => return self.reviews.query(request),
			QueryPayload::GetAgentDeliveries { .. } => QueryResultPayload::AgentDeliveries(
				decodex_protocol::AgentDeliveriesResult::Available {
					entries: vec![],
					extent: None,
				},
			),
			QueryPayload::GetAgentExchanges { .. } => QueryResultPayload::AgentExchanges(
				decodex_protocol::AgentExchangesResult::Available {
					source: EntityId::new("example").ok()?,
					entries: vec![],
					questions: self
						.question
						.iter()
						.map(|q| {
							let mut question = q.clone();
							question.options.clear();
							decodex_protocol::AgentExchangeQuestionDto {
								work_id: "tides".into(),
								thread_id: "tides-thread".into(),
								turn_id: "turn-1".into(),
								item_id: "station".into(),
								question,
								pending: true,
								answer: None,
							}
						})
						.collect(),
					questions_truncated: false,
					next_before: None,
				},
			),
			QueryPayload::GetNativeBoard { root, after, .. } =>
				QueryResultPayload::NativeBoard(Some(decodex_protocol::NativeBoardPage {
					root: root.as_str().into(),
					after,
					more: false,
					posts: vec![],
				})),
			QueryPayload::GetNativeAgents { work_id, thread_id: Some(thread_id), .. }
				if work_id.as_str() == "lisbon"
					&& thread_id.as_str() == "viewpoint-thread"
					&& self.threads.contains_key("viewpoint") =>
				QueryResultPayload::NativeAgents(
					decodex_protocol::NativeAgentsResult::Conversation {
						thread_id: thread_id.as_str().into(),
						model: Some(SAMPLE_MODEL.into()),
						reasoning_effort: Some("low".into()),
						can_input: self
							.native_ready
							.then(|| !std::env::args().any(|s| s == "--parent-managed")),
						active_turn: Some("ramp".into()),
						permission_mode: None,
						service_tier: None,
					},
				),
			QueryPayload::GetNativeAgents { work_id, thread_id: None, .. } => {
				let agents =
					if work_id.as_str() == "lisbon" && self.threads.contains_key("examples") {
						vec![decodex_protocol::NativeAgentDto {
							thread_id: "viewpoint-thread".into(),
							parent_thread_id: "lisbon-thread".into(),
							title: "Viewpoint access".into(),
							task: "Check the approach on foot.".into(),
							status: "running".into(),
							model: Some(SAMPLE_MODEL.into()),
							reasoning_effort: Some("low".into()),
						}]
					} else {
						vec![]
					};
				QueryResultPayload::NativeAgents(decodex_protocol::NativeAgentsResult::Available {
					agents,
					next_cursor: None,
				})
			},
			payload => return self.conversation_query(payload),
		})
	}

	fn conversation_query(&self, payload: QueryPayload) -> Option<QueryResultPayload> {
		Some(match payload {
			QueryPayload::SearchConversation { work_id, thread_id, term, options, cursor } =>
				QueryResultPayload::ConversationMatches(self.search_messages(
					work_id.as_str(),
					thread_id,
					term.as_str(),
					options,
					cursor,
				)),
			QueryPayload::GetItemContext { request } => {
				let owner =
					self.snapshot.work_items.iter().find(|w| w.id == request.work_id.as_str())?;
				let items = self.threads.get(request.work_id.as_str())?;
				QueryResultPayload::ItemContext(steps::context(
					owner.codex_thread_id.as_deref()?,
					items,
					request,
				))
			},
			QueryPayload::GetAgentActivityDetail { work_id, turn_id, item_id, cursor: None } =>
				QueryResultPayload::AgentActivityDetail(steps::output(
					self.threads.get(work_id.as_str())?,
					turn_id.as_str(),
					item_id.as_str(),
				)),
			QueryPayload::GetAgentHistory { work_id, .. }
				if self.threads.contains_key(work_id.as_str()) =>
			{
				let tides = work_id.as_str() == "tides";
				QueryResultPayload::AgentHistory(AgentHistoryResult::Available {
					missing_folder: None,
					questions: self.question.iter().filter(|_| tides).cloned().collect(),
					expired_question_ids: self.expired.iter().filter(|_| tides).cloned().collect(),
					questions_truncated: false,
					questions_recovering: false,
					misalignment: self
						.recovery
						.paused
						.clone()
						.filter(|_| work_id.as_str() == "tides"),
					usage: None,
					entries: if work_id.as_str() == "tides" {
						self.recovery.saved.clone()
					} else {
						vec![]
					},
					has_more: false,
					next_before: None,
					live: vec![],
				})
			},
			QueryPayload::GetAgentTimeline { work_id, thread_id, cursor: None }
				if thread_id.as_str() == format!("{}-thread", work_id.as_str())
					|| (work_id.as_str() == "lisbon"
						&& thread_id.as_str() == "viewpoint-thread") =>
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
			QueryPayload::GetAgentInputReceipts { work_id, after } => {
				let mut items =
					self.recovery.pending.iter().filter(|e| {
						work_id.as_str() == "tides" && e.id > after.unwrap_or_default()
					});
				let entries: Vec<_> = items.next().cloned().into_iter().collect();
				let next_after = items.next().and_then(|_| entries.first().map(|e| e.id));
				QueryResultPayload::AgentInputReceipts(
					decodex_protocol::AgentInputReceiptsResult::Available {
						work_id,
						entries,
						next_after,
						shortened: false,
					},
				)
			},
			payload => return self.catalog_query(payload),
		})
	}

	// Synthetic workspace only. The desktop uses the service's native search, including
	// its own visibility checks, excerpt projection and opaque continuation.
	fn search_messages(
		&self,
		work: &str,
		thread: EntityId,
		term: &str,
		options: decodex_protocol::ConversationSearchOptions,
		cursor: Option<WireText>,
	) -> Option<decodex_protocol::ConversationMatches> {
		use decodex_protocol::{ConversationMatch, ConversationMatches, ConversationSearchMatcher};

		let owner = self.snapshot.work_items.iter().find(|w| w.id == work)?;
		if owner.codex_thread_id.as_deref() != Some(thread.as_str()) || term.trim().is_empty() {
			return None;
		}
		let start = cursor.map(|c| c.as_str().parse::<usize>()).transpose().ok()?.unwrap_or(0);
		let matcher = ConversationSearchMatcher::new(term, options);
		let mut matches = self
			.threads
			.get(work)?
			.iter()
			.filter_map(|item| {
				let AgentTimelineContent::Item { kind, phase, turn_id, item_id, text, .. } = item
				else {
					return None;
				};
				if kind != "userMessage"
					&& !(kind == "agentMessage"
						&& matches!(phase.as_deref(), Some("final_answer" | "partial_answer")))
				{
					return None;
				}
				let range = matcher.find(text)?;
				let left = text.ceil_char_boundary(range.start.saturating_sub(48));
				let right = text.floor_char_boundary((range.end + 96).min(text.len()));
				Some(ConversationMatch {
					thread_id: thread.clone(),
					turn_id: WireText::new(turn_id).ok()?,
					item_id: WireText::new(item_id).ok()?,
					snippet: text[left..right].into(),
				})
			})
			.skip(start);
		let data = matches.by_ref().take(20).collect::<Vec<_>>();
		let next_cursor =
			matches.next().and_then(|_| WireText::new((start + data.len()).to_string()).ok());
		Some(ConversationMatches { data, next_cursor })
	}

	fn catalog_query(&self, payload: QueryPayload) -> Option<QueryResultPayload> {
		Some(match payload {
			QueryPayload::ListNativeThreads { search, .. } => {
				let filter = search.map(|q| q.as_str().to_lowercase()).unwrap_or_default();
				let mut threads = Vec::new();
				if std::env::args().any(|s| s == "--catalog") {
					for (index, (id, title, subtitle)) in [
						(
							"notes",
							"Compare two coastal routes",
							"Compare the cliff path with the inland route for a half-day walk.",
						),
						(
							"map",
							"Map the shoreline",
							"Mark the public access paths and tide gauges on the map.",
						),
						(
							"books",
							"Books about navigation",
							"Pick three introductory books on navigation for next month.",
						),
					]
					.into_iter()
					.enumerate()
					{
						if !title.to_lowercase().contains(&filter) {
							continue;
						}
						threads.push(decodex_protocol::NativeThreadCandidate {
							thread_id: format!("example-{id}"),
							title: title.into(),
							preview: Some(subtitle.into()),
							updated_at_micros: self.snapshot.work_items[0].created_at_micros
								- (index as i64 + 1) * 3_600_000_000,
							project: (index != 2).then(|| decodex_protocol::NativeThreadProject {
								id: "notes".into(),
								name: "Coastal notes".into(),
							}),
						})
					}
				}
				QueryResultPayload::NativeThreads(Some(NativeThreadPage {
					threads,
					next_cursor: None,
				}))
			},
			QueryPayload::ListPinnedThreads { .. } =>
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
			QueryPayload::GetAgentPermissionProfiles { .. } =>
				QueryResultPayload::AgentPermissionProfiles(AgentPermissionState::NotConnected),
			QueryPayload::GetAgentUsageEstimate { .. } =>
				QueryResultPayload::AgentUsageEstimate(AgentUsageEstimateResult::NotReported),
			other => return self.accounts.query(other),
		})
	}

	fn auxiliary(&mut self, action: AgentActionDto, request: &str) -> Option<EntityId> {
		match action {
			request @ AgentActionDto::ApproveGuardianDenial { .. } => self.reviews.accept(request),
			AgentActionDto::PrepareNativeAgent { work_id, thread_id }
				if work_id.as_str() == "lisbon"
					&& thread_id.as_str() == "viewpoint-thread"
					&& self.threads.contains_key("viewpoint") =>
			{
				self.native_ready = true;
				Some(work_id)
			},
			AgentActionDto::NativeAgentInput {
				work_id,
				thread_id,
				text,
				expected_turn: Some(turn),
			} if self.native_ready
				&& !std::env::args().any(|arg| arg == "--parent-managed")
				&& work_id.as_str() == "lisbon"
				&& thread_id.as_str() == "viewpoint-thread"
				&& turn.as_str() == "ramp" =>
			{
				self.threads.get_mut("viewpoint")?.extend(exchange(
					request,
					text.as_str(),
					"I added the ramp to the route notes.",
				));
				Some(work_id)
			},
			AgentActionDto::AddResourceLink { work_id, title, url } => {
				let list = self.resources.entry(work_id.as_str().to_owned()).or_default();
				if !list.iter().any(|r| r.identity_key == url.as_str()) {
					list.push(decodex_protocol::AgentResourceDto {
						id: request.into(),
						attachment_type: "decodex.link".into(),
						identity_key: url.as_str().into(),
						payload_json:
							serde_json::json!({"title":title.as_str(),"url":url.as_str()})
								.to_string(),
						payload_omitted: false,
						created_at: 1700000000,
					});
				}
				Some(work_id)
			},
			AgentActionDto::RemoveResource { work_id, attachment_type, identity_key } => {
				self.resources.get_mut(work_id.as_str())?.retain(|r| {
					r.identity_key != identity_key.as_str()
						|| r.attachment_type != attachment_type.as_str()
				});
				Some(work_id)
			},
			request @ (AgentActionDto::RetryInput { .. }
			| AgentActionDto::CancelCapacityRetry { .. }
			| AgentActionDto::ContinueMisalignment { .. }) => self.recovery.accept(request),
			other => self.history_action(other, request),
		}
	}

	fn send(&mut self, payload: CommandPayload, request: &str) -> Option<EntityId> {
		let CommandPayload::Agent { action } = payload else { return None };
		let (id, text) = match *action {
			AgentActionDto::Respond { work_id, event_id, .. } if self.work.is_some() => {
				let idx = self
					.snapshot
					.pending_events
					.iter()
					.position(|e| e.id == event_id && e.work_item_id == work_id.as_str())?;
				self.snapshot.pending_events.remove(idx);
				return Some(work_id);
			},
			AgentActionDto::AnswerQuestion { work_id, question_id, answer }
				if work_id.as_str() == "tides"
					&& self.question.as_ref()?.id == question_id.as_str() =>
			{
				self.question = None;
				(work_id, answer)
			},
			AgentActionDto::SkipQuestion { work_id, thread_id, question_id }
				if work_id.as_str() == "tides"
					&& thread_id.as_str() == "tides-thread"
					&& self.question.as_ref()?.id == question_id.as_str() =>
			{
				self.question = None;
				return Some(work_id);
			},
			AgentActionDto::GenerateSample { work_id, thread_id, prompt } => {
				let turn =
					self.threads.get(work_id.as_str())?.iter().rev().find_map(
						|item| match item {
							AgentTimelineContent::TurnBoundary {
								turn_id, completed: true, ..
							} => Some(turn_id),
							_ => None,
						},
					)?;
				let text = if prompt.as_str().contains("different suggestion") {
					"Write a checklist for preparing a coastal walk."
				} else {
					"Give me a field example to go with these notes."
				};
				self.samples.as_mut()?.insert(
					work_id.as_str().into(),
					AgentSampleStatus {
						work_id: work_id.clone(),
						thread_id: Some(thread_id),
						prompt: Some(prompt),
						request_id: Some(WireText::new(request).ok()?),
						phase: AgentSamplePhase::Ready,
						answer: Some(AgentSampleAnswer {
							source_turn_id: WireText::new(turn).ok()?,
							response_id: WireText::new("sample").ok()?,
							text: Some(text.into()),
							input_tokens: None,
							cached_input_tokens: None,
							output_tokens: None,
						}),
					},
				);
				return Some(work_id);
			},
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
			other => return self.auxiliary(other, request),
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
		let search = |thread, phrase| {
			client.search_conversation(
				id("tides"),
				id(thread),
				WireText::new(phrase).expect("query"),
				None,
			)
		};
		let page = search("tides-thread", "TIDAL RANGE").await?.expect("saved answer");
		assert_eq!(page.data.len(), 1);
		assert_eq!(page.data[0].item_id.as_str(), "turn-1-agentMessage");
		assert!(page.data[0].snippet.contains("tidal range"));
		assert!(search("lisbon-thread", "Baixa").await?.is_none());
		assert!(search("tides-thread", "Baixa").await?.expect("no match").data.is_empty());
		let action = AgentActionDto::SendConfigured {
			root_id: id("tides"),
			text: HistoryText::new("潮汐观察记录").expect("example text"),
			execution: Default::default(),
			attachments: vec![],
			task_references: vec![],
		};
		let key = IdempotencyKey::new("test-send").expect("key");
		assert!(matches!(client.execute(action, key).await?,
			AgentCommandResponse::Accepted { work_id } if work_id == id("tides")));
		assert!(matches!(client.timeline(id("tides"), id("tides-thread"), None).await?,
			AgentTimelineResult::Saved { items, .. } if items.len() == 6));
		let page = search("tides-thread", "观察记录").await?.expect("saved prompt");
		assert_eq!(page.data.len(), 1);
		assert_eq!(page.data[0].snippet, "潮汐观察记录");
		assert_eq!(page.data[0].item_id.as_str(), "test-3-userMessage");
		Ok(())
	};
	tokio::select! {
		error = server => error,
		result = desktop => result,
	}
}
