//! Public-API proof of one exact Conversation continuation after reopening SQLite.

use getrandom as _;
use serde as _;
use serde_json as _;
use sha2 as _;
use tempfile::TempDir;
use zeroize::Zeroizing;

use decodex_core::{
	self, AccountId, AccountOperationId, AccountOperationKind, AccountOperationPhase,
	AccountProvider, AccountSelectionMode, BlobStore, ContextPackInput, ContextPackPolicy,
	ContinuationCommandOutcome, ContinuationPlanKind, ConversationId, CredentialBinding,
	CredentialFingerprint, CredentialStoreSchemaVersion, CredentialVersion, DecodexPaths,
	DecodexRoot, HistoryItemId, HistoryItemKind, HistoryMediaType, HistoryMetadata, ItemStatus,
	MAX_PROVIDER_THREAD_ID_BYTES, PinnedContextSource, PossibleSideEffects, ProcessBootIdentity,
	ProcessControlKind, ProcessDeathEvidence, ProcessDeathEvidenceId, ProcessDeathEvidenceKind,
	ProcessExecutionAuthorization, ProcessExecutionEpochId, ProcessGenerationAccountBinding,
	ProcessGenerationId, ProcessGenerationIntent, ProcessGenerationState, ProcessIdentity,
	ProcessIsolationKind, ProcessRunnerIdentity, ProcessStartIdentity, ProviderAttemptConsumer,
	ProviderAttemptId, ProviderAttemptPreparation, ProviderAttemptState, ProviderDuplicateRisk,
	ProviderEvidenceId, ProviderEvidenceSource, ProviderIdentity, ProviderPositiveEvidence,
	ProviderRequestId, ProviderRequestKey, ProviderRequestKeys, ProviderTerminalOutcome,
	RoutingCommandOutcome, RuntimeSessionId, RuntimeSessionState, SameThreadContinuationEvidence,
	ServiceTier, TurnId, TurnRole,
};
use decodex_database::{
	self, AccountAdministrationOutcome, AccountOperationPreparation, AdmitInitialConversationTurn,
	AuthorizeProviderDispatchOutcome, BindConversationContinuation, BindRuntimeSessionThread,
	BindRuntimeSessionThreadOutcome, CodexAccountCapabilityAttestation, CommandIdentity,
	ConversationInitialRoute, ConversationInitialRouteOutcome, ConversationNativeSettings,
	ConversationPreEffectEvidenceKind, ConversationRoutingSuccessorOutcome,
	ConversationTerminalizationOutcome, ConversationThreadEstablishmentReadback,
	CreateConversationRecord, CreateConversationRoutingSuccessor, CredentialKey, CredentialRecord,
	FenceRuntimeSessionThreadStart, FenceRuntimeSessionThreadStartOutcome,
	FreshConversationProcessGeneration, InitialConversationTurnAdmissionOutcome,
	InitialModelReviewOutcome, InitialModelSource, OrdinaryRuntimeSessionResumeReadback,
	OrdinaryTaskConversationProjection, OrdinaryTaskPreSessionState, PlanContinuation,
	PlanInitialThreadContinuation, PrepareConversationProcessGeneration,
	PrepareConversationProcessGenerationOutcome, PrepareProcessGenerationOutcome,
	PrepareProviderAttemptOutcome, ProcessGenerationMutationOutcome,
	ProviderAttemptMutationOutcome, ProviderAttemptRejection,
	ReconcileConversationThreadEstablishment, RecordConversationNativeSettings, RecordHistoryItem,
	ReviewInitialModelSettings, RouteConversationInitial, RoutingControlOutcome,
	RuntimeSessionBindingReceipt, RuntimeSessionThreadBindingReadback, SqliteStore, StoreError,
	StoredRuntimeSession, SuccessfulRuntimeSessionThreadStart, TerminalizeConversationTurn,
	TurnReservationOutcome,
};

const ACCOUNT_ID: &str = "10000000-0000-4000-8000-000000000001";
const ALTERNATE_ACCOUNT_ID: &str = "10000000-0000-4000-8000-000000000002";
const OPERATION_ID: &str = "20000000-0000-4000-8000-000000000001";
const ALTERNATE_OPERATION_ID: &str = "20000000-0000-4000-8000-000000000002";
const CONVERSATION_ID: &str = "30000000-0000-4000-8000-000000000001";
const ALTERNATE_CONVERSATION_ID: &str = "30000000-0000-4000-8000-000000000002";
const GENERATION_ID: &str = "40000000-0000-4000-8000-000000000001";
const EXECUTION_EPOCH_ID: &str = "50000000-0000-4000-8000-000000000001";
const ATTEMPT_ID: &str = "60000000-0000-4000-8000-000000000001";
const REQUEST_ID: &str = "70000000-0000-4000-8000-000000000001";
const EVIDENCE_ID: &str = "80000000-0000-4000-8000-000000000001";
const INITIAL_PLAN_ID: &str = "90000000-0000-4000-8000-000000000001";
const CONTINUATION_PLAN_ID: &str = "a0000000-0000-4000-8000-000000000001";
const INITIAL_HISTORY_ID: &str = "b0000000-0000-4000-8000-000000000001";
const ASSISTANT_TURN_ID: &str = "c0000000-0000-4000-8000-000000000001";
const ASSISTANT_HISTORY_ID: &str = "d0000000-0000-4000-8000-000000000001";
const LATER_TURN_ID: &str = "e0000000-0000-4000-8000-000000000001";
const LATER_HISTORY_ID: &str = "f0000000-0000-4000-8000-000000000001";
const DEATH_EVIDENCE_ID: &str = "11000000-0000-4000-8000-000000000001";
const REHYDRATED_GENERATION_ID: &str = "12000000-0000-4000-8000-000000000001";
const PROVIDER_ACCOUNT_ID: &str = "fixture-provider-account";
const ALTERNATE_PROVIDER_ACCOUNT_ID: &str = "fixture-provider-account-2";
const PROVIDER_TURN_ID: &str = "fixture-provider-turn-1";
const DIGEST_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const DIGEST_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const DIGEST_C: &str = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";
const DIGEST_D: &str = "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd";

struct RestartConversation {
	account_id: AccountId,
	credential: CredentialBinding,
	alternate_account_id: AccountId,
	conversation_id: ConversationId,
	route: ConversationInitialRoute,
	initial_session: StoredRuntimeSession,
}

struct RestartProcess {
	generation_id: ProcessGenerationId,
	execution_epoch_id: ProcessExecutionEpochId,
	process_identity: ProcessIdentity,
}

struct RestartThread {
	thread_binding: BindRuntimeSessionThread,
	bound_session: RuntimeSessionThreadBindingReadback,
	codex_thread_id: String,
}

struct RestartAttempt {
	preparation: ProviderAttemptPreparation,
	attempt_id: ProviderAttemptId,
	request_id: ProviderRequestId,
	provider_key: ProviderRequestKey,
}

struct ResumedTurn {
	resume: OrdinaryRuntimeSessionResumeReadback,
	later_turn_id: TurnId,
}

struct ContinuedTurn {
	resumed: ResumedTurn,
	routing_decision_id: String,
}

fn history_item(
	conversation_id: &ConversationId,
	runtime_session_id: &RuntimeSessionId,
	turn_id: &TurnId,
	turn_sequence: i64,
	turn_role: TurnRole,
	history_item_id: &str,
	text: &str,
) -> RecordHistoryItem {
	RecordHistoryItem {
		conversation_id: conversation_id.clone(),
		runtime_session_id: runtime_session_id.clone(),
		turn_id: turn_id.clone(),
		turn_sequence,
		turn_role,
		possible_side_effects: PossibleSideEffects::Unknown,
		history_item_id: HistoryItemId::new(history_item_id).expect("history item identity"),
		ordinal: 0,
		kind: HistoryItemKind::Message,
		status: ItemStatus::Completed,
		text: text.to_owned(),
		media_type: HistoryMediaType::new("text/markdown").expect("history media type"),
		metadata: HistoryMetadata::empty(),
		expected_revision: None,
		artifact: None,
	}
}

async fn enroll_fixture_account(
	store: &SqliteStore,
	account_id: &str,
	operation_id: &str,
	provider_account_id: &str,
	fingerprint: &str,
	label: &str,
	payload: &[u8],
) -> (AccountId, CredentialBinding) {
	let typed_account_id = AccountId::new(account_id).expect("account identity");
	let typed_operation_id = AccountOperationId::new(operation_id).expect("operation identity");
	let provider = ProviderIdentity::new(AccountProvider::Chatgpt, provider_account_id)
		.expect("provider identity");
	let credential = CredentialBinding {
		schema_version: CredentialStoreSchemaVersion::V1,
		version: CredentialVersion::new(1).expect("credential version"),
		fingerprint: CredentialFingerprint::new(fingerprint).expect("credential fingerprint"),
		provider,
		writer_operation_id: typed_operation_id,
	};

	store
		.prepare_account_operation(&AccountOperationPreparation {
			operation_id: credential.writer_operation_id.clone(),
			account_id: typed_account_id.clone(),
			kind: AccountOperationKind::Enroll,
			display_label: Some(label.into()),
			enabled: Some(true),
			expected_account_revision: None,
			expected: None,
			target: Some(credential.clone()),
			provider: credential.provider.clone(),
		})
		.await
		.expect("prepare fixture enrollment");
	store
		.create_credential(CredentialRecord {
			key: CredentialKey {
				account_id: account_id.into(),
				schema_version: 1,
				credential_version: 1,
				fingerprint: fingerprint.into(),
				writer_operation_id: operation_id.into(),
				provider: "chatgpt".into(),
				provider_account_id: provider_account_id.into(),
			},
			payload: Zeroizing::new(payload.to_vec()),
		})
		.expect("save fixture credential");

	for (from, to) in [
		(AccountOperationPhase::Prepared, AccountOperationPhase::StoreApplied),
		(AccountOperationPhase::StoreApplied, AccountOperationPhase::Committed),
	] {
		store
			.advance_account_operation(&credential.writer_operation_id, from, to, None)
			.await
			.expect("commit fixture enrollment");
	}

	(typed_account_id, credential)
}

