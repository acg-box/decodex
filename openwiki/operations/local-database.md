---
type: Reference
title: "Local database operations"
description: "Current-only SQLite initialization, account routing and durable credential and branch records."
tags: ["decodex", "architecture"]
verified:
  - by: openwiki/0.11.0
    at: 2027-01-02T09:15:23.206Z
sources:
  - id: openwiki-source-10d75baaa70fb73da48a3517
    resource: repo://apps/decodex-client/src/client.rs
  - id: openwiki-source-0065b7ba52ef388a466ae5a2
    resource: repo://apps/decodex-client/src/settings.rs
  - id: openwiki-source-f1814041f71d2891eea4256e
    resource: repo://apps/decodex-client/src/settings/memory.rs
  - id: openwiki-source-d37bbd710dfcf123ed91af8d
    resource: repo://apps/decodex-client/src/settings/recaps.rs
  - id: openwiki-source-7846d0d33dc64e48f7eae691
    resource: repo://apps/decodex-client/src/work/overview/flow.rs
  - id: openwiki-source-86484951f673922b6bf72d8a
    resource: repo://apps/decodex-client/src/work/overview/inspector.rs
  - id: openwiki-source-dd3d9c6f06aeda0d6934e766
    resource: repo://apps/decodex-components/src/ragflow_service.rs
  - id: openwiki-source-1d1c01727a830482c7c92664
    resource: repo://apps/decodex-components/src/ragflow.rs
  - id: openwiki-source-47730245223cca23a023f914
    resource: repo://packages/decodex-core/src/assistant.rs
  - id: openwiki-source-14c689e3eea99a411cf50ccb
    resource: repo://packages/decodex-database/schema.sql
  - id: openwiki-source-914b5ea78c3133e2eabb3890
    resource: repo://packages/decodex-database/src/agent_fork.rs
  - id: openwiki-source-f083d7f80f0eb23b0a329078
    resource: repo://packages/decodex-database/src/agent_process/attachments.rs
  - id: openwiki-source-377eb4c06a53b3ab604bd36a
    resource: repo://packages/decodex-database/src/agent_process/tests/attachments.rs
  - id: openwiki-source-fb0a0503d1cd11148495c687
    resource: repo://packages/decodex-database/src/agent_schedule.rs
  - id: openwiki-source-c93d8c85a4323a8b73481f6f
    resource: repo://packages/decodex-database/src/agent_titles.rs
  - id: openwiki-source-9719f8a03697b4871fbfb430
    resource: repo://packages/decodex-database/src/agent.rs
  - id: openwiki-source-e0054fea7393cfe9b537ab46
    resource: repo://packages/decodex-database/src/agent/deletion.rs
  - id: openwiki-source-f481660441a21bcc4441f1b8
    resource: repo://packages/decodex-database/src/assistant.rs
  - id: openwiki-source-f37f1f5b1154395028d14a6b
    resource: repo://packages/decodex-database/src/assistant/grok.rs
  - id: openwiki-source-e72e44330768767bc5464654
    resource: repo://packages/decodex-database/src/development_reset.rs
  - id: openwiki-source-1b68d2cf70725f1bf4dc6289
    resource: repo://packages/decodex-database/src/guardian_settings.rs
  - id: openwiki-source-ec527a8554955e883d78f3f0
    resource: repo://packages/decodex-database/src/schema.rs
  - id: openwiki-source-244559324f893bf10a1de9e1
    resource: repo://packages/decodex-database/src/works.rs
  - id: openwiki-source-cce5786f75d7c9c9ff2880cc
    resource: repo://packages/decodex-database/src/works/commands.rs
  - id: openwiki-source-8a0bc9c1569ac197b9fecb53
    resource: repo://packages/decodex-database/src/works/feedback.rs
  - id: openwiki-source-061a00e3fbb260b9270b31b9
    resource: repo://packages/decodex-database/src/works/overview.rs
  - id: openwiki-source-f2176c75bacf099dc4be3702
    resource: repo://packages/decodex-database/src/works/plans.rs
  - id: openwiki-source-2bf3ae5406cb0c51c99a0184
    resource: repo://packages/decodex-database/src/works/tests/wakes.rs
  - id: openwiki-source-c1b666f83406859faaeb3ba7
    resource: repo://packages/decodex-protocol/src/client.rs
  - id: openwiki-source-a90280daff1d04ccd5025fd5
    resource: repo://packages/decodex-protocol/src/desktop_drafts.rs
  - id: openwiki-source-bcf19d10fe9512b006a1ba7a
    resource: repo://packages/decodex-protocol/src/lib.rs
  - id: openwiki-source-5bf626b6c0ea6d600f479b57
    resource: repo://packages/decodex-protocol/src/wire.rs
  - id: openwiki-source-52537b1b292fd9b133e00fd3
    resource: repo://packages/decodex-runtime/examples/clear_development_data.rs
  - id: openwiki-source-fbc12350eba748bf2f78d224
    resource: repo://packages/decodex-runtime/src/account_service.rs
  - id: openwiki-source-a70432b2af3bceedf0a277c7
    resource: repo://packages/decodex-runtime/src/account_service/deferred_switch.rs
  - id: openwiki-source-b6c7e1ff59c73b0e854405e3
    resource: repo://packages/decodex-runtime/src/agent.rs
  - id: openwiki-source-29f4cda1fb00d446787d29b4
    resource: repo://packages/decodex-runtime/src/agent/grok.rs
  - id: openwiki-source-2a9efc00b165e6981859454e
    resource: repo://packages/decodex-runtime/src/agent/tests/native_grok.rs
  - id: openwiki-source-19ebe537abb8a57fe49cf7f7
    resource: repo://packages/decodex-runtime/src/application.rs
  - id: openwiki-source-3092d1c21706c0d3f2b94802
    resource: repo://packages/decodex-runtime/src/host_credentials.rs
  - id: openwiki-source-16b41f5a82b1013da6e75392
    resource: repo://packages/decodex-runtime/src/shared_auth_coordinator.rs
  - id: openwiki-source-960cb6b925f1fa45c737a735
    resource: repo://scripts/macos/verify_decodex_bundle_contracts.py
  - id: openwiki-source-7faaeeb00336bbb1dab06dfd
    resource: repo://scripts/vnext/prepare_work_store.py
  - id: openwiki-source-28becc536beea9fc004582e0
    resource: repo://tests/scripts/test_prepare_work_store.py