#[tokio::test]
async fn conversation_continues_on_the_same_thread_after_sqlite_reopen_without_duplicate_dispatch()
{
	let temporary = tempfile::tempdir().expect("temporary Decodex root");
	let canonical_root = temporary.path().canonicalize().expect("canonical temporary root");
	let root = DecodexRoot::new(canonical_root).expect("typed Decodex root");
	let paths = root.paths();
	let blob_store = BlobStore::open(paths.clone()).expect("open blob store");
	let store = SqliteStore::open(&paths).expect("open SQLite product store");
	let initial = create_restart_conversation(&store, &temporary).await;

	verify_initial_admission(&store, &blob_store, &paths, &initial).await;

	let process = prepare_restart_process(&store, &initial).await;
	let bound = bind_restart_thread(&store, &initial, &process).await;

	verify_restart_binding_replay(&store, &paths, &initial, &process, &bound).await;
	verify_native_settings_observations(
		&store,
		&root,
		&bound.bound_session,
		&process.generation_id,
	)
	.await;

	let attempt = prepare_restart_attempt(&store, &initial, &process, &bound).await;
	let assistant_turn_id = record_restart_response(&store, &blob_store, &initial).await;
	let evidence_id = record_restart_evidence(&store, &attempt, &bound).await;

	complete_restart_turn(
		&store,
		&blob_store,
		&initial,
		&bound,
		&attempt,
		assistant_turn_id,
		evidence_id,
	)
	.await;
	record_restart_process_death(&store, &process).await;
	drop(store);

	let reopened = SqliteStore::open(&paths).expect("reopen SQLite after daemon restart");
	let saved =
		reopened.read_conversation_request(&initial.conversation_id).await.unwrap().unwrap();

	assert_eq!(saved.service_tier.as_str(), "ultrafast");

	reopened.revalidate().await.expect("revalidate reopened SQLite");

	verify_changed_default_after_restart(&reopened, &temporary, &initial, &bound).await;

	let resumed = reserve_restart_continuation(&reopened, &blob_store, &initial, &bound).await;
	let continued =
		plan_restart_continuation(&reopened, &blob_store, &initial, &bound, resumed).await;

	verify_restart_dispatch_uniqueness(
		&reopened,
		&blob_store,
		&initial,
		&process,
		&bound,
		&attempt,
		&continued,
	)
	.await;
}

async fn create_restart_conversation(
	store: &SqliteStore,
	temporary: &TempDir,
) -> RestartConversation {
	let (account_id, credential, alternate_account_id) = import_ready_accounts(store).await;
	let conversation_id = ConversationId::new(CONVERSATION_ID).expect("conversation identity");
	let conversation_command =
		CommandIdentity::new("conversation-conversation", b"create restart conversation")
			.expect("conversation command");
	let conversation = store
		.create_conversation(
			&conversation_command,
			&CreateConversationRecord {
				initial_model_source: Some(InitialModelSource {
					account_id: account_id.clone(),
					account_revision: 1,
				}),
				conversation_id: conversation_id.clone(),
				title: "SQLite restart proof".to_owned(),
				message: "Start the persisted task.".to_owned(),
				working_directory: temporary.path().display().to_string(),
				model: "gpt-5.6-sol".to_owned(),
				reasoning_effort: Some("high".to_owned()),
				service_tier: ServiceTier::new("ultrafast").expect("service tier"),
			},
		)
		.await
		.expect("create Conversation conversation");

	assert_eq!(conversation.revision, 1);

	let route = match store
		.route_conversation_initial(
			"conversation-route",
			&RouteConversationInitial {
				conversation_id: conversation_id.clone(),
				expected_conversation_revision: 1,
			},
		)
		.await
		.expect("route initial Conversation")
	{
		ConversationInitialRouteOutcome::Fresh(route) => route,
		other => panic!("initial route was not fresh: {other:?}"),
	};

	assert_eq!(route.decision.selected_account_id.as_ref(), Some(&account_id));

	let initial_plan = match store
		.plan_initial_thread_continuation(
			"conversation-initial-plan",
			&PlanInitialThreadContinuation {
				operation_id: "91000000-0000-4000-8000-000000000001".to_owned(),
				routing_decision_id: route.decision_id.clone(),
				expected_conversation_revision: 1,
				plan_id: INITIAL_PLAN_ID.to_owned(),
			},
		)
		.await
		.expect("plan initial thread")
	{
		ContinuationCommandOutcome::Success(plan) => plan,
		ContinuationCommandOutcome::Rejected(rejection) => {
			panic!("initial plan was rejected: {rejection:?}")
		},
	};
	let initial_session =
		initial_plan.runtime_session.clone().expect("initial plan owns a RuntimeSession");

	assert_eq!(initial_plan.plan.kind, ContinuationPlanKind::InitialThread);
	assert_eq!(initial_session.state, RuntimeSessionState::Starting);
	assert_eq!(initial_session.account_snapshot.source_account_id, account_id);

	RestartConversation {
		account_id,
		credential,
		alternate_account_id,
		conversation_id,
		route,
		initial_session,
	}
}

async fn verify_initial_admission(
	store: &SqliteStore,
	blob_store: &BlobStore,
	paths: &DecodexPaths,
	initial: &RestartConversation,
) {
	let admission_request = AdmitInitialConversationTurn {
		expected_conversation_revision: 1,
		expected_runtime_session_revision: 1,
		continuation_plan_id: INITIAL_PLAN_ID.to_owned(),
		message: history_item(
			&initial.conversation_id,
			&initial.initial_session.runtime_session_id,
			&initial.route.turn_id,
			1,
			TurnRole::User,
			INITIAL_HISTORY_ID,
			"Start the persisted task.",
		),
	};
	let initial_admission = store
		.admit_initial_conversation_turn(
			blob_store,
			"conversation-initial-admission",
			&admission_request,
		)
		.await
		.expect("admit initial user Turn");

	assert!(matches!(
		initial_admission,
		InitialConversationTurnAdmissionOutcome::Fresh(ref admission)
			if admission.turn.turn_id == initial.route.turn_id && admission.turn.revision == 1
	));

	let admission_replay = store
		.admit_initial_conversation_turn(
			blob_store,
			"conversation-initial-admission",
			&admission_request,
		)
		.await
		.expect("replay committed initial turn admission");
	let InitialConversationTurnAdmissionOutcome::Fresh(original_admission) = &initial_admission
	else {
		panic!("original admission is fresh");
	};

	assert_eq!(
		admission_replay,
		InitialConversationTurnAdmissionOutcome::Replayed(original_admission.clone())
	);

	let reopened_admission_store = SqliteStore::open(paths).expect("reopen initial admission");

	assert_eq!(
		reopened_admission_store
			.admit_initial_conversation_turn(
				blob_store,
				"conversation-initial-admission",
				&admission_request
			)
			.await
			.expect("replay initial admission after reopen"),
		InitialConversationTurnAdmissionOutcome::Replayed(original_admission.clone())
	);

	let mut changed_admission = admission_request.clone();

	changed_admission.message.text = "Different initial user input".into();

	assert!(matches!(
		reopened_admission_store
			.admit_initial_conversation_turn(
				blob_store,
				"conversation-initial-admission",
				&changed_admission
			)
			.await,
		Err(StoreError::IdempotencyConflict)
	));
	assert_eq!(
		reopened_admission_store
			.conversation_history(blob_store, &initial.conversation_id, None, 10)
			.await
			.expect("initial history remains unique")
			.entries
			.len(),
		1
	);

	drop(reopened_admission_store);
}

async fn admit_restart_process(
	store: &SqliteStore,
	initial: &RestartConversation,
	generation_id: &ProcessGenerationId,
) -> FreshConversationProcessGeneration {
	let process_admission = match store
		.prepare_conversation_process_generation(
			"conversation-process-admission",
			&PrepareConversationProcessGeneration {
				conversation_id: initial.conversation_id.clone(),
				expected_conversation_revision: 1,
				runtime_session_id: initial.initial_session.runtime_session_id.clone(),
				expected_runtime_session_revision: 1,
				turn_id: initial.route.turn_id.clone(),
				expected_turn_revision: 1,
				continuation_plan_id: INITIAL_PLAN_ID.to_owned(),
				routing_decision_id: initial.route.decision_id.clone(),
				selected_account_id: initial.account_id.clone(),
				process_generation_id: generation_id.clone(),
			},
		)
		.await
		.expect("admit process generation")
	{
		PrepareConversationProcessGenerationOutcome::Fresh(admission) => admission,
		other => panic!("process admission was not fresh: {other:?}"),
	};
	let pre_spawn_readback = store
		.reconcile_conversation_thread_establishment(&ReconcileConversationThreadEstablishment {
			conversation_id: initial.conversation_id.clone(),
			expected_conversation_revision: 1,
			runtime_session_id: initial.initial_session.runtime_session_id.clone(),
			expected_runtime_session_revision: 1,
			turn_id: initial.route.turn_id.clone(),
			expected_turn_revision: 1,
			continuation_plan_id: INITIAL_PLAN_ID.to_owned(),
			routing_decision_id: initial.route.decision_id.clone(),
			selected_account_id: initial.account_id.clone(),
			process_generation_id: generation_id.clone(),
		})
		.await
		.expect("reconcile admitted generation before spawn");

	assert!(matches!(
		pre_spawn_readback,
		ConversationThreadEstablishmentReadback::DefinitelyNotStarted(ref evidence)
			if evidence.process_generation_revision.is_none()
				&& evidence.kind == ConversationPreEffectEvidenceKind::AdmissionRejected
				&& evidence.evidence_id == "conversation-process-admission"
	));

	process_admission
}

async fn prepare_restart_process(
	store: &SqliteStore,
	initial: &RestartConversation,
) -> RestartProcess {
	let generation_id = ProcessGenerationId::new(GENERATION_ID).expect("generation identity");
	let process_admission = admit_restart_process(store, initial, &generation_id).await;
	let execution_epoch_id =
		ProcessExecutionEpochId::new(EXECUTION_EPOCH_ID).expect("execution epoch identity");
	let boot_id = ProcessBootIdentity::new("fixture-boot").expect("boot identity");
	let intent = ProcessGenerationIntent {
		generation_id: generation_id.clone(),
		account_id: initial.account_id.clone(),
		runner_identity: ProcessRunnerIdentity::new(format!("sha256:{DIGEST_A}"))
			.expect("runner identity"),
		intended_boot_id: boot_id.clone(),
		control_kind: ProcessControlKind::StdioOnlyBestEffortEof,
		isolation_kind: ProcessIsolationKind::Session,
		execution_authorization: ProcessExecutionAuthorization::new(
			execution_epoch_id.clone(),
			DIGEST_B,
		)
		.expect("execution authorization"),
	};
	let process_binding =
		ProcessGenerationAccountBinding::new(1, initial.credential.clone(), DIGEST_C)
			.expect("process account binding");
	let process_fence = match store
		.prepare_conversation_bound_process_generation(&intent, &process_binding, process_admission)
		.await
		.expect("fence process generation")
	{
		PrepareProcessGenerationOutcome::Fresh(fence) => fence,
		other => panic!("process generation was not fresh: {other:?}"),
	};

	assert_eq!(process_fence.revision(), 1);

	let process_identity = ProcessIdentity::new(
		boot_id,
		41_001,
		ProcessStartIdentity::new("fixture-process-start").expect("process start identity"),
		41_001,
		41_001,
	)
	.expect("process identity");

	assert!(matches!(
		store
			.bind_process_generation_identity(&generation_id, 1, &process_identity)
			.await
			.expect("bind process identity"),
		ProcessGenerationMutationOutcome::Applied(ref mutation)
			if mutation.revision == 2 && mutation.state == ProcessGenerationState::Starting
	));
	assert!(matches!(
		store
			.mark_process_generation_ready(&generation_id, 2)
			.await
			.expect("mark process ready"),
		ProcessGenerationMutationOutcome::Applied(ref mutation)
			if mutation.revision == 3 && mutation.state == ProcessGenerationState::Ready
	));

	RestartProcess { generation_id, execution_epoch_id, process_identity }
}

async fn bind_restart_thread(
	store: &SqliteStore,
	initial: &RestartConversation,
	process: &RestartProcess,
) -> RestartThread {
	let thread_authority = match store
		.fence_runtime_session_thread_start(
			"conversation-thread-fence",
			&FenceRuntimeSessionThreadStart {
				conversation_id: initial.conversation_id.clone(),
				expected_conversation_revision: 1,
				runtime_session_id: initial.initial_session.runtime_session_id.clone(),
				expected_revision: 1,
				turn_id: initial.route.turn_id.clone(),
				expected_turn_revision: 1,
				continuation_plan_id: INITIAL_PLAN_ID.to_owned(),
				process_generation_id: process.generation_id.clone(),
				process_generation_revision: 3,
				process_execution_epoch_id: process.execution_epoch_id.clone(),
				thread_start_request_id: 1,
				thread_start_request_sha256: DIGEST_A.to_owned(),
			},
		)
		.await
		.expect("fence Codex thread start")
	{
		FenceRuntimeSessionThreadStartOutcome::Fresh(authority) => authority,
		other => panic!("thread-start fence was not fresh: {other:?}"),
	};
	let codex_thread_id = "x".repeat(MAX_PROVIDER_THREAD_ID_BYTES);
	let thread_binding = thread_authority.into_binding(SuccessfulRuntimeSessionThreadStart {
		response_id: 1,
		response_sha256: DIGEST_B.to_owned(),
		codex_thread_id: codex_thread_id.clone(),
	});
	let mut oversized_binding = thread_binding.clone();

	oversized_binding.successful_response.codex_thread_id =
		"x".repeat(MAX_PROVIDER_THREAD_ID_BYTES + 1);

	assert!(matches!(
		store.bind_runtime_session_thread("oversized-provider-thread", &oversized_binding).await,
		Err(StoreError::InvalidInput(_))
	));

	let bound_session = match store
		.bind_runtime_session_thread("conversation-thread-binding", &thread_binding)
		.await
		.expect("bind Codex thread")
	{
		BindRuntimeSessionThreadOutcome::Applied(binding) => binding,
		other => panic!("thread binding was not applied: {other:?}"),
	};

	assert_eq!(bound_session.revision, 3);
	assert_eq!(bound_session.codex_thread_id, codex_thread_id);

	RestartThread { thread_binding, bound_session, codex_thread_id }
}

async fn verify_restart_binding_replay(
	store: &SqliteStore,
	paths: &DecodexPaths,
	initial: &RestartConversation,
	process: &RestartProcess,
	bound: &RestartThread,
) {
	let replayed = store
		.bind_runtime_session_thread("conversation-thread-binding", &bound.thread_binding)
		.await
		.expect("replay committed thread binding");

	assert_eq!(replayed, BindRuntimeSessionThreadOutcome::Replayed(bound.bound_session.clone()));

	let reopened_binding_store = SqliteStore::open(paths).expect("reopen committed binding");

	assert_eq!(
		reopened_binding_store
			.bind_runtime_session_thread("conversation-thread-binding", &bound.thread_binding)
			.await
			.expect("replay binding after reopen"),
		BindRuntimeSessionThreadOutcome::Replayed(bound.bound_session.clone())
	);
	assert_eq!(
		reopened_binding_store
			.reconcile_conversation_thread_establishment(
				&ReconcileConversationThreadEstablishment {
					conversation_id: initial.conversation_id.clone(),
					expected_conversation_revision: 1,
					runtime_session_id: initial.initial_session.runtime_session_id.clone(),
					expected_runtime_session_revision: 1,
					turn_id: initial.route.turn_id.clone(),
					expected_turn_revision: 1,
					continuation_plan_id: INITIAL_PLAN_ID.into(),
					routing_decision_id: initial.route.decision_id.clone(),
					selected_account_id: initial.account_id.clone(),
					process_generation_id: process.generation_id.clone(),
				}
			)
			.await
			.expect("recover lost binding receipt"),
		ConversationThreadEstablishmentReadback::Bound(bound.bound_session.clone())
	);

	for field in ["conversation_revision", "turn_revision", "request_digest", "response_digest"] {
		let mut changed = bound.thread_binding.clone();

		match field {
			"conversation_revision" => changed.expected_conversation_revision += 1,
			"turn_revision" => changed.expected_turn_revision += 1,
			"request_digest" => changed.thread_start_request_sha256 = DIGEST_C.into(),
			_ => changed.successful_response.response_sha256 = DIGEST_C.into(),
		}

		assert!(
			matches!(
				reopened_binding_store
					.bind_runtime_session_thread("conversation-thread-binding", &changed)
					.await
					.expect("reject changed binding replay"),
				BindRuntimeSessionThreadOutcome::Rejected(_)
			),
			"changed {field} must not replay the original binding"
		);
	}

	drop(reopened_binding_store);
}