generated: { by: "codex", at: "2027-01-02T09:15:23.206Z" }
---

# Local database operations

## Current schema and ownership

`packages/decodex-database/schema.sql` defines the current product schema, version 66. `packages/decodex-database/src/schema.rs` initializes empty databases directly and verifies existing databases against that exact application ID, version and structure. There is no migration ledger or historical account-transfer tool. An older database is refused without resetting its contents.

Project membership, persistent Agent responsibilities, Work, requirements, Materials, Results, Collaboration Requests, Guardian settings and execution receipts are current records in that schema. Native history and current editable input retain separate owners. Program and Domain Pack storage is retired.

Work commands validate the current owner, expected requirements, holds and related evidence inside an immediate transaction. A committed command ID replays only the exact same actor and content. Completion requires current related Results and handled required requests. Old Results stay historical unless a new reuse assessment relates them to current requirements. SQL applies Agent and granted Material scope before bounded reads.

Accepted outcomes, input checks, review dates and feedback belong to Work. A required input can block assignment or completion. A reference leaves those actions available. A review date makes a review visible when due. It starts no model turn. See [Work review and reuse](../workflows/work-review-and-reuse.md).

Native contribution intent and exact direct-call identities are attribution records, not another executor or mailbox. The current schema includes `native_work_deliveries`: one immutable receipt per contribution with exact parent thread/turn, child thread/receiving turn and message identity. A foreign key requires the contribution, and native child/turn/message identity is unique. An identical store-method retry is idempotent; changed identities conflict. A missing received-input receipt remains missing; the service does not invent historical input evidence.

`agent_process_bindings` permits separate immutable Agent bindings on one admitted native process. Each new attachment requires the exact registered Agent/native thread and a ready admitted generation, and rejects a competing live generation. Account and native process authority checks remain in place.