async fn prepare_restart_attempt(
	store: &SqliteStore,
	initial: &RestartConversation,
	process: &RestartProcess,
	bound: &RestartThread,
) -> RestartAttempt {
	let attempt_id = ProviderAttemptId::new(ATTEMPT_ID).expect("attempt identity");
	let request_id = ProviderRequestId::new(REQUEST_ID).expect("provider request identity");
	let provider_key =
		ProviderRequestKey::new("app-server:fixture:1").expect("provider correlation key");
	let preparation = ProviderAttemptPreparation::new(
		attempt_id.clone(),
		ProviderAttemptConsumer::ConversationTurn {
			conversation_id: initial.conversation_id.clone(),
			turn_id: initial.route.turn_id.clone(),
		},
		INITIAL_PLAN_ID,
		request_id.clone(),
		DIGEST_C,
		ProviderRequestKeys::new(None, Some(provider_key.clone())).expect("provider keys"),
		ProviderDuplicateRisk::OriginalIntent,
	)
	.expect("provider-attempt preparation");
	let mut malformed = preparation.clone();

	malformed.request_digest = "z".repeat(64);

	assert!(
		matches!(
			store
				.prepare_provider_attempt(
					&malformed,
					&process.generation_id,
					3,
					&process.execution_epoch_id,
					Some(&RuntimeSessionBindingReceipt::from_binding(&bound.bound_session)),
					(Some(1), Some(1)),
				)
				.await,
			Err(StoreError::InvalidInput(_))
		),
		"non-hex request digest must not create a durable attempt"
	);
	assert!(
		store.read_provider_attempt(&attempt_id).await.expect("read rejected attempt").is_none()
	);

	let prepared = match store
		.prepare_provider_attempt(
			&preparation,
			&process.generation_id,
			3,
			&process.execution_epoch_id,
			Some(&RuntimeSessionBindingReceipt::from_binding(&bound.bound_session)),
			(Some(1), Some(1)),
		)
		.await
		.expect("prepare provider attempt")
	{
		PrepareProviderAttemptOutcome::Fresh(prepared) => prepared,
		other => panic!("provider attempt was not fresh: {other:?}"),
	};
	let authorized = match store
		.authorize_provider_attempt_dispatch(prepared, &process.generation_id, 3)
		.await
		.expect("authorize provider dispatch")
	{
		AuthorizeProviderDispatchOutcome::Fresh(fence) => fence,
		other => panic!("provider dispatch was not freshly authorized: {other:?}"),
	};

	assert_eq!(authorized.attempt_revision(), 2);

	RestartAttempt { preparation, attempt_id, request_id, provider_key }
}

async fn record_restart_response(
	store: &SqliteStore,
	blob_store: &BlobStore,
	initial: &RestartConversation,
) -> TurnId {
	let assistant_turn_id = TurnId::new(ASSISTANT_TURN_ID).expect("assistant Turn identity");

	store
		.record_history_item(
			blob_store,
			&CommandIdentity::new("conversation-assistant-history", b"assistant reply")
				.expect("assistant history command"),
			&history_item(
				&initial.conversation_id,
				&initial.initial_session.runtime_session_id,
				&assistant_turn_id,
				2,
				TurnRole::Assistant,
				ASSISTANT_HISTORY_ID,
				"The first persisted response.",
			),
		)
		.await
		.expect("record assistant response");

	assistant_turn_id
}

async fn record_restart_evidence(
	store: &SqliteStore,
	attempt: &RestartAttempt,
	bound: &RestartThread,
) -> ProviderEvidenceId {
	let evidence_id = ProviderEvidenceId::new(EVIDENCE_ID).expect("provider evidence identity");
	let evidence = ProviderPositiveEvidence::new(
		evidence_id.clone(),
		attempt.attempt_id.clone(),
		attempt.request_id.clone(),
		ProviderEvidenceSource::ProviderReceipt,
		ProviderTerminalOutcome::Succeeded,
		attempt.provider_key.clone(),
		Some("fixture-provider-receipt".to_owned()),
		Some(bound.codex_thread_id.clone()),
		Some(PROVIDER_TURN_ID.to_owned()),
		DIGEST_D,
	)
	.expect("positive provider evidence");
	let mut missing_receipt = evidence.clone();

	missing_receipt.provider_receipt_id = None;

	let mut invalid_digest = evidence.clone();

	invalid_digest.witness_digest = "z".repeat(64);

	let mut oversized_turn = evidence.clone();

	oversized_turn.provider_turn_id = Some("x".repeat(513));

	for invalid in [missing_receipt, invalid_digest, oversized_turn] {
		assert!(
			matches!(
				store.record_provider_attempt_positive_evidence(2, &invalid).await.expect("reject malformed evidence"),
				ProviderAttemptMutationOutcome::Rejected {
					rejection: ProviderAttemptRejection::InvalidEvidence,
					actual,
				} if actual.revision == 2 && actual.state == ProviderAttemptState::DispatchAuthorized
			),
			"malformed evidence must not terminalize an attempt"
		);
	}

	assert!(matches!(
		store
			.record_provider_attempt_positive_evidence(2, &evidence)
			.await
			.expect("record positive provider evidence"),
		ProviderAttemptMutationOutcome::Applied(ref mutation)
			if mutation.revision == 3 && mutation.state == ProviderAttemptState::Succeeded
	));
	assert!(matches!(
		store.record_provider_attempt_positive_evidence(2, &evidence).await.expect("replay terminal evidence"),
		ProviderAttemptMutationOutcome::Replayed(ref mutation)
			if mutation.revision == 3 && mutation.state == ProviderAttemptState::Succeeded
	));

	let mut changed_witness = evidence.clone();

	changed_witness.witness_digest = "f".repeat(64);

	let mut changed_outcome = evidence.clone();

	changed_outcome.outcome = ProviderTerminalOutcome::FailedDefinitive;

	let mut changed_receipt = evidence.clone();

	changed_receipt.provider_receipt_id = None;

	for changed in [changed_witness, changed_outcome, changed_receipt] {
		assert!(
			matches!(
				store.record_provider_attempt_positive_evidence(2, &changed).await.expect("reject changed evidence"),
				ProviderAttemptMutationOutcome::Rejected {
					rejection: ProviderAttemptRejection::EvidenceConflict,
					actual,
				} if actual.revision == 3 && actual.state == ProviderAttemptState::Succeeded
			),
			"changed evidence must not replay a terminal receipt"
		);
	}

	evidence_id
}

async fn complete_restart_turn(
	store: &SqliteStore,
	blob_store: &BlobStore,
	initial: &RestartConversation,
	bound: &RestartThread,
	attempt: &RestartAttempt,
	assistant_turn_id: TurnId,
	evidence_id: ProviderEvidenceId,
) {
	let terminalized = match store
		.terminalize_conversation_turn(
			"conversation-terminalization",
			&TerminalizeConversationTurn {
				conversation_id: initial.conversation_id.clone(),
				expected_conversation_revision: 1,
				runtime_session_id: initial.initial_session.runtime_session_id.clone(),
				expected_runtime_session_revision: 3,
				user_turn_id: initial.route.turn_id.clone(),
				expected_user_turn_revision: 1,
				assistant_turn: Some((assistant_turn_id, 1)),
				provider_attempt_id: attempt.attempt_id.clone(),
				expected_provider_attempt_revision: 3,
				provider_evidence_id: evidence_id,
				provider_outcome: ProviderTerminalOutcome::Succeeded,
				provider_thread_id: bound.codex_thread_id.clone(),
				provider_turn_id: PROVIDER_TURN_ID.to_owned(),
			},
		)
		.await
		.expect("terminalize Conversation Turn")
	{
		ConversationTerminalizationOutcome::Applied(readback) => readback,
		other => panic!("Conversation terminalization was not applied: {other:?}"),
	};

	assert_eq!(terminalized.runtime_session_revision, 4);
	assert!(
		matches!(
			store
				.bind_runtime_session_thread("conversation-thread-binding", &bound.thread_binding)
				.await
				.expect("read stale establishment request"),
			BindRuntimeSessionThreadOutcome::Rejected(_)
		),
		"a completed turn must not restore old establishment authority"
	);
	assert_eq!(
		store
			.conversation_history(blob_store, &initial.conversation_id, None, 10)
			.await
			.expect("read initial history")
			.entries
			.len(),
		2
	);
}

async fn record_restart_process_death(store: &SqliteStore, process: &RestartProcess) {
	let death = ProcessDeathEvidence::new(
		ProcessDeathEvidenceId::new(DEATH_EVIDENCE_ID).expect("death evidence identity"),
		process.generation_id.clone(),
		ProcessDeathEvidenceKind::ExactTerminationExit,
		process.process_identity.boot_id.clone(),
		Some(process.process_identity.clone()),
		DIGEST_A,
	)
	.expect("positive process death evidence");

	assert!(matches!(
		store
			.record_process_generation_death(3, &death)
			.await
			.expect("record process death before restart"),
		ProcessGenerationMutationOutcome::Applied(ref mutation)
			if mutation.revision == 4 && mutation.state == ProcessGenerationState::Dead
	));
}

async fn verify_changed_default_after_restart(
	reopened: &SqliteStore,
	temporary: &TempDir,
	initial: &RestartConversation,
	bound: &RestartThread,
) {
	let routing = reopened
		.read_account_routing_control()
		.await
		.expect("read account routing before changing the default");
	let changed_routing = match reopened
		.set_account_order(
			routing.revision,
			&[initial.alternate_account_id.clone(), initial.account_id.clone()],
		)
		.await
		.expect("change the automatic preference order for new conversations")
	{
		RoutingControlOutcome::Updated { routing } => routing,
		other => panic!("account routing did not update: {other:?}"),
	};

	assert_eq!(changed_routing.mode, AccountSelectionMode::Balanced);
	assert_eq!(changed_routing.order.first(), Some(&initial.alternate_account_id));

	let projection = reopened
		.read_ordinary_task_conversations(Some(&initial.conversation_id), None, 1)
		.await
		.expect("read durable Conversation projection after restart");

	assert!(matches!(
		projection.as_slice(),
		[OrdinaryTaskConversationProjection::Current(row)]
			if row.title == "SQLite restart proof"
				&& row.codex_thread_id.as_deref() == Some(bound.codex_thread_id.as_str())
	));

	let alternate_conversation_id =
		ConversationId::new(ALTERNATE_CONVERSATION_ID).expect("alternate conversation identity");

	reopened
		.create_conversation(
			&CommandIdentity::new(
				"alternate-conversation-conversation",
				b"create alternate conversation",
			)
			.expect("alternate conversation command"),
			&CreateConversationRecord {
				initial_model_source: None,
				conversation_id: alternate_conversation_id.clone(),
				title: "Independent account affinity proof".to_owned(),
				message: "Start an independent task.".to_owned(),
				working_directory: temporary.path().display().to_string(),
				model: "gpt-5.6-sol".to_owned(),
				reasoning_effort: Some("high".to_owned()),
				service_tier: decodex_core::ServiceTier::standard(),
			},
		)
		.await
		.expect("create alternate Conversation conversation");

	let alternate_route = match reopened
		.route_conversation_initial(
			"alternate-conversation-route",
			&RouteConversationInitial {
				conversation_id: alternate_conversation_id,
				expected_conversation_revision: 1,
			},
		)
		.await
		.expect("route alternate Conversation")
	{
		ConversationInitialRouteOutcome::Fresh(route) => route,
		other => panic!("alternate initial route was not fresh: {other:?}"),
	};

	assert_eq!(
		alternate_route.decision.selected_account_id.as_ref(),
		Some(&initial.alternate_account_id),
		"a new conversation follows the automatic preference order",
	);
}

async fn reserve_restart_continuation(
	reopened: &SqliteStore,
	blob_store: &BlobStore,
	initial: &RestartConversation,
	bound: &RestartThread,
) -> ResumedTurn {
	let resume = reopened
		.read_ordinary_runtime_session_for_resume(&initial.conversation_id)
		.await
		.expect("read restart projection")
		.expect("active RuntimeSession survives restart");

	assert_eq!(resume.runtime_session_id, initial.initial_session.runtime_session_id);
	assert_eq!(resume.runtime_session_revision, 4);
	assert_eq!(resume.codex_thread_id, bound.codex_thread_id);
	assert_eq!(resume.source_account_id, initial.account_id);
	assert_eq!(resume.next_turn_sequence, 3);
	assert!(resume.has_acknowledged_turn);
	assert!(!resume.has_active_turn);
	assert!(!resume.has_unresolved_provider_attempt);

	let later_turn_id = TurnId::new(LATER_TURN_ID).expect("later Turn identity");
	let later_history = history_item(
		&initial.conversation_id,
		&resume.runtime_session_id,
		&later_turn_id,
		resume.next_turn_sequence,
		TurnRole::User,
		LATER_HISTORY_ID,
		"Continue after restart.",
	);

	assert!(matches!(
		reopened
			.reserve_user_turn_with_history_item(
				blob_store,
				&CommandIdentity::new("conversation-later-turn", b"continue after restart")
					.expect("later Turn command"),
				&later_history,
			)
			.await
			.expect("reserve later user Turn"),
		TurnReservationOutcome::Fresh(ref reservation)
			if reservation.turn_id == later_turn_id && reservation.sequence == 3
	));

	ResumedTurn { resume, later_turn_id }
}

async fn plan_restart_continuation(
	reopened: &SqliteStore,
	blob_store: &BlobStore,
	initial: &RestartConversation,
	bound: &RestartThread,
	resumed: ResumedTurn,
) -> ContinuedTurn {
	let continuation_binding = match reopened
		.bind_conversation_continuation(
			"conversation-continuation-route",
			&BindConversationContinuation {
				operation_id: "a1000000-0000-4000-8000-000000000001".to_owned(),
				conversation_id: initial.conversation_id.clone(),
				expected_conversation_revision: 1,
				source_runtime_session_id: resumed.resume.runtime_session_id.clone(),
				expected_source_runtime_session_revision: resumed.resume.runtime_session_revision,
				turn_id: resumed.later_turn_id.clone(),
			},
		)
		.await
		.expect("bind restart continuation")
	{
		RoutingCommandOutcome::Success(binding) => binding,
		RoutingCommandOutcome::Rejected(rejection) => {
			panic!("restart continuation binding was rejected: {rejection:?}")
		},
	};
	let fallback_pack = decodex_core::compile_context_pack(ContextPackInput {
		conversation_id: initial.conversation_id.clone(),
		possible_side_effects: PossibleSideEffects::Unknown,
		policy: ContextPackPolicy::new(4_096, 4).expect("Context Pack policy"),
		pinned: PinnedContextSource::new(
			"restart-proof",
			1,
			"This fallback is inert because same-thread evidence exists.",
		)
		.expect("pinned Context Pack source"),
		optional_sources: vec![],
	})
	.expect("compile fallback Context Pack");
	let continuation_request = PlanContinuation {
		operation_id: "a2000000-0000-4000-8000-000000000001".to_owned(),
		routing_decision_id: continuation_binding.decision_id.clone(),
		expected_consumer_revision: 1,
		plan_id: CONTINUATION_PLAN_ID.to_owned(),
		fallback_runtime_session_id: "a3000000-0000-4000-8000-000000000001".to_owned(),
		fallback_account_snapshot_id: continuation_binding.account_snapshot_id,
		fallback_context_pack_id: "a4000000-0000-4000-8000-000000000001".to_owned(),
	};
	let continuation = match reopened
		.plan_continuation(
			blob_store,
			"conversation-continuation-plan",
			&continuation_request,
			&fallback_pack,
		)
		.await
		.expect("plan restart continuation")
	{
		ContinuationCommandOutcome::Success(plan) => plan,
		ContinuationCommandOutcome::Rejected(rejection) => {
			panic!("restart continuation plan was rejected: {rejection:?}")
		},
	};

	assert_eq!(continuation.plan.kind, ContinuationPlanKind::SameThread);
	assert_eq!(continuation.plan.codex_thread_id.as_deref(), Some(bound.codex_thread_id.as_str()));
	assert_eq!(continuation.plan.source_runtime_session_id, resumed.resume.runtime_session_id);
	assert_eq!(continuation.plan.source_runtime_session_revision, 4);
	assert_eq!(continuation.plan.selected_account_id, initial.account_id);
	assert_ne!(continuation.plan.selected_account_id, initial.alternate_account_id);
	assert!(matches!(
		continuation.plan.same_thread_evidence,
		Some(SameThreadContinuationEvidence::ProviderAttempt {
			ref attempt_id,
			attempt_revision: 3,
			..
		}) if attempt_id.as_str() == ATTEMPT_ID
	));

	ContinuedTurn { resumed, routing_decision_id: continuation_binding.decision_id }
}

async fn verify_restart_dispatch_uniqueness(
	reopened: &SqliteStore,
	blob_store: &BlobStore,
	initial: &RestartConversation,
	process: &RestartProcess,
	bound: &RestartThread,
	attempt: &RestartAttempt,
	continued: &ContinuedTurn,
) {
	let rehydrated_generation_id =
		ProcessGenerationId::new(REHYDRATED_GENERATION_ID).expect("rehydrated generation identity");

	assert!(matches!(
		reopened
			.prepare_conversation_process_generation(
				"conversation-rehydrated-process-admission",
				&PrepareConversationProcessGeneration {
					conversation_id: initial.conversation_id.clone(),
					expected_conversation_revision: 1,
					runtime_session_id: continued.resumed.resume.runtime_session_id.clone(),
					expected_runtime_session_revision: continued
						.resumed
						.resume
						.runtime_session_revision,
					turn_id: continued.resumed.later_turn_id.clone(),
					expected_turn_revision: 1,
					continuation_plan_id: CONTINUATION_PLAN_ID.to_owned(),
					routing_decision_id: continued.routing_decision_id.clone(),
					selected_account_id: initial.account_id.clone(),
					process_generation_id: rehydrated_generation_id,
				},
			)
			.await
			.expect("admit rehydrated process generation"),
		PrepareConversationProcessGenerationOutcome::Fresh(_)
	));
	assert!(matches!(
		reopened
			.prepare_provider_attempt(
				&attempt.preparation,
				&process.generation_id,
				3,
				&process.execution_epoch_id,
				Some(&RuntimeSessionBindingReceipt::from_binding(&bound.bound_session)),
				(Some(1), Some(1)),
			)
			.await
			.expect("replay original provider attempt"),
		PrepareProviderAttemptOutcome::Replayed(ref mutation)
			if mutation.revision == 3 && mutation.state == ProviderAttemptState::Succeeded
	));

	let attempts = reopened
		.read_provider_attempt_page(None, None, None, 16)
		.await
		.expect("read provider attempts");

	assert_eq!(attempts.len(), 1, "restart must not create a duplicate dispatch intent");
	assert_eq!(attempts[0].attempt_id, attempt.attempt_id);
	assert_eq!(
		reopened
			.conversation_history(blob_store, &initial.conversation_id, None, 10)
			.await
			.expect("read history after restart")
			.entries
			.len(),
		3
	);
}