`assignment_proof` distinguishes `plaintext` from `native_task_name`. A binding recovered from native task metadata and parent activity can exist without a received-input receipt. That absence stays explicit and does not become plaintext proof.

The runtime can save actual native input before parent activity arrives, then join the receipt with exact native history after restart or during `work_read`. It does not replay an instruction or spawn. Missing or ambiguous binding remains Unknown. Peer requests use the existing inbox and exact delivered-turn receipts; restart does not imply acceptance.

Ordinary input resumes the original native conversation. The store has no Agent tool version table. The [coordinator](../architecture/chief-coordination.md#owners-and-flow) supplies the current MCP tools at start and resume. An unconfirmed external effect requires authoritative readback.

Global Guardian stores the Review Details opt-in and private review records. Conversation permission settings have a separate owner. Private records are deduplicated by reviewer thread, turn and item. Records are bounded to 64 KiB and the newest 128; small snapshot previews and exact selected reads stay separate. These records do not grant execution authority or complete Work.

The Work map reads existing Work records and active inputs in one read transaction. A scoped page can omit links. If `more_links` is true, the map warns that some links are outside this view. Select the Work to inspect all of its inputs. The service derives the graph from the current records.

`work_plans` records the proposal state. `work_plan_items` links saved outcomes to one plan and preserves their order. The original proposal remains in the command journal. `work_method_checks` stores both methods for one review and connects them to the earlier feedback. The observation does not replace the original delivery or change assignment permissions.

Local clients and the service must use the same [protocol revision](../architecture/runtime-architecture.md). Publication-instance and command receipts preserve reconnect and idempotent recovery. Exact native bundle ABI checks remain a separate verification boundary. See [commands](commands-and-validation.md) and [the canonical contract](../decisions/project-agent-work.md).

## Authority and paths

The sole normal product store is `~/.decodex/server/decodex.sqlite3`, owned by `decodex serve`. The NSH client, its menu bar and short-lived CLI commands use the local protocol. They must not inspect or mutate SQLite directly as a fallback.

The store uses a serialized connection, owner-private paths and bundled SQLite. The verifier checks the current schema, foreign keys and integrity. This validation is not permission to rebuild a retained database.

## Installation and upgrade

Select the app-bundled CLI installation or the standalone local-service installation. Do not install two competing service owners. The app includes a signed helper and native-client/menu-bar libraries; service and UI compatibility is checked. Clients must match `CURRENT_VERSION` from the local protocol crate. An incompatible service is a version problem, not proof that history has disappeared.

Use `decodex --help` and `decodex serve --help` from the installed artifact before operating a host. Use the repository stage/install scripts for that installation mode. Qualify retained data conversion as an explicit operator task before switching to a different schema. A documentation refresh does not authorize deletion of retained data.

Startup accepts only schema 66. For a schema 65 store, finish active turns and reconcile unconfirmed dispatches. Stop the service. Run `python3 scripts/vnext/prepare_work_store.py SOURCE DESTINATION` with an unused private destination. The tool refuses legacy dependency edges and saved reply commands that it cannot transfer safely. It reads one consistent snapshot, drops the empty `agent_dependencies` table and the `work_saved_reply` index from the copy, and updates the version. It reopens the mode 0600 copy, checks integrity and foreign keys and compares every retained row, including credentials, account order and native thread bindings. It refuses an existing destination or SQLite sidecar.

The utility does not activate the copy. Validate it with the new CLI before switching the stopped service to it. Keep the original private until you verify account access, existing conversations and Work. Do not open the new database with an older service.

## Account routing and recovery

For an immediate Codex sign-in switch, the service locks the switch and the target account. It checks the current revisions, refreshes credentials if necessary and verifies the source and client state. A running Codex client or a change to the source can prevent the switch. The service checks the resulting shared sign-in before it records success.

A deferred switch stores a separate request in the shared Codex directory. The service can resume it after restart or cancel it before completion. See [Accounts and routing](accounts-and-routing.md).

Same-account refresh remains serialized through the credential owner. A valid non-older shared-auth winner can be adopted instead of writing back a losing token. Never print token values while diagnosing this path.

Agent conversation ownership is a different boundary: unavailable conversations reject new input and preserve readable history. Checking availability is not a request to resend messages. See [Agent coordination](../architecture/chief-coordination.md).

## Validation without touching production data

```sh
python3 scripts/vnext/local_database_gate.py
cargo +stable test -p decodex-database --lib
cargo +stable test -p decodex-runtime --lib
scripts/macos/test_decodex_app_stage.sh
```

The database gate and unit tests use isolated fixtures. The staging test checks the signed bundle's native compatibility. These do not authorize migration experiments on the user's root.

## Related operations

- [Reset Cards](reset-cards.md): explicit redemption and durable uncertain outcomes.
- [Weekly quota activation](quota-activation.md): deduplicated minimal subscription request.
- [Commands and validation](commands-and-validation.md): active tools and evidence boundaries.

## Current format boundary

The embedded schema defines one current layout. Conversation requests store one required `service_tier`; they do not store a second `fast` flag. The service stores quota activation preferences. The App owns menu-bar visibility and automatic recap preferences in its local preference store. Desktop drafts use format 12 with explicit creation intent and one service tier. The application has no ordered upgrade path and does not import obsolete account vaults. Current OAuth, PAT, native process and receipt formats remain supported according to their distinct owners.

## Credential and branch records

OAuth records use version 1. They retain the native login owner and OAuth provenance when present. Omitting absent fields preserves existing credential bytes and fingerprints. PAT records use version 2 and keep the verified user identity without an OAuth refresh token or expiry. The database accepts both kinds without a startup migration.

Explicit conversation branches reuse durable inbox event records for their intent, native acknowledgement and expected visible history. Ordinary branches expose their reviewed source prefix. Attached children expose only their own turns, so creation is acknowledged against an empty child view while the saved source IDs retain the reviewed boundary. Native inference keeps the parent context. Each target has its own work and native thread identity. Side chats retain the exact source Agent as parent and keep its Project and role. The read-only list selects the newest 100 saved attached receipts for that exact source. Before-input branches reuse the existing canonical prompt-edit draft and upload records. Unknown creation does not authorize a second request. See [conversation recovery](../workflows/conversations-and-recovery.md).

Native conversation topics use resolved `conversation_title` observations in the existing indexed inbox journal. The observation keeps the native name, automatic-name provenance and the last successful review checkpoint. It does not wake work or consume transcript pages. Work snapshots join these topics to current native bindings in the same transaction. Agent identity and business Work titles remain separate; the database schema stays at version 62. See [automatic titles](../workflows/conversations-and-recovery.md#automatic-conversation-titles).

## Assistant records

The built-in Assistant is available by default. Its first use creates an idle Agent and selects its role in the existing record transaction. A repeated setup identity reuses that Agent. It does not add a user event or native binding. RAGFlow API keys remain in the private component store; Assistant settings contain a credential reference.

The managed RAGFlow component keeps its private installation receipt, generated service account and origin-bound API credential under the per-user component store. The receipt records the owned Compose project, endpoint, actual version, image, Memory setup and model configuration. Each model stores its own Base URL, model ID and private API key. The receipt uses only the current configuration format. The service directory uses mode 0700 and private files use mode 0600. RAGFlow owns its separate service database, Infinity data, object storage and queue volumes. No model runtime or model data volume is installed. Update reuses the model settings and service data; Uninstall stops the owned project and clears the Assistant connection while retaining volumes and private identity for reinstall. These operations do not change the Decodex SQLite schema.

Assistant configuration, team membership, independent wakes, context intent/acknowledgment/bootstrap receipts and external import receipts reuse the immutable `agent_inbox_events` journal. They use the `assistant_internal_*` event namespace and stay out of ordinary transcript pages. Public `assistant_message` and delegated `assistant_instruction` retain their separate meanings.

For an [approved Grok contribution](../decisions/assistant-lifecycle.md#ask-grok-for-a-contribution), the Inbox first records the query and task against the original message, thread and turn. Before it sends the prompt, the service records the account identifier, model settings, prompt history digest and Grok session ID against that approval. A later turn can finish between these records. Without a session record, recovery reports that the prompt was not sent. The result and cancellation share a receipt key. Only the first can commit. The desktop shows the Assistant's report and omits the raw `grok_result` event. Grok Build keeps its own session history.

The activity indicator and context renewal use the same pending delivery check. The client receives only the current Codex thread IDs for this check. A cancelled or archived request cannot keep the chat active.

A context transition changes the existing Agent binding and appends the existing `agent_thread_revisions` relationship in one immediate transaction. It preserves queued input, Work and independent duties. Exact native creation and import receipts remain authoritative after a missing reply; semantic Memory is not the delivery ledger. Explicit native Agent archive cancels future duties, while retirement of an old Assistant context does not call archive cleanup.

Assistant settings and RAGFlow add no dedicated tables. See [Assistant lifecycle](../decisions/assistant-lifecycle.md).

## Independent Agent duty records

Independent project duties use `agent_internal_wake` entries in the existing
Inbox journal. They do not change the personal Assistant role. Each saved duty
belongs to one persistent Agent and appears on that Agent's `scheduled_wakes`.
The serialized `AssistantWake` contract reuses the shared `AgentWake` type; existing
personal duties retain their namespace and behavior.

For an ordinary duty, the local service queues a stable `followup_due` occurrence
and advances its definition
in one transaction. An independent Agent advances from the selected due time to the next
future interval, so a late service tick retains UTC cadence and coalesces missed
intervals. An exact repeated save key keeps the existing receipt and cannot
restore an earlier occurrence. Different content with that key conflicts.

For a change check, compare the owner's current Work with its saved baseline.
If it is unchanged, advance only the cursor. If it changes, update the baseline
and queue a check unless one is already waiting for dispatch. Keep any check
already in progress. A quiet check must not replace a delivery receipt.

A service restart reads the same definitions and occurrence receipts. Cancellation
removes one future duty without interrupting admitted execution. Native Agent
archive cancels that owner's duties. These records add no table or schema version.
Database fixtures check owner isolation, restart, delayed cadence, idempotent
receipts and archive cancellation. See [Agent duties](commands-and-validation.md#independent-agent-duties).

## Delete one conversation

Conversation deletion and archive have different data semantics. Archive retains history. After all recorded native contexts of a deleted conversation are absent, `agent/deletion.rs` removes its local inbox content, partial outputs, usage, requests, context revisions and other conversation state in one transaction. The owner enables SQLite `secure_delete` and checkpoints the WAL. The desktop clears the conversation's saved drafts and cached history.

The database keeps content-free native deletion receipts so a repeated command remains idempotent. Independently owned Work, Results and collaboration references remain valid. When such a record still requires an Agent identity or instruction receipt, only an anonymous identity or empty receipt remains; the deleted conversation title, instructions and message body are removed.

The selected Assistant retains its stable identity and saved Memory connection. Deleting its conversation clears the native binding and restores the saved settings with a fresh export boundary. Learned external Memory remains available and old chat content is not reimported. A partial native deletion retains the pending plan and stays visible in Archive for retry.

## Clear a development workspace

The explicit `clear_development_data` maintenance example resets an authorized offline development workspace. It uses native Codex APIs to delete exact registered and Decodex-origin contexts, then resets the managed RAGFlow Memory. The database owner clears conversation, Work, collaboration, Assistant duties, history and execution tables in one transaction. Deferred foreign-key checks allow linked records to be removed together. Project lead and member bindings are cleared. Account credentials and operations, account policy, quota-reset receipts, global model defaults and project folder configuration remain.

The operation rejects an active Agent turn. The caller must stop the local service before Apply; the example checks the service socket. After commit, the owner checkpoints and compacts the database and verifies the current schema and foreign keys. The example removes client drafts, blobs, cache, old database backups and logs. It does not retain old chat content or replay earlier inputs. This is a development data reset, not a schema upgrade.

Use [the plan and Apply commands](commands-and-validation.md#explicit-development-reset). The database regression checks that old Agent data disappears while account identity, model configuration and project folders remain, with cleared project responsibility bindings.