async fn import_ready_accounts(store: &SqliteStore) -> (AccountId, CredentialBinding, AccountId) {
	let (account_id, credential) = enroll_fixture_account(
		store,
		ACCOUNT_ID,
		OPERATION_ID,
		PROVIDER_ACCOUNT_ID,
		DIGEST_A,
		"Primary fixture account",
		b"opaque-primary-fixture-credential",
	)
	.await;
	let (alternate_account_id, _) = enroll_fixture_account(
		store,
		ALTERNATE_ACCOUNT_ID,
		ALTERNATE_OPERATION_ID,
		ALTERNATE_PROVIDER_ACCOUNT_ID,
		DIGEST_B,
		"Alternate fixture account",
		b"opaque-alternate-fixture-credential",
	)
	.await;
	assert!(
		store
			.attest_codex_account_capability(&CodexAccountCapabilityAttestation {
				build_identity: "fixture-codex-build".to_owned(),
				executable_sha256: DIGEST_A.to_owned(),
				schema_sha256: DIGEST_B.to_owned(),
				callback_profile_sha256: DIGEST_C.to_owned(),
				login_chatgpt_auth_tokens: true,
				refresh_callback: true,
			})
			.await
			.expect("attest Codex account capability")
	);

	(account_id, credential, alternate_account_id)
}

#[tokio::test]
async fn retired_fixed_selection_restores_automatic_routing_once_after_reopen() {
	let temporary = tempfile::tempdir().unwrap();
	let root = DecodexRoot::new(temporary.path().canonicalize().unwrap()).unwrap();
	let paths = root.paths();
	let original = SqliteStore::open(&paths).unwrap();
	let (primary, _, alternate) = import_ready_accounts(&original).await;
	let before = original.read_account_routing_control().await.unwrap();
	assert_eq!(before.order, vec![primary.clone(), alternate.clone()]);
	let database_path = original.path().to_owned();
	drop(original);

	// Model a pin saved by the previous desktop release without restoring its command.
	let legacy = rusqlite::Connection::open(database_path).unwrap();
	assert_eq!(
		legacy
			.execute(
				"UPDATE account_routing_control SET mode = 'fixed', fixed_account_id = ?1
				 WHERE singleton = 1",
				[alternate.as_str()],
			)
			.unwrap(),
		1
	);
	drop(legacy);

	let first = SqliteStore::open(&paths).unwrap();
	let second = SqliteStore::open(&paths).unwrap();
	assert_eq!(
		first.read_account_routing_control().await.unwrap().mode,
		AccountSelectionMode::Fixed(alternate)
	);
	let (first_start, second_start) = tokio::join!(
		first.restore_automatic_account_selection(),
		second.restore_automatic_account_selection()
	);
	first_start.unwrap();
	second_start.unwrap();
	drop(first);
	drop(second);

	let reopened = SqliteStore::open(&paths).unwrap();
	reopened.restore_automatic_account_selection().await.unwrap();
	let restored = reopened.read_account_routing_control().await.unwrap();
	assert_eq!(restored.mode, AccountSelectionMode::Balanced);
	assert_eq!(restored.revision, before.revision + 1);
	assert_eq!(restored.order, before.order);

	let conversation_id = ConversationId::new(CONVERSATION_ID).unwrap();
	reopened
		.create_conversation(
			&CommandIdentity::new("automatic-create", b"new conversation").unwrap(),
			&CreateConversationRecord {
				conversation_id: conversation_id.clone(),
				title: "Automatic account selection".into(),
				message: "Start this conversation.".into(),
				working_directory: temporary.path().display().to_string(),
				model: "gpt-5.6-sol".into(),
				reasoning_effort: None,
				service_tier: ServiceTier::standard(),
				initial_model_source: None,
			},
		)
		.await
		.unwrap();
	assert!(matches!(
		reopened
			.route_conversation_initial(
				"automatic-route",
				&RouteConversationInitial { conversation_id, expected_conversation_revision: 1 },
			)
			.await
			.unwrap(),
		ConversationInitialRouteOutcome::Fresh(route)
			if route.decision.selected_account_id == Some(primary)
	));
}

#[tokio::test]
async fn original_reasoning_choice_survives_reopen_and_idempotent_creation() {
	for effort in [None, Some("none"), Some("provider-effort-over-thirty-two-characters")] {
		let temporary = tempfile::tempdir().unwrap();
		let root = DecodexRoot::new(temporary.path().canonicalize().unwrap()).unwrap();
		let paths = root.paths();
		let store = SqliteStore::open(&paths).unwrap();
		let id = ConversationId::new(CONVERSATION_ID).unwrap();
		let command = CommandIdentity::new("original-effort", b"original-effort").unwrap();
		let record = CreateConversationRecord {
			initial_model_source: None,
			conversation_id: id.clone(),
			title: "Native reasoning".into(),
			message: "Preserve the original input".into(),
			working_directory: "/tmp".into(),
			model: "native-model".into(),
			reasoning_effort: effort.map(str::to_owned),
			service_tier: ServiceTier::new("flex").unwrap(),
		};
		let created = store.create_conversation(&command, &record).await.unwrap();
		let original = store.read_conversation_request(&id).await.unwrap().unwrap();

		assert_eq!(original.reasoning_effort.as_deref(), effort);

		drop(store);

		let reopened = SqliteStore::open(&paths).unwrap();

		assert_eq!(reopened.read_conversation_request(&id).await.unwrap(), Some(original));

		let replay = reopened.create_conversation(&command, &record).await.unwrap();

		assert_eq!(replay, created);

		for invalid in ["", "bad\neffort", &"x".repeat(129)] {
			let mut rejected = record.clone();

			rejected.reasoning_effort = Some(invalid.into());

			assert!(
				reopened
					.create_conversation(
						&CommandIdentity::new("invalid-effort", b"invalid-effort").unwrap(),
						&rejected
					)
					.await
					.is_err()
			);
		}
	}
}

#[tokio::test]
async fn creation_receipt_readback_is_exact_and_survives_reopen() {
	let temporary = tempfile::tempdir().unwrap();
	let root = DecodexRoot::new(temporary.path().canonicalize().unwrap()).unwrap();
	let paths = root.paths();
	let store = SqliteStore::open(&paths).unwrap();
	let id = ConversationId::new(CONVERSATION_ID).unwrap();
	let command = CommandIdentity::new("receipt-original", b"exact request").unwrap();

	assert_eq!(store.read_conversation_creation_receipt(&command, &id).await.unwrap(), None);

	let record = CreateConversationRecord {
		initial_model_source: None,
		conversation_id: id.clone(),
		title: "Original request".into(),
		message: "Keep this message".into(),
		working_directory: "/tmp".into(),
		model: "native-model".into(),
		reasoning_effort: None,
		service_tier: decodex_core::ServiceTier::standard(),
	};
	let created = store.create_conversation(&command, &record).await.unwrap();

	assert_eq!(
		store.read_conversation_creation_receipt(&command, &id).await.unwrap(),
		Some(created.clone())
	);

	let different_key = CommandIdentity::new("unseen-command", b"exact request").unwrap();

	assert_eq!(store.read_conversation_creation_receipt(&different_key, &id).await.unwrap(), None);

	let changed = CommandIdentity::new("receipt-original", b"changed request").unwrap();

	assert!(matches!(
		store.read_conversation_creation_receipt(&changed, &id).await,
		Err(StoreError::IdempotencyConflict)
	));

	let other = ConversationId::new("30000000-0000-4000-8000-000000000099").unwrap();

	assert!(matches!(
		store.read_conversation_creation_receipt(&command, &other).await,
		Err(StoreError::IdempotencyConflict)
	));

	drop(store);

	let reopened = SqliteStore::open(&paths).unwrap();

	assert_eq!(
		reopened.read_conversation_creation_receipt(&command, &id).await.unwrap(),
		Some(created)
	);
	assert_eq!(
		reopened.read_conversation_request(&id).await.unwrap().unwrap().message,
		record.message
	);
}

#[tokio::test]
async fn initial_model_source_survives_reopen_and_rejects_changed_replays() {
	let temporary = tempfile::tempdir().unwrap();
	let root = DecodexRoot::new(temporary.path().canonicalize().unwrap()).unwrap();
	let paths = root.paths();
	let store = SqliteStore::open(&paths).unwrap();
	let command = CommandIdentity::new("source-bound-create", b"original request").unwrap();
	let source =
		InitialModelSource { account_id: AccountId::new(ACCOUNT_ID).unwrap(), account_revision: 7 };
	let record = CreateConversationRecord {
		conversation_id: ConversationId::new(CONVERSATION_ID).unwrap(),
		title: "Source-bound request".into(),
		message: "Preserve this original input".into(),
		working_directory: "/tmp".into(),
		model: "native-model".into(),
		reasoning_effort: None,
		service_tier: decodex_core::ServiceTier::standard(),
		initial_model_source: Some(source.clone()),
	};
	let created = store.create_conversation(&command, &record).await.unwrap();

	drop(store);

	let reopened = SqliteStore::open(&paths).unwrap();
	let request =
		reopened.read_conversation_request(&record.conversation_id).await.unwrap().unwrap();

	assert_eq!(request.initial_model_source, Some(source.clone()));
	assert_eq!(request.message, record.message);
	assert_eq!(request.working_directory, record.working_directory);
	assert_eq!(request.reasoning_effort, None);
	assert_eq!(request.service_tier.as_str(), "default");
	assert_eq!(reopened.create_conversation(&command, &record).await.unwrap(), created);

	for replacement in [
		None,
		Some(InitialModelSource { account_revision: 8, ..source.clone() }),
		Some(InitialModelSource {
			account_id: AccountId::new(ALTERNATE_ACCOUNT_ID).unwrap(),
			..source.clone()
		}),
	] {
		let mut changed = record.clone();

		changed.initial_model_source = replacement;

		assert!(matches!(
			reopened.create_conversation(&command, &changed).await,
			Err(StoreError::IdempotencyConflict)
		));
	}

	let mut invalid = record.clone();

	invalid.initial_model_source = Some(InitialModelSource { account_revision: 0, ..source });

	assert!(matches!(
		reopened.create_conversation(&command, &invalid).await,
		Err(StoreError::InvalidInput(_))
	));
	assert_eq!(
		reopened.read_conversation_request(&record.conversation_id).await.unwrap(),
		Some(request)
	);
}

async fn seed_model_review(store: &SqliteStore) -> CreateConversationRecord {
	let (account_id, _, _) = import_ready_accounts(store).await;
	let request = CreateConversationRecord {
		conversation_id: ConversationId::new(CONVERSATION_ID).expect("review conversation"),
		title: "Keep saved request".to_owned(),
		message: "Original user input".to_owned(),
		working_directory: "/tmp/original-source".to_owned(),
		model: "gpt-5.6-sol".to_owned(),
		reasoning_effort: Some("high".to_owned()),
		service_tier: decodex_core::ServiceTier::standard(),
		initial_model_source: Some(InitialModelSource { account_id, account_revision: 9 }),
	};

	store
		.create_conversation(
			&CommandIdentity::new("review-create", b"original request").expect("command"),
			&request,
		)
		.await
		.expect("save original request");

	let before = store
		.read_ordinary_task_conversations(Some(&request.conversation_id), None, 1)
		.await
		.expect("read before source rejection");

	assert!(matches!(
		store
			.route_conversation_initial(
				"review-original-route",
				&RouteConversationInitial {
					conversation_id: request.conversation_id.clone(),
					expected_conversation_revision: 1,
				}
			)
			.await
			.expect("block stale source"),
		ConversationInitialRouteOutcome::Rejected(_)
	));

	let after = store
		.read_ordinary_task_conversations(Some(&request.conversation_id), None, 1)
		.await
		.expect("read after source rejection");
	let (
		OrdinaryTaskConversationProjection::Current(before),
		OrdinaryTaskConversationProjection::Current(after),
	) = (&before[0], &after[0])
	else {
		panic!("current source task");
	};

	assert!(
		after.updated_at_micros > before.updated_at_micros,
		"other clients must accept the changed review state"
	);

	request
}

#[tokio::test]
async fn model_review_is_explicit_revision_fenced_and_idempotent_after_reopen() {
	for (effort, tier) in [(None, None), (Some("low"), Some("flex"))] {
		let temporary = tempfile::tempdir().expect("temporary review store");
		let root = DecodexRoot::new(temporary.path().canonicalize().expect("canonical root"))
			.expect("root");
		let paths = root.paths();
		let store = SqliteStore::open(&paths).expect("open review store");
		let original = seed_model_review(&store).await;
		let mut review = ReviewInitialModelSettings {
			conversation_id: original.conversation_id.clone(),
			expected_revision: 2,
			model: "gpt-6-astra".to_owned(),
			reasoning_effort: effort.map(str::to_owned),
			service_tier: tier
				.map(|tier| ServiceTier::new(tier).expect("tier"))
				.unwrap_or_else(ServiceTier::standard),
			source: InitialModelSource {
				account_id: AccountId::new(ACCOUNT_ID).expect("account"),
				account_revision: 1,
			},
		};

		assert_eq!(
			store
				.review_initial_model_settings("stale-review", &review)
				.await
				.expect("stale review"),
			InitialModelReviewOutcome::Rejected
		);

		review.expected_revision = 1;

		let (first, concurrent) = tokio::join!(
			store.review_initial_model_settings("confirmed-review", &review),
			store.review_initial_model_settings("concurrent-review", &review),
		);
		let first = first.expect("first review");
		let concurrent = concurrent.expect("concurrent review");
		let winning_key = match (&first, &concurrent) {
			(
				InitialModelReviewOutcome::Applied { revision: 2, replayed: false },
				InitialModelReviewOutcome::Rejected,
			) => "confirmed-review",
			(
				InitialModelReviewOutcome::Rejected,
				InitialModelReviewOutcome::Applied { revision: 2, replayed: false },
			) => "concurrent-review",
			other => panic!("exactly one confirmation must win: {other:?}"),
		};

		drop(store);

		let store = SqliteStore::open(&paths).expect("reopen reviewed request");

		assert_eq!(
			store.review_initial_model_settings(winning_key, &review).await.expect("replay review"),
			InitialModelReviewOutcome::Applied { revision: 2, replayed: true }
		);

		let saved = store
			.read_conversation_request(&original.conversation_id)
			.await
			.expect("read reviewed request")
			.expect("saved request");

		assert_eq!(saved.message, original.message);
		assert_eq!(saved.working_directory, original.working_directory);
		assert_eq!(saved.model, review.model);
		assert_eq!(saved.reasoning_effort, review.reasoning_effort);
		assert_eq!(saved.service_tier, review.service_tier.clone());
		assert_eq!(saved.initial_model_source, Some(review.source.clone()));

		let mut changed = review.clone();

		changed.model = "gpt-5.6-sol".to_owned();

		assert!(matches!(
			store.review_initial_model_settings(winning_key, &changed).await,
			Err(StoreError::IdempotencyConflict)
		));
		assert!(matches!(
			store
				.route_conversation_initial(
					"review-confirmed-route",
					&RouteConversationInitial {
						conversation_id: original.conversation_id.clone(),
						expected_conversation_revision: 2,
					}
				)
				.await
				.expect("route reviewed settings"),
			ConversationInitialRouteOutcome::Fresh(_)
		));

		review.expected_revision = 2;

		assert_eq!(
			store
				.review_initial_model_settings("review-after-route", &review)
				.await
				.expect("reject late review"),
			InitialModelReviewOutcome::Rejected
		);

		let rows = store
			.read_ordinary_task_conversations(Some(&original.conversation_id), None, 1)
			.await
			.expect("read confirmed task");
		let OrdinaryTaskConversationProjection::Current(task) = &rows[0] else {
			panic!("current task");
		};

		assert!(!task.has_admitted_user_turn, "confirmation alone does not send");
		assert!(task.runtime_session_id.is_none(), "confirmation alone does not spawn");
	}
}

#[tokio::test]
async fn initial_model_source_survives_reopen_and_rejects_changed_routing() {
	for (source_id, source_revision, accepted) in
		[(ACCOUNT_ID, 1, true), (ACCOUNT_ID, 3, false), (ALTERNATE_ACCOUNT_ID, 1, false)]
	{
		let temporary = tempfile::tempdir().expect("temporary model-source root");
		let root = DecodexRoot::new(temporary.path().canonicalize().expect("canonical root"))
			.expect("typed root");
		let paths = root.paths();
		let store = SqliteStore::open(&paths).expect("open source store");

		import_ready_accounts(&store).await;

		let source = InitialModelSource {
			account_id: AccountId::new(source_id).expect("source identity"),
			account_revision: source_revision,
		};
		let command = CommandIdentity::new("source-create", b"source creation").expect("command");
		let mut request = CreateConversationRecord {
			conversation_id: ConversationId::new(CONVERSATION_ID).expect("conversation identity"),
			title: "Source-bound creation".to_owned(),
			message: "Use the reviewed model settings".to_owned(),
			working_directory: temporary.path().display().to_string(),
			model: "gpt-6-astra".to_owned(),
			reasoning_effort: Some("low".to_owned()),
			service_tier: decodex_core::ServiceTier::standard(),
			initial_model_source: Some(source.clone()),
		};

		store.create_conversation(&command, &request).await.expect("create source request");

		drop(store);

		let store = SqliteStore::open(&paths).expect("reopen source store");
		let restored = store
			.read_conversation_request(&request.conversation_id)
			.await
			.expect("read original request")
			.expect("request persists");

		assert_eq!(restored.initial_model_source, Some(source));

		store.create_conversation(&command, &request).await.expect("same-source replay");

		request.initial_model_source = None;

		assert!(matches!(
			store.create_conversation(&command, &request).await,
			Err(StoreError::IdempotencyConflict)
		));

		let route_request = RouteConversationInitial {
			conversation_id: request.conversation_id.clone(),
			expected_conversation_revision: 1,
		};

		for replay in [false, true] {
			// Use cold storage for the second attempt, including rejected creation.
			let store = SqliteStore::open(&paths).expect("reopen before route attempt");
			let route = store
				.route_conversation_initial("source-route", &route_request)
				.await
				.expect("route source-bound request");

			match route {
				ConversationInitialRouteOutcome::Fresh(_) => assert!(accepted && !replay),
				ConversationInitialRouteOutcome::Replayed(_) => assert!(accepted && replay),
				ConversationInitialRouteOutcome::Rejected(rejection) => {
					assert!(!accepted);
					assert_eq!(rejection.code, "initial_model_source_changed");

					if !replay && source_id == ACCOUNT_ID {
						let id = AccountId::new(ACCOUNT_ID).expect("primary account");

						assert!(matches!(
							store
								.set_account_enabled(&id, 1, false)
								.await
								.expect("disable account"),
							AccountAdministrationOutcome::Updated { revision: 2 }
						));
						assert!(matches!(
							store.set_account_enabled(&id, 2, true).await.expect("restore account"),
							AccountAdministrationOutcome::Updated { revision: 3 }
						));
						// The next cold attempt now matches the saved source, but must still
						// require review.
					}

					let projections = store
						.read_ordinary_task_conversations(Some(&request.conversation_id), None, 1)
						.await
						.expect("read blocked task");
					let OrdinaryTaskConversationProjection::Current(task) = &projections[0] else {
						panic!("current task");
					};

					assert_eq!(
						task.pre_session_state,
						Some(OrdinaryTaskPreSessionState::ModelSettingsReviewRequired)
					);
					assert!(!task.has_admitted_user_turn);
					assert!(task.runtime_session_id.is_none());
					assert!(
						store
							.read_conversation_initial_route(&request.conversation_id)
							.await
							.expect("read rejected route")
							.is_none()
					);
				},
			}
		}
	}
}

#[tokio::test]
async fn routing_successor_retains_initial_model_source_after_reopen() {
	let temporary = tempfile::tempdir().expect("temporary successor source root");
	let root = DecodexRoot::new(temporary.path().canonicalize().expect("canonical root"))
		.expect("typed root");
	let paths = root.paths();
	let store = SqliteStore::open(&paths).expect("open successor source store");
	let (account_id, _, alternate_id) = import_ready_accounts(&store).await;

	for id in [&account_id, &alternate_id] {
		store.set_account_enabled(id, 1, false).await.expect("disable account");
	}

	let source = InitialModelSource { account_id, account_revision: 1 };
	let conversation_id = ConversationId::new(CONVERSATION_ID).expect("source conversation");

	store
		.create_conversation(
			&CommandIdentity::new("successor-source-create", b"source creation").expect("command"),
			&CreateConversationRecord {
				conversation_id: conversation_id.clone(),
				title: "No-route source".to_owned(),
				message: "Keep reviewed settings".to_owned(),
				working_directory: temporary.path().display().to_string(),
				model: "gpt-6-astra".to_owned(),
				reasoning_effort: Some("low".to_owned()),
				service_tier: decodex_core::ServiceTier::standard(),
				initial_model_source: Some(source.clone()),
			},
		)
		.await
		.expect("create source");

	assert!(
		matches!(store.route_conversation_initial("successor-source-route", &RouteConversationInitial {
        conversation_id: conversation_id.clone(), expected_conversation_revision: 1,
    }).await.expect("persist no-route result"), ConversationInitialRouteOutcome::Fresh(route)
        if route.decision.selected_account_id.is_none())
	);

	let request = CreateConversationRoutingSuccessor {
		source_conversation_id: conversation_id,
		expected_source_revision: 1,
	};
	let successor = match store
		.create_conversation_routing_successor("source-successor", &request)
		.await
		.expect("create successor")
	{
		ConversationRoutingSuccessorOutcome::Fresh(successor) => successor,
		other => panic!("unexpected successor: {other:?}"),
	};

	drop(store);

	let store = SqliteStore::open(&paths).expect("reopen successor");

	assert_eq!(
		store
			.read_conversation_request(&successor.successor_conversation_id)
			.await
			.expect("read successor request")
			.expect("active successor")
			.initial_model_source,
		Some(source)
	);
	assert!(matches!(
		store
			.create_conversation_routing_successor("source-successor", &request)
			.await
			.expect("replay successor"),
		ConversationRoutingSuccessorOutcome::Replayed(_)
	));
}

#[tokio::test]
async fn advertised_reasoning_efforts_survive_create_review_and_reopen() {
	for effort in ["none", "minimal", "persistent", "provider-defined-effort"] {
		let temporary = tempfile::tempdir().expect("effort persistence root");
		let root = DecodexRoot::new(temporary.path().canonicalize().expect("canonical root"))
			.expect("root");
		let paths = root.paths();
		let store = SqliteStore::open(&paths).expect("effort store");
		let original = seed_model_review(&store).await;
		let mut new_request = original.clone();

		new_request.conversation_id =
			ConversationId::new(ALTERNATE_CONVERSATION_ID).expect("new conversation");
		new_request.reasoning_effort = Some(effort.to_owned());

		store
			.create_conversation(
				&CommandIdentity::new("effort-create", effort.as_bytes()).expect("create identity"),
				&new_request,
			)
			.await
			.expect("create with advertised effort");

		let review = ReviewInitialModelSettings {
			conversation_id: original.conversation_id.clone(),
			expected_revision: 1,
			model: original.model,
			reasoning_effort: Some(effort.to_owned()),
			service_tier: ServiceTier::standard(),
			source: InitialModelSource {
				account_id: AccountId::new(ACCOUNT_ID).expect("account"),
				account_revision: 1,
			},
		};

		assert!(matches!(
			store
				.review_initial_model_settings("effort-review", &review)
				.await
				.expect("review advertised effort"),
			InitialModelReviewOutcome::Applied { revision: 2, replayed: false }
		));

		drop(store);

		let store = SqliteStore::open(&paths).expect("reopen effort store");

		for id in [&original.conversation_id, &new_request.conversation_id] {
			assert_eq!(
				store
					.read_conversation_request(id)
					.await
					.expect("read saved request")
					.expect("active request")
					.reasoning_effort,
				Some(effort.to_owned())
			);
		}

		new_request.reasoning_effort = Some("bad\nvalue".to_owned());

		assert!(matches!(
			store
				.create_conversation(
					&CommandIdentity::new("bad-effort", b"bad effort").expect("identity"),
					&new_request
				)
				.await,
			Err(StoreError::InvalidInput(_))
		));
	}
}

async fn verify_native_settings_observations(
	store: &SqliteStore,
	root: &DecodexRoot,
	binding: &RuntimeSessionThreadBindingReadback,
	generation: &ProcessGenerationId,
) {
	let original =
		store.read_conversation_request(&binding.conversation_id).await.expect("original request");
	let rows = store
		.read_ordinary_task_conversations(Some(&binding.conversation_id), None, 1)
		.await
		.expect("legacy projection");
	let OrdinaryTaskConversationProjection::Current(row) = &rows[0] else {
		panic!("current conversation")
	};

	assert!(row.native_settings.is_none());
	assert!(original.is_some(), "saved execution intent remains available");

	let mut observation = RecordConversationNativeSettings {
		runtime_session_id: binding.runtime_session_id.clone(),
		expected_session_revision: binding.revision,
		codex_thread_id: binding.codex_thread_id.clone(),
		process_generation_id: generation.clone(),
		expected_process_revision: 3,
		response_id: 2,
		response_sha256: DIGEST_B.into(),
		settings: ConversationNativeSettings {
			model: "native-current-model".into(),
			model_provider: "native-provider".into(),
			cwd: "/native/project".into(),
			reasoning_effort: Some("ultra".into()),
		},
	};

	assert!(
		store
			.record_conversation_native_settings(&observation)
			.await
			.expect("retain native settings")
	);

	let before = store
		.conversation_native_settings(
			binding.runtime_session_id.clone(),
			binding.codex_thread_id.clone(),
		)
		.await
		.expect("read observation")
		.expect("observed facts");

	assert!(
		store.record_conversation_native_settings(&observation).await.expect("idempotent response")
	);
	assert_eq!(
		Some(before.clone()),
		store
			.conversation_native_settings(
				binding.runtime_session_id.clone(),
				binding.codex_thread_id.clone()
			)
			.await
			.expect("replay preserves timestamp")
	);

	verify_invalid_native_settings(store, binding, &mut observation).await;

	observation.settings.model_provider = "replacement-provider".into();
	observation.response_sha256 = DIGEST_C.into();

	assert!(store.record_conversation_native_settings(&observation).await.expect("new response"));

	let reopened = SqliteStore::open(&root.paths()).expect("reopen settings");
	let after = reopened
		.conversation_native_settings(
			binding.runtime_session_id.clone(),
			binding.codex_thread_id.clone(),
		)
		.await
		.expect("restored settings")
		.expect("saved settings");

	assert_eq!(after.settings, observation.settings);
	assert!(after.observed_at_micros > before.observed_at_micros);
	assert_eq!(after.process_generation_id, generation.as_str());
	assert_eq!(after.account_id, ACCOUNT_ID);
	assert_eq!(
		reopened
			.read_conversation_request(&binding.conversation_id)
			.await
			.expect("original intent unchanged"),
		original
	);

	let rows = reopened
		.read_ordinary_task_conversations(Some(&binding.conversation_id), None, 1)
		.await
		.expect("durable projection");
	let OrdinaryTaskConversationProjection::Current(row) = &rows[0] else {
		panic!("current conversation")
	};

	assert_eq!(row.native_settings.as_deref(), Some(&after));
}

async fn verify_invalid_native_settings(
	store: &SqliteStore,
	binding: &RuntimeSessionThreadBindingReadback,
	observation: &mut RecordConversationNativeSettings,
) {
	observation.response_id = 1;

	assert!(!store.record_conversation_native_settings(observation).await.expect("late response"));

	observation.response_id = 3;
	observation.codex_thread_id = "foreign-thread".into();

	assert!(!store.record_conversation_native_settings(observation).await.expect("foreign thread"));

	observation.codex_thread_id = binding.codex_thread_id.clone();
	observation.expected_process_revision += 1;

	assert!(
		!store.record_conversation_native_settings(observation).await.expect("changed process")
	);

	observation.expected_process_revision -= 1;
	observation.expected_session_revision += 1;

	assert!(
		!store.record_conversation_native_settings(observation).await.expect("changed session")
	);

	observation.expected_session_revision -= 1;
	observation.settings.model_provider = " ".into();

	assert!(store.record_conversation_native_settings(observation).await.is_err());
}
